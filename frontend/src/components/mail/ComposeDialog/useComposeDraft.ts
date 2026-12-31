"use client";

import { useQueryClient, type InfiniteData } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import type { MessagesResponse } from "@/types/message";
import { forgetDraft, rememberDraft } from "@/lib/recentDrafts";
import { useComposeStore, bodyHasContent } from "@/stores/useComposeStore";
import { useSaveDraft, useDeleteDraft } from "@/hooks/useCompose";
import { draftPgpValue } from "@/lib/pgp/draftPgp";
import { translate } from "@/lib/i18n";
import { generateId, stripHtml } from "./utils";

type DraftVars = Parameters<ReturnType<typeof useSaveDraft>["mutateAsync"]>[0];

/** One "could not save" toast per draft: a new failure replaces the old one. */
const saveFailedToastId = (uuid: string) => `draft-save-failed-${uuid}`;

/**
 * A save on close failed. The text is still in the compose store (closing
 * only hides compose) and in rememberDraft: bring compose back if nothing else
 * was opened since, and offer Retry / Discard.
 */
function reportCloseSaveFailed(
  vars: DraftVars,
  reason: string,
  ctx: { reopen: () => void; retryInCompose: () => void; save: (v: DraftVars) => Promise<unknown> },
): void {
  const { uuid } = vars;
  const stillThis = () => useComposeStore.getState().draftId === uuid;
  if (stillThis() && !useComposeStore.getState().isOpen) ctx.reopen();
  const tc = translate("common");
  toast.error(translate("compose.toast")("draftSaveFailed", { error: reason }), {
    id: saveFailedToastId(uuid),
    duration: Infinity,
    action: {
      label: tc("retry"),
      onClick: () => {
        // Compose still holds it: save what is there now and close.
        if (stillThis()) {
          ctx.retryInCompose();
          return;
        }
        // Something else was opened since: save the text as it was.
        ctx
          .save(vars)
          .then(() => toast.success(translate("compose")("draftSaved")))
          .catch((e: unknown) => reportCloseSaveFailed(vars, e instanceof Error ? e.message : String(e), ctx));
      },
    },
    cancel: {
      label: tc("discard"),
      onClick: () => {
        // Close without saving; the draft on the server (if any) stays as it was.
        forgetDraft(uuid);
        if (stillThis()) useComposeStore.getState().reset();
      },
    },
  });
}

/**
 * The draft on the server: saved every 15 s while compose is open, on Ctrl/⌘+S
 * and on close (a failed save on close brings compose back), the "unsaved"
 * and "not saved" marks, and Discard.
 */
export function useComposeDraft({ pruneRemovedInlineImages }: { pruneRemovedInlineImages: () => Promise<void> }) {
  const {
    isOpen,
    to,
    cc,
    bcc,
    subject,
    body,
    inReplyTo,
    references,
    forwardOf,
    draftId,
    attachments,
    fromIdentityId,
    isHtml,
    signatureHtml,
    closeCompose,
    setDraftId,
    reset,
    pgpMode,
    pgpInline,
  } = useComposeStore();
  const saveDraftMutation = useSaveDraft();
  const queryClient = useQueryClient();
  const deleteDraftMutation = useDeleteDraft();
  const [draftSaved, setDraftSaved] = useState(false);
  // Why the last draft save failed ("Not saved" in the header); null once a
  // save goes through.
  const [saveError, setSaveError] = useState<string | null>(null);
  // Compose is being opened again after a failed save on close: its text is
  // not saved, so the opening must not mark it as saved.
  const reopenedUnsavedRef = useRef(false);
  // handleSaveAndClose, kept current below (it changes with every edit).
  const saveAndCloseRef = useRef<() => void>(() => {});
  const mutateDraft = saveDraftMutation.mutateAsync;
  // The save on close failed: compose comes back with a Retry / Discard toast.
  // Called from the save's promise, never from an effect.
  const closeSaveFailed = useCallback(
    (vars: DraftVars, reason: string) =>
      reportCloseSaveFailed(vars, reason, {
        reopen: () => {
          reopenedUnsavedRef.current = true;
          useComposeStore.setState({ isOpen: true });
        },
        retryInCompose: () => saveAndCloseRef.current(),
        save: mutateDraft,
      }),
    [mutateDraft],
  );
  const [showDiscardAlert, setShowDiscardAlert] = useState(false);
  const lastSavedHashRef = useRef<string>("");
  const [lastSavedHash, setLastSavedHash] = useState("");

  // An untouched automatic signature alone is not worth saving as a draft.
  const hasContent = useCallback(() => {
    return !!(
      to.trim() ||
      cc.trim() ||
      bcc.trim() ||
      subject.trim() ||
      attachments.length > 0 ||
      bodyHasContent(body, signatureHtml, isHtml)
    );
  }, [to, cc, bcc, subject, body, attachments, signatureHtml, isHtml]);

  // Compute a simple hash of compose fields for dirty tracking
  const draftPgp = draftPgpValue(pgpMode, pgpInline);
  const computeHash = useCallback(() => {
    return `${to}|${cc}|${bcc}|${subject}|${body}|${draftPgp ?? ""}`;
  }, [to, cc, bcc, subject, body, draftPgp]);

  // Save draft function. When force=true, skip the hash guard (used for explicit save/close).
  // closing: compose is being closed; a failure brings it back (see onCloseSaveFailed).
  const saveDraft = useCallback(
    (force = false, closing = false) => {
      // Skip a redundant autosave tick if one is already in flight - the
      // server serializes saves per UUID anyway, so this just avoids an
      // extra IMAP round trip. Forced saves (close/Cmd+S) always go through,
      // since those are the last chance to persist final edits.
      if (!force && saveDraftMutation.isPending) return;

      const hash = computeHash();
      // Don't save if nothing changed (unless forced) or compose is empty
      if (!force && hash === lastSavedHashRef.current) return;
      if (!hasContent()) return;

      let currentDraftId = draftId;
      if (!currentDraftId) {
        currentDraftId = generateId();
        setDraftId(currentDraftId);
      }

      // Store only the user's typed content - quoted content is reconstructed
      // from the original message (via in_reply_to) when the draft is reopened.
      const draftHtmlBody = isHtml ? body : null;
      const draftTextBody = isHtml ? stripHtml(body) : body;
      // Reopening right after closing shows this, not the version the server
      // is still replacing.
      rememberDraft(currentDraftId, { to, cc, bcc, subject, body, isHtml, pgp: draftPgp });
      // Show the new subject and text in the Drafts list at once; the server
      // replaces the draft (under a new UID) a moment later and the list reloads.
      const source = useComposeStore.getState().draftSource;
      if (source) {
        const preview = (isHtml ? stripHtml(body) : body).replace(/\s+/g, " ").trim().slice(0, 200);
        queryClient.setQueryData<InfiniteData<MessagesResponse>>(["messages", source.folder], (old) =>
          old
            ? {
                ...old,
                pages: old.pages.map((page) => ({
                  ...page,
                  messages: page.messages.map((m) => (m.uid === source.uid ? { ...m, subject, snippet: preview } : m)),
                })),
              }
            : old,
        );
      }
      const uuid = currentDraftId;
      const vars = {
        uuid,
        to,
        cc,
        bcc,
        subject,
        textBody: draftTextBody,
        htmlBody: draftHtmlBody,
        inReplyTo: inReplyTo,
        references: references,
        // Kept in the draft (its From), so reopening it keeps the identity.
        fromIdentityId,
        // And its OpenPGP choice (X-Rave-Pgp).
        pgp: draftPgp,
        // And what a forward forwards (X-Rave-Forwarded).
        forwardOf,
      };
      // mutateAsync, not mutate: mutate's callbacks only run for the latest
      // call, and a failed save must never go unnoticed.
      saveDraftMutation
        .mutateAsync(vars)
        .then((res) => {
          // The saved copy has a new UID: later saves update that list row.
          const src = useComposeStore.getState().draftSource;
          if (src && res?.uid) useComposeStore.setState({ draftSource: { folder: src.folder, uid: res.uid } });
          lastSavedHashRef.current = hash;
          setLastSavedHash(hash);
          setSaveError(null);
          toast.dismiss(saveFailedToastId(uuid));
          setDraftSaved(true);
          setTimeout(() => setDraftSaved(false), 3000);
        })
        .catch((error: unknown) => {
          const reason = error instanceof Error ? error.message : String(error);
          setSaveError(reason);
          if (closing) closeSaveFailed(vars, reason);
        });
    },
    [
      computeHash,
      hasContent,
      to,
      cc,
      bcc,
      subject,
      body,
      isHtml,
      draftId,
      setDraftId,
      inReplyTo,
      references,
      forwardOf,
      fromIdentityId,
      draftPgp,
      saveDraftMutation,
      queryClient,
      closeSaveFailed,
    ]
  );

  // Auto-save every 15s when dialog is open
  useEffect(() => {
    if (!isOpen) return;
    const interval = setInterval(() => {
      saveDraft();
    }, 15000);
    return () => clearInterval(interval);
  }, [isOpen, saveDraft]);

  // Reset saved hash when dialog opens
  useEffect(() => {
    if (isOpen) {
      // Back after a failed save on close: still unsaved, keep the saved hash.
      if (reopenedUnsavedRef.current) {
        reopenedUnsavedRef.current = false;
        return;
      }
      const h = computeHash();
      lastSavedHashRef.current = h;
      setLastSavedHash(h);
      setSaveError(null);
    }
  }, [isOpen]); // eslint-disable-line react-hooks/exhaustive-deps

  const handleDiscard = useCallback(() => {
    if (hasContent()) {
      setShowDiscardAlert(true);
    } else {
      reset();
    }
  }, [hasContent, reset]);

  const confirmDiscard = useCallback(() => {
    setShowDiscardAlert(false);
    if (draftId) {
      forgetDraft(draftId);
      deleteDraftMutation.mutate(draftId);
    }
    reset();
  }, [draftId, deleteDraftMutation, reset]);

  // Save draft and close the dialog without discarding.
  const handleSaveAndClose = useCallback(() => {
    // Only save if the user actually changed something - pre-filled reply fields
    // (to/subject) count as content but not as a reason to save a draft.
    if (hasContent() && computeHash() !== lastSavedHashRef.current) {
      saveDraft(true, true);
    }
    void pruneRemovedInlineImages();
    closeCompose();
  }, [hasContent, saveDraft, closeCompose, computeHash, pruneRemovedInlineImages]);

  // Back in the Android app closes compose through this, so the draft is saved
  // exactly as when the window is closed by hand.
  // Registered once with a stable wrapper: handleSaveAndClose changes with every
  // compose edit, and setting the store on each change would re-render in a loop.
  useEffect(() => {
    saveAndCloseRef.current = handleSaveAndClose;
  }, [handleSaveAndClose]);
  useEffect(() => {
    useComposeStore.setState({ saveAndClose: () => saveAndCloseRef.current() });
    return () => useComposeStore.setState({ saveAndClose: null });
  }, []);

  const unsaved = hasContent() && computeHash() !== lastSavedHash && !draftSaved;

  return {
    saveDraftMutation,
    draftPgp,
    hasContent,
    saveDraft,
    draftSaved,
    saveError,
    unsaved,
    handleSaveAndClose,
    handleDiscard,
    confirmDiscard,
    showDiscardAlert,
    setShowDiscardAlert,
  };
}
