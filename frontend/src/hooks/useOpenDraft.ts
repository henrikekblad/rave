"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { useMessage, useMessageByMessageId } from "@/hooks/useMessages";
import { useGetDraftAttachments } from "@/hooks/useCompose";
import { useComposeStore } from "@/stores/useComposeStore";
import { dropTrackerMarkers } from "@/lib/blockedTrackers";
import { recallDraft } from "@/lib/recentDrafts";
import { extractHeader, buildReplyQuoteHtml, buildReplyQuoteText } from "@/lib/email-utils";
import { parseDraftPgp } from "@/lib/pgp/draftPgp";
import type { MessageDetail } from "@/types/message";

/** Parse the draft UUID from a Message-ID header value like `<uuid@draft>`. */
export function parseDraftUuid(rawHeaders: string): string | null {
  const match = rawHeaders.match(/Message-ID:\s*<([^@\s>]+)@draft>/i);
  return match ? match[1] : null;
}

/**
 * Opens a draft (its folder and UID, in any mailbox) in the composer, as a
 * click on a row of Drafts does, from the folder's list or a list over several
 * folders (All Drafts): its details first, then its attachments and, for a
 * reply, the message it answers (to rebuild the quote), then the composer.
 */
export function useOpenDraft(): (folder: string, uid: number) => void {
  // Step 1: click draft → fetch message detail → extract UUID + In-Reply-To → trigger step 2.
  // Step 2: wait for attachments + original message (if reply) → build quote → open compose.
  const openDraft = useComposeStore((s) => s.openDraft);
  const [pendingDraft, setPendingDraft] = useState<{ folder: string; uid: number } | null>(null);
  const [pendingDraftUuid, setPendingDraftUuid] = useState<string | null>(null);
  // Message-ID of the original message being replied to, set in step 1, cleared in step 2.
  const [pendingInReplyToId, setPendingInReplyToId] = useState<string | null>(null);
  // Holds the fetched detail between step 1 and step 2.
  const pendingDetailRef = useRef<MessageDetail | null>(null);

  const messageDetail = useMessage(pendingDraft?.folder ?? "", pendingDraft?.uid ?? 0);
  const draftAttachments = useGetDraftAttachments(pendingDraftUuid);
  // Fetch the original message being replied to so we can reconstruct the quote on reopen.
  const originalMessage = useMessageByMessageId(pendingInReplyToId);

  // Step 1: message detail arrives - save to ref, extract UUID + reply context.
  // The eslint-disable-line comments below are NOT stale - the lint step's
  // "unused eslint-disable directive" report for react-hooks/set-state-in-effect
  // on this block is a false positive. Removing them makes the linter fail
  // for real. Do not delete them based on that report.
  useEffect(() => {
    if (!pendingDraft || !messageDetail.data) return;
    const detail = messageDetail.data;
    pendingDetailRef.current = detail;
    setPendingDraft(null); // eslint-disable-line react-hooks/set-state-in-effect
    const uuid = parseDraftUuid(detail.raw_headers);
    if (uuid) {
      const inReplyTo = extractHeader(detail.raw_headers, "In-Reply-To");
      setPendingInReplyToId(inReplyTo || null); // eslint-disable-line react-hooks/set-state-in-effect
      setPendingDraftUuid(uuid); // eslint-disable-line react-hooks/set-state-in-effect -- triggers step 2
    } else {
      // No UUID (not saved via our API) - open with what we have, no quote.
      pendingDetailRef.current = null;
      openDraft({
        id: detail.uid.toString(),
        to: detail.to_addresses.map((a) => a.address).join(", "),
        cc: detail.cc_addresses.map((a) => a.address).join(", "),
        bcc: extractHeader(detail.raw_headers, "Bcc") ?? "",
        subject: detail.subject,
        body: detail.html ? dropTrackerMarkers(detail.html) : (detail.text ?? ""),
        inReplyTo: null,
        references: null,
        attachments: [],
        isHtml: !!detail.html,
        pgp: parseDraftPgp(extractHeader(detail.raw_headers, "X-Rave-Pgp")),
        forwardOf: extractHeader(detail.raw_headers, "X-Rave-Forwarded"),
      });
    }
  }, [pendingDraft, messageDetail.data, openDraft]);

  // Step 2: wait for attachments + original message (if reply), then open compose.
  // Same false-positive "unused eslint-disable directive" note as step 1 above
  // applies to the eslint-disable-line comments in this block.
  useEffect(() => {
    if (!pendingDraftUuid || draftAttachments.isPending) return;
    // If waiting on the original message for quote reconstruction, hold off.
    if (pendingInReplyToId && originalMessage.isPending) return;

    const uuid = pendingDraftUuid;
    const detail = pendingDetailRef.current;
    if (!detail) return;
    pendingDetailRef.current = null;
    setPendingDraftUuid(null); // eslint-disable-line react-hooks/set-state-in-effect
    setPendingInReplyToId(null); // eslint-disable-line react-hooks/set-state-in-effect

    const orig = originalMessage.data ?? null;
    const hasOrigHtml = !!(orig?.html && orig.html.trim());
    // Saved in this tab moments ago: newer than what the server returned.
    const local = recallDraft(uuid);

    openDraft({
      id: uuid,
      to: local?.to ?? detail.to_addresses.map((a) => a.address).join(", "),
      cc: local?.cc ?? detail.cc_addresses.map((a) => a.address).join(", "),
      bcc: local?.bcc ?? extractHeader(detail.raw_headers, "Bcc") ?? "",
      subject: local?.subject ?? detail.subject,
      body: local?.body ?? (detail.html ? dropTrackerMarkers(detail.html) : (detail.text ?? "")),
      inReplyTo: extractHeader(detail.raw_headers, "In-Reply-To") || null,
      references: extractHeader(detail.raw_headers, "References") || null,
      attachments: (draftAttachments.data?.attachments ?? []).map((a) => ({
        id: a.id,
        filename: a.filename,
        contentType: a.content_type,
        size: a.size,
        // Shown in the draft's text: an inline image, not a listed attachment.
        inline: (local?.body ?? detail.html ?? "").includes(`/attachments/${a.id}/content`),
      })),
      isHtml: local?.isHtml ?? !!detail.html,
      source: { folder: detail.folder_name, uid: detail.uid },
      fromAddress: detail.from_address,
      pgp: parseDraftPgp(local ? local.pgp : extractHeader(detail.raw_headers, "X-Rave-Pgp")),
      // A forward's draft: what it forwards, marked forwarded once sent.
      forwardOf: extractHeader(detail.raw_headers, "X-Rave-Forwarded"),
      quotedHtml: orig && hasOrigHtml
        ? buildReplyQuoteHtml(orig.html!, orig.from_address, orig.date)
        : null,
      quotedText: orig ? buildReplyQuoteText(orig.text, orig.from_address, orig.date) : null,
    });
  }, [
    pendingDraftUuid,
    draftAttachments.isPending,
    draftAttachments.data,
    pendingInReplyToId,
    originalMessage.isPending,
    originalMessage.data,
    openDraft,
  ]);

  return useCallback((folder: string, uid: number) => setPendingDraft({ folder, uid }), []);
}
