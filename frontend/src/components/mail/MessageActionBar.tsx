"use client";

import { useSwipeActions } from "@/hooks/useSwipeActions";
import { useState, useMemo } from "react";
import {
  Reply,
  ReplyAll,
  Forward,
  Trash2,
  Archive,
  Star,
  Mail,
  MailOpen,
  ShieldOff,
  ShieldCheck,
  Loader2,
  Printer,
  AlarmClockOff,
} from "lucide-react";
import { AnimatePresence, motion } from "framer-motion";
import { toast } from "sonner";
import { useUiStore } from "@/stores/useUiStore";
import {
  useMessage,
  useUpdateFlags,
  useMoveMessage,
  useDeleteMessage,
} from "@/hooks/useMessages";
import { MoveToFolderMenu } from "./MoveToFolderMenu";
import { TagPicker } from "./TagPicker";
import { Button } from "@/components/ui/button";
import { ActionTooltip, ActionTooltipProvider } from "./ActionTooltip";
import { useComposeStore } from "@/stores/useComposeStore";
import { useReportSpam, useReportHam } from "@/hooks/useSpamReport";
import { useAuthStore } from "@/stores/useAuthStore";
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
import type { EmailAddress, MessageDetail } from "@/types/message";
import { useReplyIdentity } from "@/hooks/useReplyIdentity";
import { useReplyDraft } from "@/hooks/useCompose";
import { apiGet } from "@/lib/api";
import { createFadeSlideVariants, createScaleFadeVariants } from "@/lib/motion/variants";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import { usePrintMessage } from "@/hooks/usePrintMessage";
import { useJunkSender } from "@/hooks/useFilters";
import { useSnoozedFolder } from "@/hooks/useSnooze";
import { SnoozeMenu, useSnoozeWithUndo, useUnsnoozeNow } from "./SnoozeMenu";
import { useTranslations } from "@/lib/i18n";
import { rememberUndo, useShortcutHandlers } from "@/lib/shortcuts/handlers";

/** Find the identity whose email matches one of the To/CC addresses. */
function formatAddressList(addresses: EmailAddress[]): string {
  return addresses
    .map((a) => (a.name ? `${a.name} <${a.address}>` : a.address))
    .join(", ");
}

export function MessageActionBar() {
  const t = useTranslations("reader.actions");
  const tt = useTranslations("reader.toasts");
  const tc = useTranslations("common");
  const activeFolder = useUiStore((s) => s.activeFolder);
  const selectedMessageUid = useUiStore((s) => s.selectedMessageUid);
  const updateFlags = useUpdateFlags();
  const moveMessage = useMoveMessage();
  const { folders: specialFolders, archiveOpen } = useSwipeActions();
  const archiveFolder = specialFolders.archive;
  const spamFolder = specialFolders.spam;
  const inSpam = spamFolder !== null && activeFolder === spamFolder;
  const deleteMessage = useDeleteMessage();
  const reportSpam = useReportSpam();
  const junkSender = useJunkSender();
  const reportHam = useReportHam();

  const { data } = useMessage(activeFolder, selectedMessageUid ?? 0);
  const replyIdentity = useReplyIdentity();
  const messageId = data ? extractHeader(data.raw_headers, "Message-ID") : null;
  const { data: replyDraft } = useReplyDraft(messageId);

  const disabled = !data;
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const shouldAnimate = effectiveAnimationMode !== "off";
  const barMotionProps = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);
  const feedbackMotionProps = useMemo(() => createScaleFadeVariants(effectiveAnimationMode), [effectiveAnimationMode]);
  const serializedFeedbackMotionProps = useMemo(() => JSON.stringify(feedbackMotionProps), [feedbackMotionProps]);
  const [actionFeedback, setActionFeedback] = useState<"delete" | "archive" | "move" | null>(null);

  const snoozedFolder = useSnoozedFolder();
  const inSnoozed = activeFolder === snoozedFolder;
  const snoozeMenuOpen = useUiStore((s) => s.snoozeMenuOpen);
  const setSnoozeMenuOpen = useUiStore((s) => s.setSnoozeMenuOpen);
  const snoozeWithUndo = useSnoozeWithUndo();
  const unsnoozeNow = useUnsnoozeNow();
  const printMessage = usePrintMessage();

  const deleteLabel = activeFolder === "Trash" ? t("deletePermanently") : t("moveToTrash");
  const isSeen = data?.flags.includes("\\Seen") ?? false;
  const isFlagged = data?.flags.includes("\\Flagged") ?? false;

  // Reply All is redundant for 1-to-1 conversations (no other recipients besides sender + me)
  const isDirectConversation = (() => {
    if (!data) return false;
    const myEmail = useAuthStore.getState().activeAccount()?.email ?? "";
    const otherRecipients = [...data.to_addresses, ...data.cc_addresses].filter(
      (a) =>
        a.address.toLowerCase() !== myEmail.toLowerCase() &&
        a.address.toLowerCase() !== data.from_address.toLowerCase(),
    );
    return otherRecipients.length === 0;
  })();

  // Open an existing reply draft, reusing the already-loaded original message for the quote.
  // `replyDraft` is pre-fetched by useReplyDraft so this is synchronous in the common case.
  const openExistingReplyDraft = async (
    refs: string | null,
    originalData: MessageDetail,
  ) => {
    const existing = replyDraft ?? null;
    if (!existing || existing.imap_uid == null) return false;

    const hasOrigHtml = !!(originalData.html && originalData.html.trim());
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
      body: draftDetail.html ?? draftDetail.text ?? "",
      inReplyTo: messageId,
      references: buildReferences(refs, messageId),
      attachments: attachmentsRes.attachments.map((a) => ({
        id: a.id,
        filename: a.filename,
        contentType: a.content_type,
        size: a.size,
      })),
      isHtml: !!draftDetail.html,
      quotedHtml: hasOrigHtml
        ? buildReplyQuoteHtml(originalData.html!, originalData.from_address, originalData.date)
        : null,
      quotedText: buildReplyQuoteText(originalData.text, originalData.from_address, originalData.date),
    });
    return true;
  };

  const handleReply = async () => {
    if (!data) return;
    const refs = extractHeader(data.raw_headers, "References");

    if (await openExistingReplyDraft(refs, data)) return;

    const matchedId = replyIdentity(data);
    const hasHtml = !!(data.html && data.html.trim());
    useComposeStore.getState().openReply({
      to: data.from_address,
      cc: "",
      subject: buildReplySubject(data.subject),
      body: hasHtml ? "<p></p>" : "",
      quotedHtml: hasHtml ? buildReplyQuoteHtml(data.html!, data.from_address, data.date) : null,
      quotedText: buildReplyQuoteText(data.text, data.from_address, data.date),
      inReplyTo: messageId,
      references: buildReferences(refs, messageId),
      fromIdentityId: matchedId,
      isHtml: hasHtml,
    });
  };

  const handleReplyAll = async () => {
    if (!data) return;
    const myEmail = useAuthStore.getState().activeAccount()?.email ?? "";
    const refs = extractHeader(data.raw_headers, "References");

    if (await openExistingReplyDraft(refs, data)) return;

    const replyTo = data.from_address;
    const allRecipients = [
      ...data.to_addresses,
      ...data.cc_addresses,
    ].filter(
      (a) =>
        a.address.toLowerCase() !== myEmail.toLowerCase() &&
        a.address.toLowerCase() !== data.from_address.toLowerCase(),
    );
    const ccList = allRecipients.map((a) => a.address).join(", ");
    const matchedId = replyIdentity(data);
    const hasHtml = !!(data.html && data.html.trim());
    useComposeStore.getState().openReply({
      to: replyTo,
      cc: ccList,
      subject: buildReplySubject(data.subject),
      body: hasHtml ? "<p></p>" : "",
      quotedHtml: hasHtml ? buildReplyQuoteHtml(data.html!, data.from_address, data.date) : null,
      quotedText: buildReplyQuoteText(data.text, data.from_address, data.date),
      inReplyTo: messageId,
      references: buildReferences(refs, messageId),
      fromIdentityId: matchedId,
      isHtml: hasHtml,
    });
  };

  const handleForward = () => {
    if (!data) return;
    const toList = formatAddressList(data.to_addresses);
    const hasHtml = !!(data.html && data.html.trim());
    useComposeStore.getState().openForward({
      subject: buildForwardSubject(data.subject),
      body: hasHtml
        ? buildForwardBodyHtml(data.html!, data.from_address, data.date, data.subject, toList)
        : buildForwardBody(data.text, data.from_address, data.date, data.subject, toList),
      isHtml: hasHtml,
    });
  };

  /**
   * Move right away (so you can go through mail quickly) and offer Undo, which
   * moves the message back using its new UID in the destination.
   */
  const moveWithUndo = (toFolder: string, label: string) => {
    if (!data) return;
    const uid = data.uid;
    const folder = activeFolder;
    moveMessage.mutate(
      { fromFolder: folder, toFolder, uid },
      {
        onSettled: () => setActionFeedback(null),
        onSuccess: (res) => {
          const newUid = res?.new_uid;
          const undo = () =>
            newUid &&
            moveMessage.mutate(
              { fromFolder: toFolder, toFolder: folder, uid: newUid },
              { onError: (e) => toast.error(tt("undoFailed", { error: e.message })) },
            );
          if (newUid) rememberUndo(undo);
          toast(label, {
            duration: 5000,
            action: newUid ? { label: tc("undo"), onClick: undo } : undefined,
          });
        },
        onError: (e) => toast.error(tt("failed", { error: e.message })),
      },
    );
  };

  const handleDelete = () => {
    if (!data) return;
    setActionFeedback("delete");
    if (activeFolder !== "Trash") {
      moveWithUndo("Trash", tt("movedToTrash"));
      return;
    }
    // Deleting from Trash is permanent, so it still waits a moment for Undo.
    const uid = data.uid;
    const folder = activeFolder;
    let cancelled = false;
    const undo = () => { cancelled = true; setActionFeedback(null); };
    rememberUndo(undo);
    toast(tt("permanentlyDeleted"), {
      duration: 5000,
      action: { label: tc("undo"), onClick: undo },
    });
    setTimeout(() => {
      if (cancelled) return;
      deleteMessage.mutate(
        { folder, uid },
        { onSettled: () => setActionFeedback(null) },
      );
    }, 5000);
  };

  // The same as the archive swipe: the whole conversation in this folder, into
  // the server's archive folder (special use or a common name).
  const handleArchive = () => {
    if (!data) return;
    setActionFeedback("archive");
    void archiveOpen(data, activeFolder).finally(() => setActionFeedback(null));
  };

  const handleJunk = async () => {
    if (!data) return;
    if (!spamFolder) {
      toast.error(tt("junkFolderMissing"));
      return;
    }
    const uid = data.uid;
    const folder = activeFolder;
    const sender = data.from_address;
    reportSpam.mutate({ folder, uid });
    try {
      await moveMessage.mutateAsync({ fromFolder: folder, toFolder: spamFolder, uid });
    } catch (error) {
      toast.error(tt("failed", { error: error instanceof Error ? error.message : String(error) }));
      return;
    }
    toast(tt("movedToSpam"), {
      duration: 8000,
      description: sender ? tt("fromSender", { sender }) : undefined,
      action: sender
        ? {
            label: tt("alwaysJunkSender"),
            onClick: () =>
              junkSender.mutate(
                { address: sender, blocked: true },
                {
                  onSuccess: () => toast.success(tt("senderJunked", { sender })),
                  onError: (e) => toast.error(tt("couldNotAddSender", { error: e.message })),
                },
              ),
          }
        : undefined,
    });
  };

  const handleNotJunk = async () => {
    if (!data) return;
    if (!spamFolder) {
      toast.error(tt("junkFolderMissing"));
      return;
    }
    const uid = data.uid;
    const sender = data.from_address;
    reportHam.mutate({ folder: spamFolder, uid });
    try {
      await moveMessage.mutateAsync({ fromFolder: spamFolder, toFolder: "INBOX", uid });
    } catch (error) {
      toast.error(tt("failed", { error: error instanceof Error ? error.message : String(error) }));
      return;
    }
    // Stop filing this sender as junk if they were blocked (no-op otherwise).
    if (sender) {
      junkSender.mutate(
        { address: sender, blocked: false },
        { onSuccess: (r) => { if (r.changed) toast(tt("senderUnjunked", { sender })); } },
      );
    }
  };

  const handleToggleStar = () => {
    if (!data) return;
    updateFlags.mutate({
      folder: activeFolder,
      uid: data.uid,
      flags: ["\\Flagged"],
      add: !isFlagged,
    });
  };

  const handleToggleRead = () => {
    if (!data) return;
    updateFlags.mutate({
      folder: activeFolder,
      uid: data.uid,
      flags: ["\\Seen"],
      add: !isSeen,
    });
  };

  // The keyboard shortcuts for the open message do what these buttons do.
  const moveMenuOpen = useUiStore((s) => s.moveMenuOpen);
  const setMoveMenuOpen = useUiStore((s) => s.setMoveMenuOpen);
  const tagMenuOpen = useUiStore((s) => s.tagMenuOpen);
  const setTagMenuOpen = useUiStore((s) => s.setTagMenuOpen);
  useShortcutHandlers("reader", {
    reply: () => void handleReply(),
    replyAll: () => void handleReplyAll(),
    forward: handleForward,
    archive: () => {
      if (data && archiveFolder && activeFolder !== archiveFolder) handleArchive();
    },
    delete: handleDelete,
    spam: () => {
      if (!inSpam) void handleJunk();
    },
    star: handleToggleStar,
  });

  return (
    <ActionTooltipProvider>
    <AnimatedDiv
      data-testid="message-action-bar-transition"
      variants={barMotionProps}
      initial="initial"
      animate="animate"
      exit="exit"
      className="flex shrink-0 flex-wrap items-center gap-0.5 border-b border-border px-2 py-1"
    >
      {/* Reply */}
      <ActionTooltip label={t("reply")}>
        <Button aria-label={t("reply")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled} onClick={handleReply}>
          <Reply className="size-4" />
          <span className="hidden xl:inline">{t("reply")}</span>
        </Button>
      </ActionTooltip>

      {/* Reply All — disabled for 1-to-1 conversations */}
      <ActionTooltip label={t("replyAll")}>
        <Button aria-label={t("replyAll")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled || isDirectConversation} onClick={handleReplyAll}>
          <ReplyAll className="size-4" />
          <span className="hidden xl:inline">{t("replyAll")}</span>
        </Button>
      </ActionTooltip>

      {/* Forward */}
      <ActionTooltip label={t("forward")}>
        <Button aria-label={t("forward")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled} onClick={handleForward}>
          <Forward className="size-4" />
          <span className="hidden xl:inline">{t("forward")}</span>
        </Button>
      </ActionTooltip>

      <div className="mx-0.5 h-5 w-px shrink-0 bg-border" />

      {/* Delete */}
      <ActionTooltip label={deleteLabel}>
      <Button aria-label={deleteLabel} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled} onClick={handleDelete}>
        {shouldAnimate ? (
          <AnimatePresence mode="wait" initial={false}>
            <motion.span
              key={actionFeedback === "delete" ? "delete-busy" : "delete-idle"}
              data-testid="message-action-delete-feedback-transition"
              data-motion-props={serializedFeedbackMotionProps}
              initial="initial"
              animate="animate"
              exit="exit"
              variants={feedbackMotionProps}
              className="inline-flex"
            >
              {actionFeedback === "delete" ? (
                <Loader2 className="size-4 animate-spin" />
              ) : (
                <Trash2 className="size-4" />
              )}
            </motion.span>
          </AnimatePresence>
        ) : (
          <Trash2 className="size-4" />
        )}
        <span className="hidden xl:inline">{deleteLabel}</span>
      </Button>
      </ActionTooltip>

      {/* Archive */}
      <ActionTooltip label={t("archive")}>
      <Button aria-label={t("archive")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled || !archiveFolder || activeFolder === archiveFolder} onClick={handleArchive}>
        {shouldAnimate ? (
          <AnimatePresence mode="wait" initial={false}>
            <motion.span
              key={actionFeedback === "archive" ? "archive-busy" : "archive-idle"}
              data-testid="message-action-archive-feedback-transition"
              data-motion-props={serializedFeedbackMotionProps}
              initial="initial"
              animate="animate"
              exit="exit"
              variants={feedbackMotionProps}
              className="inline-flex"
            >
              {actionFeedback === "archive" ? (
                <Loader2 className="size-4 animate-spin" />
              ) : (
                <Archive className="size-4" />
              )}
            </motion.span>
          </AnimatePresence>
        ) : (
          <Archive className="size-4" />
        )}
        <span className="hidden xl:inline">{t("archive")}</span>
      </Button>
      </ActionTooltip>

      {/* Snooze (in the Snoozed folder: a new time), and Unsnooze there */}
      <SnoozeMenu
        open={snoozeMenuOpen && !disabled}
        onOpenChange={setSnoozeMenuOpen}
        disabled={disabled || activeFolder === "Trash"}
        onPick={(at) => {
          if (!data) return;
          snoozeWithUndo(activeFolder, [data.uid], at);
        }}
      />
      {inSnoozed && (
        <ActionTooltip label={t("unsnoozeHint")}>
          <Button aria-label={t("unsnooze")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled} onClick={() => data && unsnoozeNow([data.uid])}>
            <AlarmClockOff className="size-4" />
            <span className="hidden xl:inline">{t("unsnooze")}</span>
          </Button>
        </ActionTooltip>
      )}

      {/* Move to */}
      {shouldAnimate ? (
        <AnimatePresence mode="wait" initial={false}>
          <motion.span
            key={actionFeedback === "move" ? "move-busy" : "move-idle"}
            data-testid="message-action-move-feedback-transition"
            data-motion-props={serializedFeedbackMotionProps}
            initial="initial"
            animate="animate"
            exit="exit"
            variants={feedbackMotionProps}
            className="inline-flex"
          >
            {actionFeedback === "move" ? (
              <Button variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled>
                <Loader2 className="size-4 animate-spin" />
                <span className="hidden xl:inline">{t("moveTo")}</span>
              </Button>
            ) : disabled ? (
              <Button variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled>
                <span className="hidden xl:inline">{t("moveTo")}</span>
              </Button>
            ) : (
              <MoveToFolderMenu
                currentFolder={activeFolder}
                open={moveMenuOpen}
                onOpenChange={setMoveMenuOpen}
                onMove={(toFolder) => {
                  setActionFeedback("move");
                  moveMessage.mutate(
                    { fromFolder: activeFolder, toFolder, uid: data.uid },
                    { onSettled: () => setActionFeedback(null) },
                  );
                }}
              />
            )}
          </motion.span>
        </AnimatePresence>
      ) : disabled ? (
        <Button variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled>
          <span className="hidden xl:inline">{t("moveTo")}</span>
        </Button>
      ) : (
        <MoveToFolderMenu
          currentFolder={activeFolder}
          open={moveMenuOpen}
          onOpenChange={setMoveMenuOpen}
          onMove={(toFolder) => {
            moveMessage.mutate({ fromFolder: activeFolder, toFolder, uid: data.uid });
          }}
        />
      )}

      {/* Junk / Not Junk */}
      {inSpam ? (
        <ActionTooltip label={t("notJunkHint")}>
          <Button aria-label={t("notJunk")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled} onClick={handleNotJunk}>
            <ShieldCheck className="size-4" />
            <span className="hidden xl:inline">{t("notJunkShort")}</span>
          </Button>
        </ActionTooltip>
      ) : (
        <ActionTooltip label={t("markAsJunk")}>
          <Button aria-label={t("markAsJunk")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled} onClick={handleJunk}>
            <ShieldOff className="size-4" />
            <span className="hidden xl:inline">{t("junk")}</span>
          </Button>
        </ActionTooltip>
      )}

      {/* Star/Unstar */}
      <ActionTooltip label={isFlagged ? t("unstar") : t("star")}>
      <Button aria-label={isFlagged ? t("unstar") : t("star")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled} onClick={handleToggleStar}>
        {shouldAnimate ? (
          <AnimatePresence mode="wait" initial={false}>
            <motion.span
              key={isFlagged ? "flagged" : "unflagged"}
              data-testid="message-action-star-feedback-transition"
              data-motion-props={serializedFeedbackMotionProps}
              initial="initial"
              animate="animate"
              exit="exit"
              variants={feedbackMotionProps}
              className="inline-flex"
            >
              {isFlagged ? (
                <Star className="size-4 fill-primary text-primary" />
              ) : (
                <Star className="size-4" />
              )}
            </motion.span>
          </AnimatePresence>
        ) : isFlagged ? (
          <Star className="size-4 fill-primary text-primary" />
        ) : (
          <Star className="size-4" />
        )}
        <span className="hidden xl:inline">{isFlagged ? t("unstar") : t("star")}</span>
      </Button>
      </ActionTooltip>

      {/* Mark read/unread */}
      <ActionTooltip label={isSeen ? t("markAsUnread") : t("markAsRead")}>
      <Button aria-label={isSeen ? t("markAsUnread") : t("markAsRead")} variant="ghost" size="sm" className="shrink-0 gap-1.5" disabled={disabled} onClick={handleToggleRead}>
        {shouldAnimate ? (
          <AnimatePresence mode="wait" initial={false}>
            <motion.span
              key={isSeen ? "seen" : "unseen"}
              data-testid="message-action-read-feedback-transition"
              data-motion-props={serializedFeedbackMotionProps}
              initial="initial"
              animate="animate"
              exit="exit"
              variants={feedbackMotionProps}
              className="inline-flex"
            >
              {isSeen ? (
                <MailOpen className="size-4" />
              ) : (
                <Mail className="size-4" />
              )}
            </motion.span>
          </AnimatePresence>
        ) : isSeen ? (
          <MailOpen className="size-4" />
        ) : (
          <Mail className="size-4" />
        )}
        <span className="hidden xl:inline">{isSeen ? t("unread") : t("read")}</span>
      </Button>
      </ActionTooltip>

      {/* Print */}
      <ActionTooltip label={t("print")}>
      <Button
        aria-label={t("print")}
        variant="ghost"
        size="sm"
        className="shrink-0 gap-1.5"
        disabled={disabled}
        onClick={() => {
          if (data) printMessage(data);
        }}
      >
        <Printer className="size-4" />
        <span className="hidden xl:inline">{t("print")}</span>
      </Button>
      </ActionTooltip>

      {/* Tags */}
      {data && (
        <TagPicker folder={activeFolder} uid={data.uid} open={tagMenuOpen} onOpenChange={setTagMenuOpen} />
      )}
    </AnimatedDiv>
    </ActionTooltipProvider>
  );
}
