"use client";

import { useCallback } from "react";
import { toast } from "sonner";
import { apiFile } from "@/lib/api";
import { buildForwardSubject, extractHeader } from "@/lib/email-utils";
import { useTranslations } from "@/lib/i18n";
import { MAX_ATTACHMENT_BYTES, uploadDraftFiles, type UploadedAttachment } from "@/lib/draftUpload";
import { randomUUID } from "@/lib/uuid";
import { rawMessagePath } from "@/hooks/useDownloadEml";
import { isSmimePart } from "@/lib/smime";
import { useComposeStore } from "@/stores/useComposeStore";
import type { MessageDetail } from "@/types/message";

/**
 * The forward just opened, for the files it fetches: they go on that message
 * only (a draft id set now, checked before each upload), not on whatever is
 * open by the time they arrive, and Send waits for them meanwhile.
 */
function claimForward(mode: "forward" | "reply" = "forward"): { mine: () => boolean; draftId: string; done: () => void } | null {
  const store = useComposeStore.getState();
  if (!store.isOpen || store.mode !== mode) return null;
  const draftId = store.draftId ?? randomUUID();
  useComposeStore.setState((s) => ({ draftId, attachmentsLoading: s.attachmentsLoading + 1 }));
  const ours = () => useComposeStore.getState().draftId === draftId;
  let finished = false;
  return {
    draftId,
    mine: () => ours() && useComposeStore.getState().isOpen,
    done: () => {
      if (finished || !ours()) return;
      finished = true;
      useComposeStore.setState((s) => ({ attachmentsLoading: Math.max(0, s.attachmentsLoading - 1) }));
    },
  };
}

function addUploaded(atts: UploadedAttachment[]) {
  useComposeStore.getState().addAttachments(
    atts.map((a) => ({ id: a.id, filename: a.filename, contentType: a.content_type, size: a.size })),
  );
}

/** An attachment of the forwarded message sent as another file instead (its signed copy, #265). */
export interface ForwardReplacement {
  attachmentId: string;
  file: File;
}

/**
 * Files put on the reply (or forward) just opened, as a forward's are: Send
 * waits for them, and they go on that message only (a signed PDF's copy, #265).
 */
export async function attachToOpenCompose(files: File[], mode: "forward" | "reply"): Promise<void> {
  const claim = claimForward(mode);
  if (!claim) return;
  try {
    await uploadDraftFiles(claim.draftId, files, { keep: claim.mine, onUploaded: addUploaded });
  } finally {
    claim.done();
  }
}

/**
 * A forward takes the message's attachments along, as other mail programs
 * do: each fetched from the server and put on the new message like a dropped
 * file (images shown in the text come along with the HTML). Call it right
 * after opening the forward. A PGP/MIME or S/MIME signature is left out: it
 * would not verify on the new message. A file over the 25 MB a draft takes is left
 * out too, the others still come; the names left out are returned. With
 * `replace`, that attachment goes as the file given instead, and the limit
 * is the given file's size.
 */
export async function attachForwardedFiles(message: MessageDetail, replace?: ForwardReplacement): Promise<string[]> {
  const files = message.attachments.filter(
    // The one replaced goes along even when it was shown inline.
    (a) => (!a.inline || a.id === replace?.attachmentId) && a.content_type.toLowerCase() !== "application/pgp-signature" && !isSmimePart(a, message.smime_status),
  );
  // The size of what goes: the file given for the one replaced (a signed
  // copy is larger than the original, or smaller).
  const size = (a: (typeof files)[number]) => (replace && a.id === replace.attachmentId ? replace.file.size : a.size);
  const tooLarge = files.filter((a) => size(a) > MAX_ATTACHMENT_BYTES).map((a) => (replace && a.id === replace.attachmentId ? replace.file.name : a.filename || a.id));
  const listed = files.filter((a) => size(a) <= MAX_ATTACHMENT_BYTES);
  if (listed.length === 0) return tooLarge;
  const forward = claimForward();
  if (!forward) return tooLarge;
  try {
    const base = `/messages/${encodeURIComponent(message.folder_id)}/${message.uid}/attachments`;
    for (const a of listed) {
      if (!forward.mine()) return tooLarge;
      if (replace && a.id === replace.attachmentId) {
        await uploadDraftFiles(forward.draftId, [replace.file], { keep: forward.mine, onUploaded: addUploaded });
        continue;
      }
      const fetched = await apiFile(`${base}/${encodeURIComponent(a.id)}`);
      const file = new File([fetched], a.filename || fetched.name, { type: a.content_type || fetched.type });
      await uploadDraftFiles(forward.draftId, [file], { keep: forward.mine, onUploaded: addUploaded });
    }
  } finally {
    forward.done();
  }
  return tooLarge;
}

/** Forward with the message's attachments; a failure to fetch them is said, the message stays open. */
export function useForwardAttachments(): (message: MessageDetail, replace?: ForwardReplacement) => void {
  const t = useTranslations("reader.actions");
  return useCallback(
    (message: MessageDetail, replace?: ForwardReplacement) => {
      attachForwardedFiles(message, replace)
        .then((tooLarge) => {
          if (tooLarge.length > 0) toast.warning(t("forwardAttachmentsTooLarge", { files: tooLarge.join(", ") }));
        })
        .catch((e: unknown) =>
          toast.error(t("forwardAttachmentsFailed", { error: e instanceof Error ? e.message : String(e) })),
        );
    },
    [t],
  );
}

/**
 * Forward a message as an attachment: a new message with "Fwd:" and the
 * subject, and the original's source as a `.eml` file attached
 * (`message/rfc822`, the server's file name after the subject), headers and
 * attachments unchanged.
 */
export function useForwardAsAttachment(): (message: MessageDetail) => Promise<void> {
  const t = useTranslations("reader.actions");
  return useCallback(
    async (message: MessageDetail) => {
      useComposeStore.getState().openForward({
        subject: buildForwardSubject(message.subject),
        body: "<p></p>",
        isHtml: true,
        forwardOf: extractHeader(message.raw_headers, "Message-ID"),
      });
      const forward = claimForward();
      if (!forward) return;
      try {
        const file = await apiFile(rawMessagePath(message));
        // Closed meanwhile, or another message opened: nothing to attach it to.
        if (!forward.mine()) return;
        const eml = file.type ? file : new File([file], file.name, { type: "message/rfc822" });
        await uploadDraftFiles(forward.draftId, [eml], { keep: forward.mine, onUploaded: addUploaded });
      } catch (e) {
        toast.error(t("forwardAsAttachmentFailed", { error: e instanceof Error ? e.message : String(e) }));
      } finally {
        forward.done();
      }
    },
    [t],
  );
}
