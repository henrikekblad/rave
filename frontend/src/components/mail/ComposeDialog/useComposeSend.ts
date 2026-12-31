"use client";

import { useCallback, useRef, useState } from "react";
import { toast } from "sonner";
import { rememberDraft } from "@/lib/recentDrafts";
import { useComposeStore } from "@/stores/useComposeStore";
import { useEnqueueOutbox, useCancelOutbox, type SendParams, type useSaveDraft } from "@/hooks/useCompose";
import type { PgpSendRequest } from "@/types/pgp";
import { useDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { needsAttachmentReminder } from "@/lib/attachmentReminder";
import { formatSendTime } from "@/lib/sendLater";
import { outgoingHtml } from "@/lib/email-utils";
import { translate } from "@/lib/i18n";
import { generateId, stripHtml } from "./utils";

/**
 * Send, Send later and Undo: the attachment reminder, the OpenPGP passphrase
 * before a signed or encrypted send, the queued send in the Outbox and its
 * undo toast.
 */
export function useComposeSend({
  saveDraftMutation,
  draftPgp,
  pruneRemovedInlineImages,
  uploadPending,
  hasPgpKeys,
}: {
  saveDraftMutation: ReturnType<typeof useSaveDraft>;
  draftPgp: string | null;
  pruneRemovedInlineImages: () => Promise<void>;
  uploadPending: boolean;
  hasPgpKeys: boolean;
}) {
  const {
    to,
    cc,
    bcc,
    subject,
    body,
    quotedHtml,
    quotedText,
    inReplyTo,
    references,
    forwardOf,
    draftId,
    attachments,
    fromIdentityId,
    isHtml,
    closeCompose,
    setDraftId,
    reset,
    pgpMode,
    followUpDays,
  } = useComposeStore();
  const enqueueMutation = useEnqueueOutbox();
  const cancelMutation = useCancelOutbox();
  const { data: displayPrefs } = useDisplayPreferences();
  // Asking for the OpenPGP passphrase before the send goes on.
  const [passphraseOpen, setPassphraseOpen] = useState(false);
  // Send / Send later held back by the attachment reminder (sendAt null = now).
  const [attachmentReminder, setAttachmentReminder] = useState<{ sendAt: Date | null } | null>(null);
  // "Send later" time of the send in progress, read by doSend (also after
  // the PGP passphrase prompt in between).
  const sendAtRef = useRef<Date | null>(null);

  // Enqueues the message on the server-side outbox (POST /api/outbox) and
  // shows the undo toast. The server owns the actual send timing - undo
  // deletes the queued entry - so a closed tab or crashed browser can no
  // longer silently drop a send the way the old client setTimeout did.
  // Compose fields aren't cleared until the undo window passes, so
  // clicking Undo reopens the dialog with the original content intact.
  /**
   * Send through the Outbox. `pgp` (OpenPGP) signs or encrypts the message's
   * body once the draft is saved: the server builds it (text, HTML, inline
   * images, attachments) and the browser signs or encrypts exactly that.
   */
  const doSend = useCallback((pgp?: ((params: SendParams) => Promise<PgpSendRequest>) | null) => {
    const sendAt = sendAtRef.current;
    sendAtRef.current = null;
    let plainText: string;
    let sendHtml: string | null;
    if (isHtml) {
      // Only the user's own part as in the editor; the quote keeps its own look.
      const fullHtml = outgoingHtml(body) + (quotedHtml ?? "");
      plainText = stripHtml(body) + (quotedText ? "\n" + quotedText : "");
      // Convert preview URLs back to cid: references for the email MIME body
      sendHtml = fullHtml.replace(
        /(?:https?:\/\/[^/"']+)?(?:\/[^"'\s]*)?\/api\/drafts\/[^/]+\/attachments\/([^/?"']+)\/content(?:\?[^"'\s)]*)?/g,
        (_match, attId) => `cid:${attId}`
      );
    } else {
      plainText = body + (quotedText ? "\n" + quotedText : "");
      sendHtml = null;
    }
    // A message sent later is first saved as a draft, so cancelling it in
    // the Outbox puts it back in Drafts (it stays there until sent, like an
    // undoable send).
    const saveForLater = async (): Promise<string | null> => {
      if (!sendAt) return draftId;
      const id = draftId ?? generateId();
      if (!draftId) setDraftId(id);
      rememberDraft(id, { to, cc, bcc, subject, body, isHtml, pgp: draftPgp });
      await saveDraftMutation.mutateAsync({
        uuid: id,
        to,
        cc,
        bcc,
        subject,
        textBody: isHtml ? stripHtml(body) : body,
        htmlBody: isHtml ? body : null,
        inReplyTo,
        references,
        fromIdentityId,
        pgp: draftPgp,
        forwardOf,
      });
      return id;
    };
    // Removed inline images must not go along as attachments.
    void pruneRemovedInlineImages().then(saveForLater).then(async (sendDraftId) => {
      const params: SendParams = {
        to,
        cc,
        bcc,
        subject,
        body: plainText,
        htmlBody: sendHtml,
        inReplyTo,
        references,
        forwardOf,
        draftId: sendDraftId,
        fromIdentityId,
        sendAt,
        followUpDays,
      };
      let pgpParams: PgpSendRequest | null = null;
      if (pgp) {
        try {
          pgpParams = await pgp(params);
        } catch (e) {
          // Nothing was queued: back to the message.
          toast.error(e instanceof Error ? e.message : translate("compose.pgp")("failed"));
          useComposeStore.setState({ isOpen: true });
          return;
        }
      }
      enqueueMutation.mutate({ ...params, pgp: pgpParams }, {
        onSuccess: (data) => {
          const tt = translate("compose.toast");
          const undoLabel = translate("common")("undo");
          if (data.replaced_scheduled) {
            toast.info(tt("alsoScheduled"));
          }
          if (sendAt) {
            // Undo for a few seconds reopens the message as it was; after
            // that it is cancelled from the Outbox.
            const clearTimer = setTimeout(() => {
              toast.dismiss(`outbox-${data.id}`);
              reset();
            }, 6000);
            toast.success(tt("scheduledFor", { time: formatSendTime(sendAt) }), {
              id: `outbox-${data.id}`,
              duration: 6500,
              action: {
                label: undoLabel,
                onClick: () => {
                  clearTimeout(clearTimer);
                  cancelMutation.mutate(data.id);
                  useComposeStore.setState({ isOpen: true });
                },
              },
            });
            return;
          }
          const delayMs = (displayPrefs?.undo_send_delay ?? 5) * 1000;
          if (delayMs === 0) {
            toast.success(tt("sent"));
            reset();
            return;
          }
          const label = tt("sendingMessage", { mode: pgpParams?.mode ?? "none" });
          const clearTimer = setTimeout(() => {
            toast.dismiss(`outbox-${data.id}`);
            reset();
          }, delayMs);
          toast(label, {
            id: `outbox-${data.id}`,
            duration: delayMs + 500,
            action: {
              label: undoLabel,
              onClick: () => {
                clearTimeout(clearTimer);
                cancelMutation.mutate(data.id);
                useComposeStore.setState({ isOpen: true });
              },
            },
          });
        },
        onError: (error) => {
          toast.error(translate("compose.toast")("queueFailed", { error: error.message }));
          // Nothing was queued (e.g. an address that is not one): back to the message.
          useComposeStore.setState({ isOpen: true });
        },
      });
    }).catch((error: unknown) => {
      // Saving the draft for a later send failed: nothing was queued.
      toast.error(translate("compose.toast")("saveForLaterFailed", { error: error instanceof Error ? error.message : String(error) }));
      useComposeStore.setState({ isOpen: true });
    });
  }, [
    pruneRemovedInlineImages,
    to,
    cc,
    bcc,
    subject,
    body,
    quotedHtml,
    quotedText,
    isHtml,
    inReplyTo,
    references,
    forwardOf,
    draftId,
    setDraftId,
    saveDraftMutation,
    fromIdentityId,
    draftPgp,
    followUpDays,
    displayPrefs,
    enqueueMutation,
    cancelMutation,
    reset,
  ]);

  // Send now (sendAt null) or later, once the attachment reminder is past.
  const proceedSend = useCallback((sendAt: Date | null) => {
    sendAtRef.current = sendAt;

    // If PGP mode is active and we have keys, prompt for passphrase first.
    if (pgpMode !== "off" && hasPgpKeys) {
      setPassphraseOpen(true);
      return;
    }

    closeCompose();
    doSend();
  }, [closeCompose, doSend, pgpMode, hasPgpKeys]);

  const handleSend = useCallback((sendAt: Date | null = null) => {
    if (!to.trim() && !cc.trim() && !bcc.trim()) return;
    // Not without the files still going on it (a forward's, or ones picked).
    if (useComposeStore.getState().attachmentsLoading > 0 || uploadPending) return;

    if (needsAttachmentReminder(body, isHtml, attachments.length)) {
      setAttachmentReminder({ sendAt });
      return;
    }
    proceedSend(sendAt);
  }, [to, cc, bcc, body, isHtml, attachments.length, proceedSend, uploadPending]);

  const confirmAttachmentReminder = () => {
    const pending = attachmentReminder;
    setAttachmentReminder(null);
    if (pending) proceedSend(pending.sendAt);
  };

  return {
    doSend,
    handleSend,
    sending: enqueueMutation.isPending,
    passphraseOpen,
    setPassphraseOpen,
    attachmentReminderOpen: attachmentReminder !== null,
    cancelAttachmentReminder: () => setAttachmentReminder(null),
    confirmAttachmentReminder,
  };
}
