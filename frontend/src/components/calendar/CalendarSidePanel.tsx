"use client";

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ChevronDown, ChevronLeft, ChevronRight, PanelLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useCalendarStore } from "@/stores/useCalendarStore";
import { useCalendarEvents } from "@/hooks/useCalendar";
import { useQuickCalendarGroups, useQuickHiddenCalendars, useShownEvents } from "@/hooks/useCalendarQuickList";
import { useDisplayPreferences, useUpdateDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { useTranslations } from "@/lib/i18n";
import { CalendarQuickList } from "./CalendarQuickList";
import { BookingsHubEntry } from "@/components/booking/BookingsHub";
import { HappeningSoon, useUpcomingBookings } from "./HappeningSoon";
import { cn } from "@/lib/utils";
import { MiniMonth } from "./MiniMonth";
import { formatDateISO, getMonthGrid, getWeekDays } from "./calendarUtils";

/** A mini month's height with six weeks (title, weekdays, rows) and the gap after it. */
const MONTH_HEIGHT = 200;
/** What the calendars and Happening soon below the months get at least. */
const LIST_HEIGHT = 220;
const MAX_MONTHS = 3;

/** Whether the side panel is open (it is until closed; a setting of the account). */
export function useCalendarSidePanel(): [boolean, (open: boolean) => void] {
  const { data } = useDisplayPreferences();
  const update = useUpdateDisplayPreferences();
  return [data?.calendar_side_panel !== false, (open) => update.mutate({ calendar_side_panel: open })];
}

/** The header's button that opens and closes the side panel (wide screens). */
export function CalendarSidePanelButton({ className }: { className?: string }) {
  const t = useTranslations("calendar.sidePanel");
  const [open, setOpen] = useCalendarSidePanel();
  const label = open ? t("close") : t("open");
  return (
    <Button
      variant="ghost"
      size="icon-sm"
      onClick={() => setOpen(!open)}
      aria-pressed={open}
      aria-label={label}
      title={label}
      className={className}
    >
      <PanelLeft className="size-4" />
    </Button>
  );
}

/**
 * A section of the panel under a heading that folds it (kept with the
 * account); `folded` says what it holds while folded (hidden calendars,
 * bookings coming).
 */
function PanelSection({ title, folded, open, onToggle, children, testId }: {
  title: string;
  folded?: string;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
  testId: string;
}) {
  return (
    <section className="border-t border-border pt-2" data-testid={testId}>
      <button
        type="button"
        aria-expanded={open}
        onClick={onToggle}
        className="flex w-full items-center gap-1 rounded px-2 py-0.5 text-left text-xs font-medium text-muted-foreground hover:text-foreground"
      >
        <ChevronDown aria-hidden className={cn("size-3.5 shrink-0 transition-transform", !open && "-rotate-90")} />
        <span className="truncate">{!open && folded ? folded : title}</span>
      </button>
      {open && <div className="mt-1">{children}</div>}
    </section>
  );
}

/** The days the calendar shows beside the panel (YYYY-MM-DD, both included). */
function shownRange(date: Date, viewMode: "month" | "week" | "day", weekStartsOn: number): { start: string; end: string } {
  if (viewMode === "day") return { start: formatDateISO(date), end: formatDateISO(date) };
  if (viewMode === "week") {
    const days = getWeekDays(date, weekStartsOn);
    return { start: formatDateISO(days[0]), end: formatDateISO(days[6]) };
  }
  return {
    start: formatDateISO(new Date(date.getFullYear(), date.getMonth(), 1)),
    end: formatDateISO(new Date(date.getFullYear(), date.getMonth() + 1, 0)),
  };
}

const monthIndex = (d: Date) => d.getFullYear() * 12 + d.getMonth();

/**
 * The calendar's side panel on wide screens: as many mini months as fit,
 * starting with the one shown, then the calendars shown and Happening soon
 * (which the header's popovers have while the panel is closed).
 */
export function CalendarSidePanel({ weekStartsOn, showWeekNumbers }: { weekStartsOn: number; showWeekNumbers: boolean }) {
  const t = useTranslations("calendar.sidePanel");
  const tc = useTranslations("common");
  const selectedDate = useCalendarStore((s) => s.selectedDate);
  const viewMode = useCalendarStore((s) => s.viewMode);
  const setDate = useCalendarStore((s) => s.setDate);
  const setViewMode = useCalendarStore((s) => s.setViewMode);

  const ref = useRef<HTMLElement>(null);
  const [count, setCount] = useState(2);
  useEffect(() => {
    const node = ref.current;
    if (!node || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const h = entries[0]?.contentRect.height;
      if (h) setCount(Math.max(1, Math.min(MAX_MONTHS, Math.floor((h - LIST_HEIGHT) / MONTH_HEIGHT))));
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  // The first month: the one shown, until the arrows page the months; a move
  // of the calendar to a month the panel does not show brings them back to it.
  const selected = monthIndex(selectedDate);
  const [first, setFirst] = useState(selected);
  const [lastSelected, setLastSelected] = useState(selected);
  if (selected !== lastSelected) {
    setLastSelected(selected);
    if (selected < first || selected >= first + count) setFirst(selected);
  }

  const months = useMemo(
    () => Array.from({ length: count }, (_, i) => new Date(Math.floor((first + i) / 12), (first + i) % 12, 1)),
    [first, count],
  );
  const last = months[months.length - 1];
  const gridStart = useMemo(() => getMonthGrid(months[0].getFullYear(), months[0].getMonth(), weekStartsOn)[0], [months, weekStartsOn]);
  const gridEnd = getMonthGrid(last.getFullYear(), last.getMonth(), weekStartsOn)[41];
  const { data } = useCalendarEvents(`${formatDateISO(gridStart)}T00:00:00`, `${formatDateISO(gridEnd)}T23:59:59`, { background: true });
  const events = useShownEvents(data?.events);
  const busyDays = useMemo(() => {
    const days = new Set<string>();
    for (const ev of events) {
      const start = new Date(ev.start_time);
      // An end at midnight (all-day events, events up to 00:00) does not take the next day.
      const end = new Date(Math.max(start.getTime(), new Date(ev.end_time).getTime() - 1));
      // From the first day the months show, for an event that began before.
      const day = new Date(Math.max(start.getTime(), gridStart.getTime()));
      day.setHours(0, 0, 0, 0);
      for (let n = 0; day <= end && n < 42 * MAX_MONTHS; n++) {
        days.add(formatDateISO(day));
        day.setDate(day.getDate() + 1);
      }
    }
    return days;
  }, [events, gridStart]);

  const range = shownRange(selectedDate, viewMode, weekStartsOn);

  // The sections below the months, each folded on its own (kept with the account).
  const tq = useTranslations("calendar.quickList");
  const tb = useTranslations("bookings");
  const { data: prefs } = useDisplayPreferences();
  const update = useUpdateDisplayPreferences();
  const calendarsOpen = prefs?.calendar_panel_calendars !== false;
  const soonOpen = prefs?.calendar_panel_soon !== false;
  const groups = useQuickCalendarGroups();
  const hidden = useQuickHiddenCalendars();
  const hiddenCount = groups.reduce((n, g) => n + g.calendars.filter((c) => hidden.has(c.key)).length, 0);
  const coming = useUpcomingBookings().data?.bookings.length ?? 0;
  const calendars = (
    <PanelSection
      key="calendars"
      testId="side-panel-calendars"
      title={tq("button")}
      folded={hiddenCount > 0 ? tq("buttonHidden", { count: hiddenCount }) : undefined}
      open={calendarsOpen}
      onToggle={() => update.mutate({ calendar_panel_calendars: !calendarsOpen })}
    >
      <CalendarQuickList />
    </PanelSection>
  );
  // Booking pages, share links and polls of every calendar, under the calendars.
  const hub = <BookingsHubEntry key="hub" className="-mt-2" />;
  const soon = (
    <PanelSection
      key="soon"
      testId="side-panel-soon"
      title={tb("soon.title")}
      folded={coming > 0 ? tb("soon.buttonCount", { count: coming }) : undefined}
      open={soonOpen}
      onToggle={() => update.mutate({ calendar_panel_soon: !soonOpen })}
    >
      <HappeningSoon titled={false} />
    </PanelSection>
  );

  return (
    <aside
      ref={ref}
      aria-label={t("label")}
      data-testid="calendar-side-panel"
      className="hidden w-64 shrink-0 flex-col gap-3 overflow-y-auto border-r border-border px-3 py-3 lg:flex"
    >
      <div className="flex flex-col gap-3">
        <div className="-mb-2 flex justify-end gap-0.5">
          <Button variant="ghost" size="icon-xs" onClick={() => setFirst(first - 1)} aria-label={tc("previous")}>
            <ChevronLeft className="size-3.5" />
          </Button>
          <Button variant="ghost" size="icon-xs" onClick={() => setFirst(first + 1)} aria-label={tc("next")}>
            <ChevronRight className="size-3.5" />
          </Button>
        </div>
        {months.map((m) => (
          <MiniMonth
            key={monthIndex(m)}
            month={m}
            weekStartsOn={weekStartsOn}
            showWeekNumbers={showWeekNumbers}
            range={range}
            busyDays={busyDays}
            onPickDay={(day) => setDate(day)}
            onPickWeek={(day) => {
              setViewMode("week");
              setDate(day);
            }}
          />
        ))}
      </div>
      {/* Bookings coming go above the calendars, where they are seen; none, they wait below. */}
      {coming > 0 ? [soon, calendars, hub] : [calendars, hub, soon]}
    </aside>
  );
}
