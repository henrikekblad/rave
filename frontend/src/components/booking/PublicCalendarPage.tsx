"use client";

import { useEffect, useState, useSyncExternalStore } from "react";
import { ChevronLeft, ChevronRight, Loader2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ApiRequestError, errorMessage, type ApiErrorBody } from "@/lib/apiErrors";
import { addDays, browserZone, linkTokenFromPath, localDay } from "@/lib/booking";
import { capitalizeFirst, formatCalendarDate, formatClock } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import type { SharedCalendarEvent, SharedCalendarView } from "@/types/booking";

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";
const DAYS = 14;
const noSubscribe = () => () => {};

/** An all-day event's date (`YYYY-MM-DD`) as a local midnight. */
function dateOf(s: string): Date {
  const [y, m, d] = s.split("-").map(Number);
  return new Date(y, m - 1, d);
}

/** The events by the viewer's local day (an all-day event on each of its days). */
export function eventsByDay(events: SharedCalendarEvent[]): { day: string; events: SharedCalendarEvent[] }[] {
  const map = new Map<string, SharedCalendarEvent[]>();
  const add = (day: string, e: SharedCalendarEvent) => map.set(day, [...(map.get(day) ?? []), e]);
  for (const e of events) {
    if (e.all_day) {
      for (let d = dateOf(e.start); d < dateOf(e.end); d = addDays(d, 1)) add(localDay(d.toISOString()), e);
    } else {
      add(localDay(e.start), e);
    }
  }
  return [...map.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([day, events]) => ({ day, events }));
}

/**
 * A calendar's share link (`/c/<token>`, #263): its events two weeks at a
 * time in the viewer's zone, as much as the link's level shows (busy
 * blocks, titles, or all details), and its feed address to subscribe to.
 */
export function PublicCalendarPage() {
  const t = useTranslations("booking.calendarLink");
  const token = useSyncExternalStore(noSubscribe, () => linkTokenFromPath(window.location.pathname), () => undefined);
  const [offset, setOffset] = useState(0);
  const [data, setData] = useState<SharedCalendarView | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!token) return;
    const from = addDays(new Date(), offset * DAYS);
    const to = addDays(from, DAYS);
    let gone = false;
    fetch(`${BASE}/api/public/calendar/${token}?from=${encodeURIComponent(from.toISOString())}&to=${encodeURIComponent(to.toISOString())}`, { cache: "no-store", credentials: "omit" })
      .then(async (res) => {
        if (!res.ok) {
          const b = (await res.json().catch(() => ({}))) as { error?: ApiErrorBody };
          throw new ApiRequestError(b.error ?? {}, res.status);
        }
        return (await res.json()) as SharedCalendarView;
      })
      .then((d) => !gone && (setData(d), setError(null)))
      .catch((e) => !gone && setError(e instanceof ApiRequestError && e.status === 404 ? t("notAvailable") : errorMessage(e)));
    return () => {
      gone = true;
    };
  }, [token, offset, t]);

  const feed = token ? `${typeof window === "undefined" ? "" : window.location.origin}${BASE}/api/public/calendar/${token}/calendar.ics` : "";
  let body;
  if (token === null || error) {
    body = (
      <p className="text-center text-sm text-muted-foreground" data-testid="calendar-link-not-available">
        {error ?? t("notAvailable")}
      </p>
    );
  } else if (!data) {
    body = (
      <div className="flex justify-center p-6">
        <Loader2 className="size-5 animate-spin text-muted-foreground" />
      </div>
    );
  } else {
    const days = eventsByDay(data.events);
    body = (
      <div className="space-y-4">
        <header className="space-y-1">
          <h1 className="text-xl font-semibold">{data.name || t("untitled")}</h1>
          <p className="text-xs text-muted-foreground">{data.level === "busy" ? t("levelBusy") : data.level === "titles" ? t("levelTitles") : t("levelFull")}</p>
        </header>
        <div className="flex items-center justify-between gap-2">
          <Button variant="ghost" size="sm" disabled={offset <= -26} onClick={() => setOffset((o) => o - 1)} aria-label={t("earlier")}>
            <ChevronLeft className="size-4" />
          </Button>
          <span className="text-xs text-muted-foreground">{t("zoneNote", { zone: browserZone() })}</span>
          <Button variant="ghost" size="sm" disabled={offset >= 26} onClick={() => setOffset((o) => o + 1)} aria-label={t("later")}>
            <ChevronRight className="size-4" />
          </Button>
        </div>
        {days.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("nothing")}</p>
        ) : (
          <ul className="space-y-3" data-testid="calendar-link-days">
            {days.map((d) => (
              <li key={d.day}>
                <h2 className="mb-1 text-xs font-medium text-muted-foreground">{capitalizeFirst(formatCalendarDate(dateOf(d.day), "full"))}</h2>
                <ul className="divide-y divide-border rounded-md border border-border">
                  {d.events.map((e, i) => (
                    <li key={`${e.start}-${i}`} className="flex gap-3 p-2 text-sm">
                      <span className="w-28 shrink-0 tabular-nums text-muted-foreground">
                        {e.all_day ? t("allDay") : `${formatClock(new Date(e.start))}–${formatClock(new Date(e.end))}`}
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className="block truncate">{e.title ?? (e.status === "tentative" ? t("tentative") : t("busy"))}</span>
                        {e.location && <span className="block truncate text-xs text-muted-foreground">{e.location}</span>}
                        {e.description && <span className="block whitespace-pre-line text-xs text-muted-foreground">{e.description}</span>}
                      </span>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
        )}
        <div className="space-y-1 rounded-md bg-muted/40 p-3 text-xs">
          <p>{t("subscribe")}</p>
          <code className="block break-all select-all" data-testid="calendar-link-feed">
            {feed}
          </code>
        </div>
      </div>
    );
  }
  return (
    <main className="mx-auto flex min-h-dvh w-full max-w-2xl flex-col gap-6 p-4 sm:p-6">
      <div className="rounded-lg border border-border bg-card p-4 shadow-sm sm:p-6">{body}</div>
      <p className="text-center text-xs text-muted-foreground">{t("footer")}</p>
    </main>
  );
}
