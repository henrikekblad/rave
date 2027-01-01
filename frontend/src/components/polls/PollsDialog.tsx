"use client";

import { useState } from "react";
import { toast } from "sonner";
import { create } from "zustand";
import { ChevronLeft, Copy, ExternalLink, Share2, Trash2 } from "lucide-react";
import { useConfirm } from "@/components/ui/AlertDialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/Dialog";
import { LocalLinkNote } from "@/components/shared/LocalLinkNote";
import { openComposeFromMailto } from "@/hooks/useMailtoLaunch";
import { useDeletePoll, usePolls } from "@/hooks/usePolls";
import { errorMessage } from "@/lib/apiErrors";
import { absoluteUrl } from "@/lib/booking";
import { chatShareText, offerShare } from "@/lib/chatShare";
import { copyText } from "@/lib/clipboard";
import { useTranslations } from "@/lib/i18n";
import type { OwnerPoll, PollSummary } from "@/types/poll";
import type { OwnCalendar } from "@/types/calendar";
import { PollDetails } from "./PollDetails";
import { PollForm } from "./PollForm";

/** Which calendar's meeting polls are open (the quick list's popover closes as it opens). */
export const usePollsEditor = create<{ calendar: OwnCalendar | null; open: (c: OwnCalendar) => void; close: () => void }>((set) => ({
  calendar: null,
  open: (calendar) => set({ calendar }),
  close: () => set({ calendar: null }),
}));

/**
 * Share a poll's link: a new mail with it, or (when chat or Notes is on)
 * a chat room's composer or a note (`lib/chatShare`).
 */
export function sharePoll(title: string, url: string): void {
  const toMail = () => {
    openComposeFromMailto(`mailto:?subject=${encodeURIComponent(title)}&body=${encodeURIComponent(url)}`);
  };
  void offerShare({ text: chatShareText(title, "", url), files: [] }, toMail, { title, text: "", url });
}

function PollRow({ poll, base, onOpen }: { poll: PollSummary; base: string | null; onOpen: () => void }) {
  const t = useTranslations("polls.owner");
  const remove = useDeletePoll();
  const confirm = useConfirm();
  const url = absoluteUrl(poll.path, base);
  const status = poll.status === "decided" ? t("statusDecided") : poll.status === "closed" ? t("statusClosed") : t("statusOpen");
  return (
    <li className="flex flex-wrap items-center gap-2 rounded-md border border-border p-3">
      <button type="button" className="min-w-0 flex-1 text-left" onClick={onOpen} data-testid="poll-row">
        <p className="truncate text-sm font-medium">{poll.title}</p>
        <p className="truncate text-xs text-muted-foreground">
          {status} · {poll.audience === "link" ? t("audienceLink") : t("audienceInvited")} · {t("answeredCount", { n: poll.answered, total: poll.participants })}
        </p>
      </button>
      <Button size="icon-sm" variant="ghost" aria-label={t("copyLink")} title={t("copyLink")} onClick={async () => (await copyText(url)) && toast.success(t("copied"))}>
        <Copy className="size-4" />
      </Button>
      <Button size="icon-sm" variant="ghost" aria-label={t("share")} title={t("share")} onClick={() => sharePoll(poll.title, url)}>
        <Share2 className="size-4" />
      </Button>
      <Button size="icon-sm" variant="ghost" asChild>
        <a href={url} target="_blank" rel="noopener noreferrer" aria-label={t("openPage")} title={t("openPage")}>
          <ExternalLink className="size-4" />
        </a>
      </Button>
      <Button
        size="icon-sm"
        variant="ghost"
        className="text-destructive"
        aria-label={t("deletePoll")}
        title={t("deletePoll")}
        onClick={async () => {
          if (await confirm({ title: t("deleteTitle", { name: poll.title }), message: t("deleteMessage"), confirmLabel: t("deleteConfirm"), destructive: true })) {
            remove.mutate(poll.id, { onError: (e: Error) => toast.error(t("failed", { error: errorMessage(e) })) });
          }
        }}
      >
        <Trash2 className="size-4" />
      </Button>
    </li>
  );
}

/**
 * One poll as its organiser sees it: back to the list, its link to copy or
 * share, and its answers with picking the time (PollDetails). In a
 * calendar's polls and in the overview of bookings and polls.
 */
export function PollShow({ id, poll, base, back, onBack, onEdit }: { id: number; poll: PollSummary | undefined; base: string | null; back?: string; onBack: () => void; onEdit: (poll: OwnerPoll) => void }) {
  const t = useTranslations("polls.owner");
  const url = poll ? absoluteUrl(poll.path, base) : null;
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="ghost" onClick={onBack}>
          <ChevronLeft className="size-4" />
          {back ?? t("back")}
        </Button>
        <h3 className="min-w-0 flex-1 truncate text-sm font-medium">{poll?.title}</h3>
        {url && poll && (
          <>
            <Button size="sm" variant="outline" onClick={async () => (await copyText(url)) && toast.success(t("copied"))}>
              <Copy className="size-4" />
              {t("copyLink")}
            </Button>
            <Button size="sm" variant="outline" onClick={() => sharePoll(poll.title, url)}>
              <Share2 className="size-4" />
              {t("share")}
            </Button>
          </>
        )}
      </div>
      <LocalLinkNote kind="calendar" />
      <PollDetails id={id} onEdit={onEdit} />
    </div>
  );
}

/**
 * A calendar's meeting polls (#328): the list, a new poll's form, and a
 * poll's answers with picking the time.
 */
export function PollsDialog({ calendar, onClose }: { calendar: OwnCalendar; onClose: () => void }) {
  const t = useTranslations("polls.owner");
  const tq = useTranslations("calendar.quickList");
  const { data } = usePolls();
  const [view, setView] = useState<{ kind: "list" } | { kind: "new" } | { kind: "edit"; poll: OwnerPoll } | { kind: "show"; id: number }>({ kind: "list" });
  const polls = (data?.polls ?? []).filter((p) => p.calendar_id === calendar.id);
  const name = calendar.name || tq("raveCalendar");
  const shown = view.kind === "show" ? (data?.polls ?? []).find((p) => p.id === view.id) : undefined;

  let body;
  if (view.kind === "new" || view.kind === "edit") {
    body = (
      <PollForm
        calendarId={calendar.id}
        poll={view.kind === "edit" ? view.poll : null}
        onDone={(saved) => setView(saved ? { kind: "show", id: saved.id } : view.kind === "edit" ? { kind: "show", id: view.poll.id } : { kind: "list" })}
      />
    );
  } else if (view.kind === "show") {
    body = <PollShow id={view.id} poll={shown} base={data?.base ?? null} onBack={() => setView({ kind: "list" })} onEdit={(poll) => setView({ kind: "edit", poll })} />;
  } else {
    body = (
      <div className="space-y-3">
        <p className="text-xs text-muted-foreground">{t("hint")}</p>
        {data && !data.public && <p className="rounded-md bg-muted/50 px-3 py-2 text-xs text-muted-foreground">{t("publicOff")}</p>}
        <LocalLinkNote kind="calendar" />
        {polls.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("noPolls")}</p>
        ) : (
          <ul className="space-y-2" data-testid="polls-list">
            {polls.map((p) => (
              <PollRow key={p.id} poll={p} base={data?.base ?? null} onOpen={() => setView({ kind: "show", id: p.id })} />
            ))}
          </ul>
        )}
        <Button size="sm" onClick={() => setView({ kind: "new" })} data-testid="new-poll">
          {t("newPoll")}
        </Button>
      </div>
    );
  }

  return (
    <Dialog title={t("dialogTitle", { name })} onClose={onClose} size="lg" dismissOnOutside={false} testId="polls-dialog">
      {body}
    </Dialog>
  );
}

/** The dialog of the calendar whose polls are open (mounted once, in the calendar). */
export function PollsHost() {
  const calendar = usePollsEditor((s) => s.calendar);
  const close = usePollsEditor((s) => s.close);
  if (!calendar) return null;
  return <PollsDialog key={calendar.id} calendar={calendar} onClose={close} />;
}
