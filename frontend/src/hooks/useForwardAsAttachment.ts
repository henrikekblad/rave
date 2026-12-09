"use client";

import { useCallback } from "react";
import { toast } from "sonner";
import { apiFile } from "@/lib/api";
import { buildForwardSubject } from "@/lib/email-utils";
import { useTranslations } from "@/lib/i18n";
import { attachSharedFiles } from "@/hooks/useShareLaunch";
import { rawMessagePath } from "@/hooks/useDownloadEml";
import { useComposeStore } from "@/stores/useComposeStore";
import type { MessageDetail } from "@/types/message";

/** Whether the forward opened for this message is still the open message. */
function forwardStillOpen(): boolean {
  const store = useComposeStore.getState();
  return store.isOpen && store.mode === "forward";
}

/**
 * A forward takes the message's attachments along, as other mail programs
 * do: each fetched from the server and put on the new message like a dropped
 * file (images shown in the text come along with the HTML).
 */
export async function attachForwardedFiles(message: MessageDetail): Promise<void> {
  const listed = message.attachments.filter((a) => !a.inline);
  if (listed.length === 0) return;
  const base = `/messages/${encodeURIComponent(message.folder_id)}/${message.uid}/attachments`;
  const files = await Promise.all(
    listed.map(async (a) => {
      const file = await apiFile(`${base}/${encodeURIComponent(a.id)}`);
      return new File([file], a.filename || file.name, { type: a.content_type || file.type });
    }),
  );
  if (!forwardStillOpen()) return;
  await attachSharedFiles(files);
}

/** Forward with the message's attachments; a failure to fetch them is said, the message stays open. */
export function useForwardAttachments(): (message: MessageDetail) => void {
  const t = useTranslations("reader.actions");
  return useCallback(
    (message: MessageDetail) => {
      attachForwardedFiles(message).catch((e: unknown) =>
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
      useComposeStore.getState().openForward({ subject: buildForwardSubject(message.subject), body: "<p></p>", isHtml: true });
      try {
        const file = await apiFile(rawMessagePath(message));
        // Closed meanwhile, or another message opened: nothing to attach it to.
        if (!forwardStillOpen()) return;
        const eml = file.type ? file : new File([file], file.name, { type: "message/rfc822" });
        await attachSharedFiles([eml]);
      } catch (e) {
        toast.error(t("forwardAsAttachmentFailed", { error: e instanceof Error ? e.message : String(e) }));
      }
    },
    [t],
  );
}
