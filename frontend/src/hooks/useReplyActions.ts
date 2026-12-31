"use client";

import { useCallback } from "react";
import { useComposeStore } from "@/stores/useComposeStore";
import { apiGet } from "@/lib/api";
import { dropTrackerMarkers } from "@/lib/blockedTrackers";
import { parseDraftPgp } from "@/lib/pgp/draftPgp";
import { messageHasInlinePgp } from "@/lib/pgp/inlineParse";
import {
  extractHeader,
  buildReplySubject,
  buildForwardSubject,
  buildReplyQuoteHtml,
  buildReplyQuoteText,
  buildForwardBody,
  buildForwardBodyHtml,
  buildReferences,
} from "@/lib/email-utils";
import { formatRecipients, replyRecipients } from "@/lib/replyRecipients";
import type { EmailAddress, MessageDetail } from "@/types/message";
import { useReplyIdentity } from "@/hooks/useReplyIdentity";
import { useMyAddresses } from "@/hooks/useMyAddresses";
import { useForwardAttachments, type ForwardReplacement } from "@/hooks/useForwardAsAttachment";
import type { ReplyDraftRef } from "@/hooks/useCompose";

function formatAddressList(addresses: EmailAddress[]): string {
  return addresses.map((a) => (a.name ? `${a.name} <${a.address}>` : a.address)).join(", ");
}

/** Reply, Reply all and Forward on a message's details. */
export interface ReplyActions {
  /**
   * Reply (or with `all`, reply to all): the reply draft already saved for
   * the message (`existing`, see useReplyDraft) opens again, else a new reply.
   */
  reply: (data: MessageDetail, opts: { all: boolean; existing: ReplyDraftRef | null }) => Promise<void>;
  /** Forward, with its attachments (`replace`: one of them as another file, its signed copy). */
  forward: (data: MessageDetail, replace?: ForwardReplacement) => void;
}

/**
 * Reply, Reply all and Forward on a message, as the reading pane's buttons
 * and the message row's menu (#171) do them.
 */
export function useReplyActions(): ReplyActions {
  const replyIdentity = useReplyIdentity();
  const myAddresses = useMyAddresses();
  const forwardAttachments = useForwardAttachments();

  const reply = useCallback(
    async (data: MessageDetail, { all, existing }: { all: boolean; existing: ReplyDraftRef | null }) => {
      const messageId = extractHeader(data.raw_headers, "Message-ID");
      const refs = extractHeader(data.raw_headers, "References");
      const hasHtml = !!(data.html && data.html.trim());

      if (existing && existing.imap_uid != null) {
        const [draftDetail, attachmentsRes] = await Promise.all([
          apiGet<MessageDetail>(`/messages/${encodeURIComponent(existing.draft_folder_id)}/${existing.imap_uid}`),
          apiGet<{ attachments: { id: string; filename: string; content_type: string; size: number }[] }>(
            `/drafts/${existing.uuid}/attachments`,
          ).catch(() => ({ attachments: [] })),
        ]);
        useComposeStore.getState().openDraft({
          id: existing.uuid,
          to: draftDetail.to_addresses.map((a) => a.address).join(", "),
          cc: draftDetail.cc_addresses.map((a) => a.address).join(", "),
          bcc: extractHeader(draftDetail.raw_headers, "Bcc") ?? "",
          subject: draftDetail.subject,
          body: draftDetail.html ? dropTrackerMarkers(draftDetail.html) : (draftDetail.text ?? ""),
          inReplyTo: messageId,
          references: buildReferences(refs, messageId),
          attachments: attachmentsRes.attachments.map((a) => ({
            id: a.id,
            filename: a.filename,
            contentType: a.content_type,
            size: a.size,
          })),
          isHtml: !!draftDetail.html,
          pgp: parseDraftPgp(extractHeader(draftDetail.raw_headers, "X-Rave-Pgp")),
          quotedHtml: hasHtml ? buildReplyQuoteHtml(data.html!, data.from_address, data.date) : null,
          quotedText: buildReplyQuoteText(data.text, data.from_address, data.date),
        });
        return;
      }

      const { to, cc } = replyRecipients(data, myAddresses, { all });
      useComposeStore.getState().openReply({
        to: formatRecipients(to),
        cc: all ? formatRecipients(cc) : "",
        subject: buildReplySubject(data.subject),
        body: hasHtml ? "<p></p>" : "",
        quotedHtml: hasHtml ? buildReplyQuoteHtml(data.html!, data.from_address, data.date) : null,
        quotedText: buildReplyQuoteText(data.text, data.from_address, data.date),
        inReplyTo: messageId,
        references: buildReferences(refs, messageId),
        fromIdentityId: replyIdentity(data),
        isHtml: hasHtml,
        pgpInline: messageHasInlinePgp(data),
      });
    },
    [myAddresses, replyIdentity],
  );

  const forward = useCallback(
    (data: MessageDetail, replace?: ForwardReplacement) => {
      const hasHtml = !!(data.html && data.html.trim());
      const toList = formatAddressList(data.to_addresses);
      useComposeStore.getState().openForward({
        subject: buildForwardSubject(data.subject),
        body: hasHtml
          ? buildForwardBodyHtml(data.html!, data.from_address, data.date, data.subject, toList)
          : buildForwardBody(data.text, data.from_address, data.date, data.subject, toList),
        isHtml: hasHtml,
        // Marked forwarded on the server once this is sent.
        forwardOf: extractHeader(data.raw_headers, "Message-ID"),
      });
      if (replace) forwardAttachments(data, replace);
      else forwardAttachments(data);
    },
    [forwardAttachments],
  );

  return { reply, forward };
}
