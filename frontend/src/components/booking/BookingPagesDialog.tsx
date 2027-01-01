"use client";

import { useState } from "react";
import { toast } from "sonner";
import { create } from "zustand";
import { Copy, ExternalLink, Trash2 } from "lucide-react";
import { useConfirm } from "@/components/ui/AlertDialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/Dialog";
import { LocalLinkNote } from "@/components/shared/LocalLinkNote";
import { useBookingAction, useBookingPages, useCreateCalendarLink, useDeleteBookingPage, useDeleteCalendarLink, usePageBookings } from "@/hooks/useBooking";
import { errorMessage } from "@/lib/apiErrors";
import { AUDIENCE_KEY, absoluteUrl } from "@/lib/booking";
import { copyText } from "@/lib/clipboard";
import { capitalizeFirst, formatCalendarDate, formatClock } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { BookingMode, BookingPage, LinkLevel } from "@/types/booking";
import type { OwnCalendar } from "@/types/calendar";
import { BookingPageForm } from "./BookingPageForm";

/** Which calendar's booking pages and links are open (the quick list's popover closes as it opens). */
export const useBookingEditor = create<{ calendar: OwnCalendar | null; open: (c: OwnCalendar) => void; close: () => void }>((set) => ({
  calendar: null,
  open: (calendar) => set({ calendar }),
  close: () => set({ calendar: null }),
}));

function when(s: { start: string; end: string }): string {
  const a = new Date(s.start);
  return `${capitalizeFirst(formatCalendarDate(a, "weekdayDayMonth"))} ${formatClock(a)}–${formatClock(new Date(s.end))}`;
}

export async function copy(url: string, done: string) {
  if (await copyText(url)) toast.success(done);
}

/** A page's bookings: approve or decline requests, cancel (the booker is told). */
export function PageBookings({ page }: { page: BookingPage }) {
  const t = useTranslations("booking.owner");
  const ts = useTranslations("booking.status");
  const { data, isLoading } = usePageBookings(page.id);
  const act = useBookingAction(page.id);
  const confirm = useConfirm();
  const failed = { onError: (e: Error) => toast.error(t("actionFailed", { error: errorMessage(e) })) };
  const list = (data?.bookings ?? []).filter((b) => b.status !== "expired");
  if (isLoading) return <p className="text-sm text-muted-foreground">{t("loading")}</p>;
  if (list.length === 0) return <p className="text-sm text-muted-foreground">{t("noBookings")}</p>;
  return (
    <ul className="divide-y divide-border rounded-md border border-border" data-testid="page-bookings">
      {list.map((b) => (
        <li key={b.id} className="flex flex-wrap items-center gap-2 p-2 text-sm">
          <div className="min-w-0 flex-1">
            <p className="truncate">
              {when(b)} · <span className="font-medium">{b.name}</span>
            </p>
            <p className="truncate text-xs text-muted-foreground">
              {b.booker_login ?? b.email} · {ts(b.status)}
              {b.note ? ` · ${b.note}` : ""}
            </p>
            {b.answers?.length > 0 && (
              <dl className="mt-0.5 space-y-0.5 text-xs" data-testid="booking-answers">
                {b.answers.map((a, i) => (
                  <div key={i} className="flex min-w-0 gap-1">
                    <dt className="shrink-0 text-muted-foreground">{a.question}:</dt>
                    <dd className="min-w-0 whitespace-pre-line break-words">{a.answer}</dd>
                  </div>
                ))}
              </dl>
            )}
            {b.guests?.length > 0 && (
              <p className="truncate text-xs text-muted-foreground" data-testid="booking-guests">
                {t("guests", { guests: b.guests.join(", ") })}
              </p>
            )}
            {b.hosts?.length > 0 && (
              <p className="truncate text-xs text-muted-foreground" data-testid="booking-hosts">
                {t("hosts", { hosts: b.hosts.join(", ") })}
              </p>
            )}
          </div>
          {b.status === "pending" && (
            <>
              <Button size="xs" onClick={() => act.mutate({ booking: b.id, action: "approve" }, failed)}>
                {t("approve")}
              </Button>
              <Button size="xs" variant="outline" onClick={() => act.mutate({ booking: b.id, action: "decline" }, failed)}>
                {t("decline")}
              </Button>
            </>
          )}
          {b.open && (
            <Button
              size="xs"
              variant="ghost"
              className="text-destructive"
              onClick={async () => {
                if (await confirm({ title: t("cancelTitle"), message: t("cancelMessage", { name: b.name }), confirmLabel: t("cancelConfirm"), destructive: true })) {
                  act.mutate({ booking: b.id, action: "cancel" }, failed);
                }
              }}
            >
              {t("cancelBooking")}
            </Button>
          )}
        </li>
      ))}
    </ul>
  );
}

function PagesTab({ calendar }: { calendar: OwnCalendar }) {
  const t = useTranslations("booking.owner");
  const { data } = useBookingPages();
  const remove = useDeleteBookingPage();
  const confirm = useConfirm();
  const [editing, setEditing] = useState<BookingPage | BookingMode | null>(null);
  const [showing, setShowing] = useState<number | null>(null);
  const pages = (data?.pages ?? []).filter((p) => p.calendar_id === calendar.id);

  if (editing !== null) {
    const page = typeof editing === "string" ? null : editing;
    return <BookingPageForm calendarId={calendar.id} page={page} mode={typeof editing === "string" ? editing : editing.mode} onDone={() => setEditing(null)} />;
  }
  return (
    <div className="space-y-3">
      {data && !data.public && <p className="rounded-md bg-muted/50 px-3 py-2 text-xs text-muted-foreground">{t("publicOff")}</p>}
      <LocalLinkNote kind="calendar" />
      {pages.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("noPages")}</p>
      ) : (
        <ul className="space-y-2" data-testid="booking-pages">
          {pages.map((p) => {
            const url = absoluteUrl(p.path, data?.base ?? null);
            return (
              <li key={p.id} className="space-y-2 rounded-md border border-border p-3">
                <div className="flex flex-wrap items-center gap-2">
                  <div className="min-w-0 flex-1">
                    <p className={cn("truncate text-sm font-medium", !p.enabled && "text-muted-foreground line-through")}>{p.title}</p>
                    <p className="truncate text-xs text-muted-foreground">
                      {p.mode === "free" ? t("modeFree") : t("modeSlots")} · {t(AUDIENCE_KEY[p.audience])}
                      {!p.enabled && ` · ${t("disabled")}`}
                    </p>
                  </div>
                  <Button size="icon-sm" variant="ghost" aria-label={t("copyLink")} title={t("copyLink")} onClick={() => void copy(url, t("copied"))}>
                    <Copy className="size-4" />
                  </Button>
                  <Button size="icon-sm" variant="ghost" asChild>
                    <a href={url} target="_blank" rel="noopener noreferrer" aria-label={t("openPage")} title={t("openPage")}>
                      <ExternalLink className="size-4" />
                    </a>
                  </Button>
                  <Button size="sm" variant="outline" onClick={() => setEditing(p)}>
                    {t("edit")}
                  </Button>
                  <Button size="sm" variant="outline" aria-expanded={showing === p.id} onClick={() => setShowing(showing === p.id ? null : p.id)}>
                    {t("bookings")}
                  </Button>
                  <Button
                    size="icon-sm"
                    variant="ghost"
                    className="text-destructive"
                    aria-label={t("deletePage")}
                    title={t("deletePage")}
                    onClick={async () => {
                      if (await confirm({ title: t("deleteTitle", { name: p.title }), message: t("deleteMessage"), confirmLabel: t("deleteConfirm"), destructive: true })) {
                        remove.mutate(p.id, { onError: (e: Error) => toast.error(t("actionFailed", { error: errorMessage(e) })) });
                      }
                    }}
                  >
                    <Trash2 className="size-4" />
                  </Button>
                </div>
                {showing === p.id && <PageBookings page={p} />}
              </li>
            );
          })}
        </ul>
      )}
      <div className="flex flex-wrap gap-2">
        <Button size="sm" onClick={() => setEditing("free")} data-testid="new-free-page">
          {t("newFree")}
        </Button>
        <Button size="sm" variant="outline" onClick={() => setEditing("slots")} data-testid="new-slots-page">
          {t("newSlots")}
        </Button>
      </div>
    </div>
  );
}

function LinksTab({ calendar }: { calendar: OwnCalendar }) {
  const t = useTranslations("booking.links");
  const { data } = useBookingPages();
  const make = useCreateCalendarLink();
  const remove = useDeleteCalendarLink();
  const confirm = useConfirm();
  const [level, setLevel] = useState<LinkLevel>("busy");
  const links = (data?.links ?? []).filter((l) => l.calendar_id === calendar.id);
  const label = (l: LinkLevel) => (l === "busy" ? t("levelBusy") : l === "titles" ? t("levelTitles") : t("levelFull"));
  if (data && !data.links_on) return <p className="text-sm text-muted-foreground">{t("off")}</p>;
  return (
    <div className="space-y-3">
      <p className="text-xs text-muted-foreground">{t("hint")}</p>
      <LocalLinkNote kind="calendar" />
      {links.length > 0 && (
        <ul className="divide-y divide-border rounded-md border border-border" data-testid="calendar-links">
          {links.map((l) => {
            const url = absoluteUrl(l.path, data?.base ?? null);
            const feed = absoluteUrl(l.feed, data?.base ?? null);
            return (
              <li key={l.id} className="flex flex-wrap items-center gap-2 p-2 text-sm">
                <span className="min-w-0 flex-1 truncate">{label(l.level)}</span>
                <Button size="xs" variant="outline" onClick={() => void copy(url, t("copied"))}>
                  {t("copyPage")}
                </Button>
                <Button size="xs" variant="outline" onClick={() => void copy(feed, t("copied"))}>
                  {t("copyFeed")}
                </Button>
                <Button
                  size="xs"
                  variant="ghost"
                  className="text-destructive"
                  onClick={async () => {
                    if (await confirm({ title: t("revokeTitle"), message: t("revokeMessage"), confirmLabel: t("revoke"), destructive: true })) {
                      remove.mutate(l.id, { onError: (e: Error) => toast.error(t("failed", { error: errorMessage(e) })) });
                    }
                  }}
                >
                  {t("revoke")}
                </Button>
              </li>
            );
          })}
        </ul>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <select className="h-8 rounded-md border border-border bg-background px-2 text-sm" value={level} onChange={(e) => setLevel(e.target.value as LinkLevel)} aria-label={t("level")}>
          {(["busy", "titles", "full"] as const).map((l) => (
            <option key={l} value={l}>
              {label(l)}
            </option>
          ))}
        </select>
        <Button size="sm" onClick={() => make.mutate({ calendar: calendar.id, level }, { onError: (e: Error) => toast.error(t("failed", { error: errorMessage(e) })) })} data-testid="new-calendar-link">
          {t("create")}
        </Button>
      </div>
    </div>
  );
}

/**
 * A calendar's booking pages (free times or fixed slots, with their
 * bookings) and its read-only share links (#263).
 */
export function BookingPagesDialog({ calendar, onClose }: { calendar: OwnCalendar; onClose: () => void }) {
  const t = useTranslations("booking.owner");
  const tq = useTranslations("calendar.quickList");
  const [tab, setTab] = useState<"pages" | "links">("pages");
  const name = calendar.name || tq("raveCalendar");
  return (
    <Dialog title={t("dialogTitle", { name })} onClose={onClose} size="lg" dismissOnOutside={false} testId="booking-pages-dialog">
      <div role="tablist" className="mb-3 flex gap-1 border-b border-border">
        {(["pages", "links"] as const).map((id) => (
          <button
            key={id}
            role="tab"
            type="button"
            aria-selected={tab === id}
            onClick={() => setTab(id)}
            className={cn("-mb-px border-b-2 px-3 py-1.5 text-sm", tab === id ? "border-primary font-medium" : "border-transparent text-muted-foreground")}
          >
            {id === "pages" ? t("pagesTab") : t("linksTab")}
          </button>
        ))}
      </div>
      <div role="tabpanel">{tab === "pages" ? <PagesTab calendar={calendar} /> : <LinksTab calendar={calendar} />}</div>
    </Dialog>
  );
}

/** The dialog of the calendar whose pages are open (mounted once, in the calendar). */
export function BookingPagesHost() {
  const calendar = useBookingEditor((s) => s.calendar);
  const close = useBookingEditor((s) => s.close);
  if (!calendar) return null;
  return <BookingPagesDialog key={calendar.id} calendar={calendar} onClose={close} />;
}
