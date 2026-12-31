"use client";

import { useCallback, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { useComposeStore } from "@/stores/useComposeStore";
import { useAuthStore } from "@/stores/useAuthStore";
import { useUploadAttachment, useDeleteAttachment } from "@/hooks/useCompose";
import { useServerCapability } from "@/hooks/usePgp";
import { translate } from "@/lib/i18n";
import { useFilesEnabled } from "@/hooks/useFiles";
import { createDefaultLinks, linkUrl, usePublicLinksEnabled } from "@/hooks/useFileSharing";
import { appendLinks, linksBlock } from "@/lib/shareLinks";
import { formatDate } from "@/lib/i18n/format";
import { errorMessage } from "@/lib/apiErrors";
import { fileForAttaching } from "@/components/files/AttachFromFilesDialog";
import { immichFileForAttaching } from "@/hooks/useImmich";
import type { FileEntry, ImmichAsset } from "@/types/files";
import { formatFileSize, generateId } from "./utils";

/**
 * The files on the draft: picked, dropped, from Files or Immich, pictures
 * placed in the text, removed again; links to Files inserted in the text.
 */
export function useComposeAttachments() {
  const { draftId, setDraftId, attachments, attachmentsLoading, addAttachments, removeAttachment, setField } =
    useComposeStore();
  const uploadMutation = useUploadAttachment();
  // Files still going on the message: Send waits, the attach button spins.
  const attachmentsBusy = uploadMutation.isPending || attachmentsLoading > 0;
  const deleteMutation = useDeleteAttachment();
  const [previewAttId, setPreviewAttId] = useState<string | null>(null);
  const [isDragging, setIsDragging] = useState(false);
  const dragCounterRef = useRef(0);
  const fileInputRef = useRef<HTMLInputElement>(null);

  /**
   * Images placed in the text that are no longer in it: delete them from the
   * draft, or they would be sent as attachments. Done on save-and-close and
   * before sending (not while typing, so Undo can still bring an image back).
   */
  const pruneRemovedInlineImages = useCallback(async () => {
    const state = useComposeStore.getState();
    const id = state.draftId;
    if (!id) return;
    const html = state.body;
    const orphans = state.attachments.filter((a) => a.inline && !html.includes(`/attachments/${a.id}/content`));
    await Promise.all(
      orphans.map(
        (a) =>
          new Promise<void>((resolve) =>
            deleteMutation.mutate(
              { draftId: id, attachmentId: a.id },
              { onSuccess: () => { useComposeStore.getState().removeAttachment(a.id); resolve(); }, onError: () => resolve() },
            ),
          ),
      ),
    );
  }, [deleteMutation]);

  const handleAttachFiles = useCallback(() => {
    fileInputRef.current?.click();
  }, []);

  /** Files onto the draft (the file picker, Attach from Files), one request each. */
  const attachFiles = useCallback(
    (files: File[]) => {
      if (files.length === 0) return;

      // Ensure we have a draft ID for uploads
      let currentDraftId = draftId;
      if (!currentDraftId) {
        currentDraftId = generateId();
        setDraftId(currentDraftId);
      }

      uploadMutation.mutate(
        {
          draftId: currentDraftId,
          files,
          // Each file as it is on the server, also when a later one fails.
          onUploaded: (atts) =>
            addAttachments(
              atts.map((a) => ({
                id: a.id,
                filename: a.filename,
                contentType: a.content_type,
                size: a.size,
              }))
            ),
        },
        {
          onError: (error) => {
            toast.error(translate("compose.toast")("uploadFailed", { error: error.message }));
          },
        }
      );

    },
    [draftId, setDraftId, uploadMutation, addAttachments]
  );

  const handleFileSelected = useCallback(
    (e: React.ChangeEvent<HTMLInputElement>) => {
      attachFiles(Array.from(e.target.files ?? []));
      // Reset the input so the same file can be re-selected
      e.target.value = "";
    },
    [attachFiles]
  );

  // Attach from Files (FILES_ENABLED): the chosen files' bytes go on the draft like any other file.
  const filesOn = useFilesEnabled();
  // Insert image may also take a picture from Files or Immich (the menu
  // offers Immich once it knows an account is connected).
  const immichOn = useServerCapability("immich", false);
  const imageSources = useMemo(() => ({ files: filesOn, immich: immichOn }), [filesOn, immichOn]);
  const [pickingFromFiles, setPickingFromFiles] = useState(false);
  const [fetchingFromFiles, setFetchingFromFiles] = useState(false);
  const attachFromFiles = useCallback(
    async (entries: FileEntry[]) => {
      setPickingFromFiles(false);
      setFetchingFromFiles(true);
      try {
        // One at a time, each checked against the attachment limit before its bytes are fetched.
        const files: File[] = [];
        for (const entry of entries) files.push(await fileForAttaching(entry));
        attachFiles(files);
      } catch (error) {
        toast.error(translate("compose.toast")("uploadFailed", { error: errorMessage(error) }));
      } finally {
        setFetchingFromFiles(false);
      }
    },
    [attachFiles]
  );

  /** Photos picked in Immich: their originals fetched through Rave, then attached like uploads. */
  const attachFromImmich = useCallback(
    async (assets: ImmichAsset[]) => {
      setPickingFromFiles(false);
      setFetchingFromFiles(true);
      try {
        const files: File[] = [];
        for (const a of assets) files.push(await immichFileForAttaching(a));
        attachFiles(files);
      } catch (error) {
        toast.error(translate("compose.toast")("uploadFailed", { error: errorMessage(error) }));
      } finally {
        setFetchingFromFiles(false);
      }
    },
    [attachFiles]
  );

  // Insert links (#118): a public link (the server's default expiry) for each file, at the end of the body.
  const linksOn = usePublicLinksEnabled();
  const insertLinks = useCallback(
    async (entries: FileEntry[]) => {
      setPickingFromFiles(false);
      setFetchingFromFiles(true);
      try {
        const made = await createDefaultLinks(entries.map((e) => e.id));
        const links = [];
        let until: number | null = null;
        for (const [i, link] of made.entries()) {
          if (link.expires_at) until = until === null ? link.expires_at : Math.min(until, link.expires_at);
          links.push({ name: entries[i].name, size: formatFileSize(entries[i].size), url: linkUrl(link.token) });
        }
        const state = useComposeStore.getState();
        const note = until ? translate("files.share")("linksUntil", { date: formatDate(until * 1000) }) : undefined;
        setField("body", appendLinks(state.body, linksBlock(links, state.isHtml, note), state.isHtml));
        toast.success(translate("files.share")("linksInserted", { count: links.length }));
      } catch (error) {
        toast.error(errorMessage(error));
      } finally {
        setFetchingFromFiles(false);
      }
    },
    [setField]
  );

  const handleImageUpload = useCallback(
    async (file: File): Promise<string | null> => {
      // Ensure we have a draft ID for the upload
      let currentDraftId = draftId;
      if (!currentDraftId) {
        currentDraftId = generateId();
        setDraftId(currentDraftId);
      }

      return new Promise((resolve) => {
        uploadMutation.mutate(
          { draftId: currentDraftId!, files: [file] },
          {
            onSuccess: (data) => {
              if (data.attachments.length > 0) {
                const att = data.attachments[0];
                addAttachments([
                  {
                    id: att.id,
                    filename: att.filename,
                    contentType: att.content_type,
                    size: att.size,
                    inline: true,
                  },
                ]);
                // Return a preview URL that the browser can render.
                // The send flow converts these back to cid: references.
                // An <img> cannot send the active-account header, so the account
                // goes in the query (as for attachment previews); without it the
                // image request was refused and the picture showed broken.
                const accountId = useAuthStore.getState().activeAccountId;
                resolve(
                  `${process.env.NEXT_PUBLIC_BASE_PATH || ""}/api/drafts/${currentDraftId}/attachments/${att.id}/content` +
                    (accountId ? `?account_id=${encodeURIComponent(accountId)}` : "")
                );
              } else {
                resolve(null);
              }
            },
            onError: (error) => {
              toast.error(translate("compose.toast")("imageUploadFailed", { error: error.message }));
              resolve(null);
            },
          }
        );
      });
    },
    [draftId, setDraftId, uploadMutation, addAttachments]
  );

  const handleRemoveAttachment = useCallback(
    (attachmentId: string) => {
      if (!draftId) return;
      deleteMutation.mutate(
        { draftId, attachmentId },
        {
          onSuccess: () => {
            removeAttachment(attachmentId);
          },
          onError: (error) => {
            toast.error(translate("compose.toast")("removeAttachmentFailed", { error: error.message }));
          },
        }
      );
    },
    [draftId, deleteMutation, removeAttachment]
  );

  const handleDragEnter = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    dragCounterRef.current += 1;
    if (e.dataTransfer.types.includes("Files")) {
      setIsDragging(true);
    }
  }, []);

  const handleDragLeave = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    dragCounterRef.current -= 1;
    if (dragCounterRef.current === 0) {
      setIsDragging(false);
    }
  }, []);

  const handleDragOver = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
  }, []);

  const handleDrop = useCallback(
    (e: React.DragEvent) => {
      e.preventDefault();
      e.stopPropagation();
      setIsDragging(false);
      dragCounterRef.current = 0;

      const files = Array.from(e.dataTransfer.files);
      if (files.length === 0) return;

      let currentDraftId = draftId;
      if (!currentDraftId) {
        currentDraftId = generateId();
        setDraftId(currentDraftId);
      }

      uploadMutation.mutate(
        {
          draftId: currentDraftId,
          files,
          // Each file as it is on the server, also when a later one fails.
          onUploaded: (atts) =>
            addAttachments(
              atts.map((a) => ({
                id: a.id,
                filename: a.filename,
                contentType: a.content_type,
                size: a.size,
              }))
            ),
        },
        {
          onSuccess: (data) => {
            toast.success(translate("compose.toast")("filesAttached", { count: data.attachments.length }));
          },
          onError: (error) => {
            toast.error(translate("compose.toast")("uploadFailed", { error: error.message }));
          },
        }
      );
    },
    [draftId, setDraftId, uploadMutation, addAttachments]
  );

  const previewAttachment = previewAttId
    ? attachments.find((a) => a.id === previewAttId)
    : null;

  return {
    uploadPending: uploadMutation.isPending,
    attachmentsBusy,
    pruneRemovedInlineImages,
    fileInputRef,
    handleAttachFiles,
    handleFileSelected,
    filesOn,
    linksOn,
    imageSources,
    pickingFromFiles,
    setPickingFromFiles,
    fetchingFromFiles,
    attachFromFiles,
    attachFromImmich,
    insertLinks,
    handleImageUpload,
    handleRemoveAttachment,
    previewAttachment,
    setPreviewAttId,
    isDragging,
    dropHandlers: {
      onDragEnter: handleDragEnter,
      onDragLeave: handleDragLeave,
      onDragOver: handleDragOver,
      onDrop: handleDrop,
    },
  };
}

export type ComposeAttachments = ReturnType<typeof useComposeAttachments>;
