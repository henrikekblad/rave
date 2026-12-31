"use client";

import { useCallback, useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Popover } from "radix-ui";
import { Send, X, RotateCcw, AlertTriangle, Clock, CalendarClock, FilePen, Pencil, Trash2 } from "lucide-react";
import { toast } from "sonner";
import {
  useOutboxList,
  useCancelOutbox,
  useRetryOutbox,
  useSendNowOutbox,
  useDeleteDraft,
} from "@/hooks/useCompose";
import type { DraftAttachmentsResponse, OutboxEntry } from "@/hooks/useCompose";
import { apiGet } from "@/lib/api";
import { cleanRecipient } from "@/lib/recipients";
import { generateId } from "@/components/mail/ComposeDialog/utils";
import { useComposeStore } from "@/stores/useComposeStore";
import { useAuthStore } from "@/stores/useAuthStore";
import { forgetDraft } from "@/lib/recentDrafts";
import { formatSendTime } from "@/lib/sendLater";
import { useUiStore } from "@/stores/useUiStore";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";

/** Server send time ("2026-12-07T07:00:00Z", UTC) as a local Date. */
function sendAfterDate(entry: OutboxEntry): Date {
  return new Date(entry.send_after);
}

/**
 * Take a queued or failed send out of the Outbox and open it in the editor,
 * with its attachments (kept with the draft until a send succeeds). The entry
 * is removed only once everything for the editor is fetched, so nothing is lost.
 */
function useEditOutboxEntry() {
  const queryClient = useQueryClient();
  const cancelMutation = useCancelOutbox();
  const [busy, setBusy] = useState(false);
  const edit = useCallback(
    async (entry: OutboxEntry) => {
      setBusy(true);
      try {
        const draftId = entry.draft_id ?? generateId();
        const attachments = entry.draft_id
          ? (
              await queryClient.fetchQuery({
                queryKey: ["draft-attachments", draftId],
                queryFn: () => apiGet<DraftAttachmentsResponse>(`/drafts/${draftId}/attachments`),
                staleTime: 0,
              })
            ).attachments
          : [];
        const isHtml = !!entry.html_body?.trim();
        // Inline images went to the queue as cid: references; the editor shows them by URL.
        const accountId = useAuthStore.getState().activeAccountId;
        const base = process.env.NEXT_PUBLIC_BASE_PATH || "";
        const body = isHtml
          ? entry.html_body!.replace(/cid:([A-Za-z0-9._-]+)/g, (match, id: string) =>
              attachments.some((a) => a.id === id)
                ? `${base}/api/drafts/${draftId}/attachments/${id}/content` +
                  (accountId ? `?account_id=${encodeURIComponent(accountId)}` : "")
                : match,
            )
          : entry.text_body;
        await cancelMutation.mutateAsync(entry.id);
        const compose = useComposeStore.getState();
        compose.openDraft({
          id: draftId,
          to: entry.to_addrs.map(cleanRecipient).join(", "),
          cc: entry.cc_addrs.map(cleanRecipient).join(", "),
          bcc: entry.bcc_addrs.map(cleanRecipient).join(", "),
          subject: entry.subject,
          body,
          inReplyTo: entry.in_reply_to,
          references: entry.references_hdr,
          forwardOf: entry.forwarded,
          attachments: attachments.map((a) => ({
            id: a.id,
            filename: a.filename,
            contentType: a.content_type,
            size: a.size,
            inline: body.includes(`/attachments/${a.id}/content`),
          })),
          isHtml,
        });
        compose.setFromIdentityId(entry.from_identity_id);
        useUiStore.getState().setOutboxOpen(false);
      } catch (error) {
        toast.error(error instanceof Error ? error.message : String(error));
      } finally {
        setBusy(false);
      }
    },
    [queryClient, cancelMutation],
  );
  return { edit, busy };
}

function EditButton({ entry }: { entry: OutboxEntry }) {
  const t = useTranslations("shell.outbox");
  const { edit, busy } = useEditOutboxEntry();
  return (
    <button
      type="button"
      onClick={() => void edit(entry)}
      disabled={busy || entry.state === "sending"}
      aria-label={t("edit")}
      title={t("editHint")}
      className={iconButton}
    >
      <Pencil className="size-4" />
    </button>
  );
}

const iconButton =
  "rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50";

/** Actions for a message scheduled with "Send later". */
function ScheduledActions({ entry }: { entry: OutboxEntry }) {
  const t = useTranslations("shell.outbox");
  const tc = useTranslations("common");
  const cancelMutation = useCancelOutbox();
  const sendNowMutation = useSendNowOutbox();
  const deleteDraftMutation = useDeleteDraft();
  const busy = cancelMutation.isPending || sendNowMutation.isPending || entry.state === "sending";

  const fail = (error: Error) => toast.error(error.message);

  return (
    <>
      <button
        type="button"
        onClick={() => sendNowMutation.mutate(entry.id, { onError: fail })}
        disabled={busy}
        aria-label={t("sendNow")}
        title={t("sendNow")}
        className={iconButton}
      >
        <Send className="size-4" />
      </button>
      <button
        type="button"
        onClick={() =>
          cancelMutation.mutate(entry.id, {
            onSuccess: () => toast.success(t("movedToDrafts")),
            onError: fail,
          })
        }
        disabled={busy}
        aria-label={t("cancelToDrafts")}
        title={t("cancelToDraftsHint")}
        className={iconButton}
      >
        <FilePen className="size-4" />
      </button>
      <button
        type="button"
        onClick={() =>
          cancelMutation.mutate(entry.id, {
            onSuccess: () => {
              if (entry.draft_id) {
                forgetDraft(entry.draft_id);
                deleteDraftMutation.mutate(entry.draft_id);
              }
              toast.success(t("scheduledDiscarded"));
            },
            onError: fail,
          })
        }
        disabled={busy}
        aria-label={tc("discard")}
        title={tc("discard")}
        className={iconButton}
      >
        <Trash2 className="size-4" />
      </button>
    </>
  );
}

function OutboxRow({ entry }: { entry: OutboxEntry }) {
  const t = useTranslations("shell.outbox");
  const tc = useTranslations("common");
  const cancelMutation = useCancelOutbox();
  const retryMutation = useRetryOutbox();
  const recipient = entry.to_addrs[0] ?? t("noRecipient");
  const extra = entry.to_addrs.length - 1;
  const scheduled = entry.scheduled && entry.state !== "failed";

  return (
    <div className="flex items-start gap-2 border-b border-border px-3 py-2 last:border-b-0">
      <div className="mt-0.5 shrink-0 text-muted-foreground">
        {entry.state === "failed" ? (
          <AlertTriangle className="size-4 text-destructive" />
        ) : scheduled ? (
          <CalendarClock className="size-4" />
        ) : (
          <Clock className="size-4" />
        )}
      </div>
      <div className="min-w-0 flex-1">
        <p className="truncate text-sm font-medium">
          {entry.subject || t("noSubject")}
        </p>
        <p className="truncate text-xs text-muted-foreground">
          {t("to", { recipient, extra })}
        </p>
        {scheduled && (
          <p className="truncate text-xs text-muted-foreground">
            {entry.state === "sending" ? t("sending") : t("scheduled", { time: formatSendTime(sendAfterDate(entry)) })}
          </p>
        )}
        {entry.state === "failed" && entry.fail_reason && (
          <p className="mt-1 truncate text-xs text-destructive" title={entry.fail_reason}>
            {entry.fail_reason}
          </p>
        )}
      </div>
      <div className="flex shrink-0 items-center gap-1">
        {scheduled ? (
          <ScheduledActions entry={entry} />
        ) : (
          <>
            <EditButton entry={entry} />
            {entry.state === "failed" ? (
              <button
                type="button"
                onClick={() => retryMutation.mutate(entry.id)}
                disabled={retryMutation.isPending}
                aria-label={t("retrySend")}
                className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
              >
                <RotateCcw className="size-4" />
              </button>
            ) : null}
            <button
              type="button"
              onClick={() => cancelMutation.mutate(entry.id)}
              disabled={cancelMutation.isPending || entry.state === "sending"}
              aria-label={entry.state === "failed" ? tc("discard") : t("cancelSend")}
              className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
            >
              <X className="size-4" />
            </button>
          </>
        )}
      </div>
    </div>
  );
}

/** Row + panel showing outbox entries still scheduled or permanently failed -
 * lets the user cancel a queued send or retry a failed one, and send a
 * message scheduled for later now, move it back to Drafts, or discard it. Rendered inline
 * in the folder sidebar (like Drafts/Sent), only while non-empty, since it's
 * staged/not-yet-real mail rather than a top-level app. */
export function OutboxFolderRow() {
  const t = useTranslations("shell.outbox");
  const { data } = useOutboxList();
  const entries = data?.entries ?? [];
  const shouldAnimate = useUiStore((s) => s.effectiveAnimationMode) !== "off";
  const open = useUiStore((s) => s.outboxOpen);
  const setOpen = useUiStore((s) => s.setOutboxOpen);
  const empty = entries.length === 0;
  // Closed when the last entry goes, so it doesn't pop open with the next one.
  useEffect(() => {
    if (empty && open) setOpen(false);
  }, [empty, open, setOpen]);

  if (empty) return null;

  const failedCount = entries.filter((e) => e.state === "failed").length;

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <button
          type="button"
          aria-label={t("ariaLabel", { count: entries.length })}
          className="flex w-full items-center gap-2 rounded-md py-2 pl-2 pr-3 text-sm font-medium text-sidebar-foreground transition-colors hover:bg-sidebar-foreground/10"
        >
          <Send className="size-4 shrink-0" />
          <span className="flex-1 truncate text-left">{t("title")}</span>
          <span
            className={cn(
              "min-w-[20px] rounded-full px-1.5 py-0.5 text-center text-xs font-semibold",
              failedCount > 0 ? "bg-destructive text-white" : "bg-primary text-primary-foreground",
            )}
          >
            {entries.length}
          </span>
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          className={cn(
            "z-50 w-80 rounded-lg border border-border bg-background shadow-lg",
            shouldAnimate && "duration-150 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95",
          )}
          side="right"
          align="start"
          sideOffset={8}
        >
          <div className="border-b border-border px-3 py-2">
            <p className="text-sm font-medium">{t("title")}</p>
          </div>
          <div className="max-h-80 overflow-y-auto">
            {entries.map((entry) => (
              <OutboxRow key={entry.id} entry={entry} />
            ))}
          </div>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
