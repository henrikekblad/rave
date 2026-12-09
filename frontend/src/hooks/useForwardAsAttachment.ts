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
        const store = useComposeStore.getState();
        if (!store.isOpen || store.mode !== "forward") return;
        const eml = file.type ? file : new File([file], file.name, { type: "message/rfc822" });
        await attachSharedFiles([eml]);
      } catch (e) {
        toast.error(t("forwardAsAttachmentFailed", { error: e instanceof Error ? e.message : String(e) }));
      }
    },
    [t],
  );
}
