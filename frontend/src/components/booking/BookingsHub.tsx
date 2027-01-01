"use client";

import { useState, type ReactNode } from "react";
import { toast } from "sonner";
import { create } from "zustand";
import { CalendarClock, Copy, ExternalLink, Plus, Rss, Share2 } from "lucide-react";
import { useConfirm } from "@/components/ui/AlertDialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/Dialog";
import { DrawerItem } from "@/components/shared/TabDrawer";
import { LocalLinkNote } from "@/components/shared/LocalLinkNote";
import { useBookingPages, useDeleteCalendarLink } from "@/hooks/useBooking";
import { useOwnCalendarList } from "@/hooks/useOwnCalendars";
import { useServerCapability } from "@/hooks/usePgp";
import { usePolls } from "@/hooks/usePolls";
import { errorMessage } from "@/lib/apiErrors";
import { absoluteUrl } from "@/lib/booking";
import { capitalizeFirst, formatCalendarDate, formatClock } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { BookingMode, BookingPage, CalendarLink, ListedBookingPage } from "@/types/booking";
import type { OwnerPoll, PollSummary } from "@/types/poll";
import { PollForm } from "@/components/polls/PollForm";
import { PollShow, sharePoll } from "@/components/polls/PollsDialog";
import { BookingPageForm } from "./BookingPageForm";
import { PageBookings, copy } from "./BookingPagesDialog";

/*
 * Bookings and polls (board card #342): every booking page, share link and
 * meeting poll of the user's calendars in one place, with what waits for
 * them, and + Meeting poll / + Booking page with a choice of calendar. The
 * calendar's ⋯ menus keep their per-calendar dialogs; this reuses their
 * forms and details.
 */

export type HubView =
  | { kind: "list" }
  | { kind: "newPoll" }
  | { kind: "newPage" }
  | { kind: "poll"; id: number }
  | { kind: "editPoll"; poll: OwnerPoll }
  | { kind: "editPage"; page: BookingPage };

/**
 * Whether the overview is open and on what. `direct`: opened straight on a
 * new poll or page (the new-event menu), so cancelling closes it instead of
 * going to the list (until the list is shown).
 */
export const useBookingsHub = create<{ view: HubView | null; direct: boolean; open: (view?: HubView) => void; show: (view: HubView) => void; close: () => void }>((set) => ({
  view: null,
  direct: false,
  open: (view = { kind: "list" }) => set({ view, direct: view.kind !== "list" }),
  show: (view) => set((s) => ({ view, direct: view.kind === "list" ? false : s.direct })),
  close: () => set({ view: null, direct: false }),
}));

/**
 * How many things wait for the user: polls whose voting ended without a time
 * (a time to pick) and bookings waiting for approval. Nothing while the
 * server has no booking pages (demo).
 */
export function useBookingsWaiting(): number {
  const on = useServerCapability("calendar_booking", false);
  const polls = usePolls(on).data?.polls ?? [];
  const pages = useBookingPages(on).data?.pages ?? [];
  if (!on) return 0;
  return polls.filter((p) => p.waiting).length + pages.reduce((n, p) => n + p.pending, 0);
}

/**
 * *Bookings and polls* in the calendar's side panel: opens the overview; a
 * count says how many things wait for the user there.
 */
export function BookingsHubEntry({ className }: { className?: string }) {
  const t = useTranslations("booking.hub");
  const on = useServerCapability("calendar_booking", false);
  const open = useBookingsHub((s) => s.open);
  const waiting = useBookingsWaiting();
  if (!on) return null;
  const label = waiting > 0 ? t("entryWaiting", { count: waiting }) : t("entry");
  return (
    <button
      type="button"
      onClick={() => open()}
      aria-label={label}
      title={label}
      data-testid="bookings-hub-entry"
      className={cn("flex min-h-8 w-full items-center gap-2 rounded-md px-2 text-sm text-muted-foreground hover:bg-accent/60 hover:text-foreground", className)}
    >
      <CalendarClock className="size-4 shrink-0" aria-hidden />
      <span className="min-w-0 flex-1 truncate text-left">{t("entry")}</span>
      {waiting > 0 && (
        <span aria-hidden className="min-w-5 rounded-full bg-primary px-1.5 text-center text-xs font-medium leading-5 text-primary-foreground" data-testid="bookings-hub-count">
          {waiting}
        </span>
      )}
    </button>
  );
}

/** *Bookings and polls* in the calendar's menu on phones (the drawer), with what waits there. */
export function BookingsHubDrawerItem({ onDone }: { onDone: () => void }) {
  const t = useTranslations("booking.hub");
  const on = useServerCapability("calendar_booking", false);
  const waiting = useBookingsWaiting();
  if (!on) return null;
  return (
    <DrawerItem
      icon={<CalendarClock className="size-4" />}
      label={t("entry")}
      count={waiting}
      onClick={() => {
        onDone();
        useBookingsHub.getState().open();
      }}
    />
  );
}

/** The user's own calendars, which may have booking pages and polls (as their ⋯ menus offer). */
function useCalendarName() {
  const own = useOwnCalendarList();
  const tq = useTranslations("calendar.quickList");
  return (id: number) => {
    const c = own.find((x) => x.id === id);
    return c ? c.name || tq("raveCalendar") : "";
  };
}

function when(s: { start: string; end: string }): string {
  const a = new Date(s.start);
  return `${capitalizeFirst(formatCalendarDate(a, "weekdayDayMonth"))} ${formatClock(a)}–${formatClock(new Date(s.end))}`;
}

/**
 * Which of the user's own calendars a new poll or page goes into: the
 * default one first. Shared and subscribed calendars cannot have them.
 */
export function HubCalendarChoice({ value, onChange }: { value: number; onChange: (id: number) => void }) {
  const t = useTranslations("booking.hub");
  const own = useOwnCalendarList();
  const tq = useTranslations("calendar.quickList");
  if (own.length <= 1) return null;
  return (
    <label className="flex flex-wrap items-center gap-2 text-sm">
      <span>{t("calendar")}</span>
      <select
        className="h-8 min-w-0 flex-1 rounded-md border border-border bg-background px-2 text-sm"
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
        data-testid="hub-calendar"
      >
        {own.map((c) => (
          <option key={c.id} value={c.id}>
            {c.name || tq("raveCalendar")}
          </option>
        ))}
      </select>
    </label>
  );
}

function useDefaultCalendar(): number {
  const own = useOwnCalendarList();
  return (own.find((c) => c.default) ?? own[0])?.id ?? 0;
}

function NewPoll({ onSaved, onCancel }: { onSaved: (poll: OwnerPoll) => void; onCancel: () => void }) {
  const first = useDefaultCalendar();
  const [calendar, setCalendar] = useState<number | null>(null);
  const chosen = calendar ?? first;
  return (
    <div className="space-y-4">
      <HubCalendarChoice value={chosen} onChange={setCalendar} />
      <PollForm calendarId={chosen} poll={null} onDone={(saved) => (saved ? onSaved(saved) : onCancel())} />
    </div>
  );
}

function NewPage({ onDone }: { onDone: (saved: boolean) => void }) {
  const t = useTranslations("booking.hub");
  const to = useTranslations("booking.owner");
  const first = useDefaultCalendar();
  const [calendar, setCalendar] = useState<number | null>(null);
  const [mode, setMode] = useState<BookingMode>("free");
  const chosen = calendar ?? first;
  return (
    <div className="space-y-4">
      <HubCalendarChoice value={chosen} onChange={setCalendar} />
      <fieldset className="flex flex-wrap items-center gap-3 text-sm">
        <legend className="sr-only">{t("kind")}</legend>
        {(["free", "slots"] as const).map((m) => (
          <label key={m} className="flex items-center gap-1.5">
            <input type="radio" name="hub-page-mode" className="size-4" checked={mode === m} onChange={() => setMode(m)} data-testid={`hub-mode-${m}`} />
            {m === "free" ? to("modeFree") : to("modeSlots")}
          </label>
        ))}
      </fieldset>
      <BookingPageForm key={mode} calendarId={chosen} page={null} mode={mode} onDone={(saved) => onDone(!!saved)} />
    </div>
  );
}

/** A row's copy-link and open-the-page buttons. */
function LinkButtons({ url, copyLabel, openLabel, done }: { url: string; copyLabel: string; openLabel: string; done: string }) {
  return (
    <>
      <Button size="icon-sm" variant="ghost" aria-label={copyLabel} title={copyLabel} onClick={() => void copy(url, done)}>
        <Copy className="size-4" />
      </Button>
      <Button size="icon-sm" variant="ghost" asChild>
        <a href={url} target="_blank" rel="noopener noreferrer" aria-label={openLabel} title={openLabel}>
          <ExternalLink className="size-4" />
        </a>
      </Button>
    </>
  );
}

function PollLine({ poll, base, calendar, onOpen }: { poll: PollSummary; base: string | null; calendar: string; onOpen: () => void }) {
  const t = useTranslations("booking.hub");
  const tp = useTranslations("polls.owner");
  const url = absoluteUrl(poll.path, base);
  const status = poll.waiting
    ? t("pollWaiting")
    : poll.status === "decided"
      ? poll.picked
        ? t("pollPicked", { when: when(poll.picked) })
        : tp("statusDecided")
      : poll.status === "closed"
        ? tp("statusClosed")
        : tp("answeredCount", { n: poll.answered, total: poll.participants });
  return (
    <li className="flex flex-wrap items-center gap-2 p-2" data-testid="hub-poll" data-waiting={poll.waiting || undefined}>
      <button type="button" className="min-w-0 flex-1 text-left" onClick={onOpen}>
        <p className="flex items-center gap-1.5 truncate text-sm font-medium">
          {poll.waiting && <span aria-hidden className="size-2 shrink-0 rounded-full bg-primary" />}
          <span className="truncate">{poll.title}</span>
        </p>
        <p className={cn("truncate text-xs", poll.waiting ? "font-medium text-primary" : "text-muted-foreground")}>
          {calendar ? `${calendar} · ` : ""}
          {status}
        </p>
      </button>
      <LinkButtons url={url} copyLabel={tp("copyLink")} openLabel={tp("openPage")} done={tp("copied")} />
      <Button size="icon-sm" variant="ghost" aria-label={tp("share")} title={tp("share")} onClick={() => sharePoll(poll.title, url)}>
        <Share2 className="size-4" />
      </Button>
      <Button size="sm" variant="outline" onClick={onOpen}>
        {t("open")}
      </Button>
    </li>
  );
}

function PageLine({ page, base, calendar, onEdit }: { page: ListedBookingPage; base: string | null; calendar: string; onEdit: () => void }) {
  const t = useTranslations("booking.hub");
  const to = useTranslations("booking.owner");
  const [showing, setShowing] = useState(false);
  const url = absoluteUrl(page.path, base);
  const hosts = page.mode === "slots" ? to("modeSlots") : page.rules.team === "collective" ? t("teamAll") : page.rules.team === "round_robin" ? t("teamTurn") : t("onlyMe");
  const coming = page.coming > 0 ? t("coming", { count: page.coming }) : t("noneComing");
  return (
    <li className="space-y-2 p-2" data-testid="hub-page">
      <div className="flex flex-wrap items-center gap-2">
        <button type="button" className="min-w-0 flex-1 text-left" onClick={onEdit}>
          <p className={cn("flex items-center gap-1.5 truncate text-sm font-medium", !page.enabled && "text-muted-foreground line-through")}>
            {page.pending > 0 && <span aria-hidden className="size-2 shrink-0 rounded-full bg-primary" />}
            <span className="truncate">{page.title}</span>
          </p>
          <p className="truncate text-xs text-muted-foreground">
            {calendar ? `${calendar} · ` : ""}
            {hosts} · {coming}
            {page.pending > 0 && <span className="font-medium text-primary">{` · ${t("pending", { count: page.pending })}`}</span>}
            {!page.enabled && ` · ${to("disabled")}`}
          </p>
        </button>
        <LinkButtons url={url} copyLabel={to("copyLink")} openLabel={to("openPage")} done={to("copied")} />
        <Button size="sm" variant="outline" onClick={onEdit}>
          {to("edit")}
        </Button>
        <Button size="sm" variant="outline" aria-expanded={showing} onClick={() => setShowing(!showing)}>
          {to("bookings")}
        </Button>
      </div>
      {showing && <PageBookings page={page} />}
    </li>
  );
}

function LinkLine({ link, base, calendar }: { link: CalendarLink; base: string | null; calendar: string }) {
  const t = useTranslations("booking.hub");
  const tl = useTranslations("booking.links");
  const remove = useDeleteCalendarLink();
  const confirm = useConfirm();
  const url = absoluteUrl(link.path, base);
  const level = link.level === "busy" ? tl("levelBusy") : link.level === "titles" ? tl("levelTitles") : tl("levelFull");
  return (
    <li className="flex flex-wrap items-center gap-2 p-2" data-testid="hub-link">
      <div className="min-w-0 flex-1">
        <p className="truncate text-sm font-medium">{calendar || t("link")}</p>
        <p className="truncate text-xs text-muted-foreground">{level}</p>
      </div>
      <LinkButtons url={url} copyLabel={tl("copyPage")} openLabel={t("openLink")} done={tl("copied")} />
      <Button size="icon-sm" variant="ghost" aria-label={tl("copyFeed")} title={tl("copyFeed")} onClick={() => void copy(absoluteUrl(link.feed, base), tl("copied"))}>
        <Rss className="size-4" />
      </Button>
      <Button
        size="sm"
        variant="ghost"
        className="text-destructive"
        onClick={async () => {
          if (await confirm({ title: tl("revokeTitle"), message: tl("revokeMessage"), confirmLabel: tl("revoke"), destructive: true })) {
            remove.mutate(link.id, { onError: (e: Error) => toast.error(tl("failed", { error: errorMessage(e) })) });
          }
        }}
      >
        {tl("revoke")}
      </Button>
    </li>
  );
}

function Section({ title, children, testId }: { title: string; children: ReactNode; testId: string }) {
  return (
    <section className="space-y-1.5" data-testid={testId}>
      <h3 className="text-xs font-medium text-muted-foreground">{title}</h3>
      <ul className="divide-y divide-border rounded-md border border-border">{children}</ul>
    </section>
  );
}

/** Polls waiting for a time first, then open ones, then the rest (the server's order within). */
const pollRank = (p: PollSummary) => (p.waiting ? 0 : p.status === "open" ? 1 : 2);

function HubList() {
  const t = useTranslations("booking.hub");
  const show = useBookingsHub((s) => s.show);
  const name = useCalendarName();
  const { data: booking } = useBookingPages();
  const { data: polls } = usePolls();
  const pollList = [...(polls?.polls ?? [])].sort((a, b) => pollRank(a) - pollRank(b));
  const pages = booking?.pages ?? [];
  const links = booking?.links ?? [];
  const loaded = booking !== undefined && polls !== undefined;
  return (
    <div className="space-y-4" data-testid="hub-list">
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="outline" onClick={() => show({ kind: "newPoll" })} data-testid="hub-new-poll">
          <Plus className="size-4" aria-hidden />
          {t("newPoll")}
        </Button>
        <Button size="sm" variant="outline" onClick={() => show({ kind: "newPage" })} data-testid="hub-new-page">
          <Plus className="size-4" aria-hidden />
          {t("newPage")}
        </Button>
      </div>
      {booking && !booking.public && <p className="rounded-md bg-muted/50 px-3 py-2 text-xs text-muted-foreground">{t("publicOff")}</p>}
      <LocalLinkNote kind="calendar" />
      {loaded && pollList.length === 0 && pages.length === 0 && links.length === 0 && <p className="text-sm text-muted-foreground">{t("empty")}</p>}
      {pollList.length > 0 && (
        <Section title={t("polls")} testId="hub-polls">
          {pollList.map((p) => (
            <PollLine key={p.id} poll={p} base={polls?.base ?? null} calendar={name(p.calendar_id)} onOpen={() => show({ kind: "poll", id: p.id })} />
          ))}
        </Section>
      )}
      {pages.length > 0 && (
        <Section title={t("pages")} testId="hub-pages">
          {pages.map((p) => (
            <PageLine key={p.id} page={p} base={booking?.base ?? null} calendar={name(p.calendar_id)} onEdit={() => show({ kind: "editPage", page: p })} />
          ))}
        </Section>
      )}
      {links.length > 0 && (
        <Section title={t("links")} testId="hub-links">
          {links.map((l) => (
            <LinkLine key={l.id} link={l} base={booking?.base ?? null} calendar={name(l.calendar_id)} />
          ))}
        </Section>
      )}
      <p className="text-xs text-muted-foreground">{t("hint")}</p>
    </div>
  );
}

/** The overview of bookings and polls while it is open (mounted once, in the calendar). */
export function BookingsHubHost() {
  const view = useBookingsHub((s) => s.view);
  return view ? <BookingsHubDialog view={view} /> : null;
}

function BookingsHubDialog({ view }: { view: HubView }) {
  const t = useTranslations("booking.hub");
  const direct = useBookingsHub((s) => s.direct);
  const show = useBookingsHub((s) => s.show);
  const close = useBookingsHub((s) => s.close);
  const polls = usePolls().data;
  const toList = () => show({ kind: "list" });
  /** Cancelled: back to the list, or closed when opened straight on the form. */
  const cancel = () => (direct ? close() : toList());

  let body;
  let title = t("title");
  switch (view.kind) {
    case "list":
      body = <HubList />;
      break;
    case "newPoll":
      title = t("newPollTitle");
      body = <NewPoll onSaved={(saved) => show({ kind: "poll", id: saved.id })} onCancel={cancel} />;
      break;
    case "newPage":
      title = t("newPageTitle");
      body = <NewPage onDone={(saved) => (saved ? toList() : cancel())} />;
      break;
    case "poll":
      body = (
        <PollShow
          id={view.id}
          poll={polls?.polls.find((p) => p.id === view.id)}
          base={polls?.base ?? null}
          back={t("title")}
          onBack={toList}
          onEdit={(poll) => show({ kind: "editPoll", poll })}
        />
      );
      break;
    case "editPoll":
      body = <PollForm calendarId={view.poll.calendar_id} poll={view.poll} onDone={() => show({ kind: "poll", id: view.poll.id })} />;
      break;
    case "editPage":
      body = <BookingPageForm calendarId={view.page.calendar_id} page={view.page} mode={view.page.mode} onDone={toList} />;
      break;
  }
  return (
    <Dialog title={title} onClose={close} size="lg" dismissOnOutside={false} testId="bookings-hub">
      {body}
    </Dialog>
  );
}
