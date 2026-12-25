/**
 * Paging the calendar by swiping (phones and tablets): which date the
 * previous / next period starts on, when two dates show the same period, and
 * whether letting go of a swipe pages or springs back. Free of React so the
 * rules can be tested on their own; the touch handling is usePageSwipe (hooks/usePageSwipe.ts).
 */

import { formatDateISO, getWeekDays } from "@/components/calendar/calendarUtils";

export type CalendarView = "month" | "week" | "day";

/** Share of the width past which letting go pages (the mail swipes use more). */
export const CALENDAR_COMMIT_RATIO = 0.28;
/** A flick at least this fast (px/ms) pages even before the threshold. */
export const FLICK_VELOCITY = 0.45;
/** ...but only after this much movement, so a twitch never pages. */
export const FLICK_MIN_PX = 24;
/** The finger's speed is measured over this last stretch of time (ms). */
export const VELOCITY_WINDOW_MS = 100;

/**
 * The date one period before (step -1) or after (step 1): a month (the day
 * of the month kept, clamped to the month's length, so 31 Jan goes to 28/29
 * Feb and not to March), a week (three days on a phone, where the week view
 * shows three days) or a day.
 */
export function shiftCalendarDate(date: Date, view: CalendarView, step: number, compact: boolean): Date {
  const d = new Date(date);
  if (view === "month") {
    const day = d.getDate();
    d.setDate(1);
    d.setMonth(d.getMonth() + step);
    const last = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
    d.setDate(Math.min(day, last));
  } else if (view === "week") {
    d.setDate(d.getDate() + step * (compact ? 3 : 7));
  } else {
    d.setDate(d.getDate() + step);
  }
  return d;
}

/**
 * What a view shows for a date, as a key: two dates with the same key show
 * the same page (same month, same week, same three days, same day).
 */
export function calendarPeriodKey(date: Date, view: CalendarView, compact: boolean, weekStartsOn: number): string {
  if (view === "month") return `${date.getFullYear()}-${date.getMonth() + 1}`;
  if (view === "week" && !compact) return formatDateISO(getWeekDays(date, weekStartsOn)[0]);
  return formatDateISO(date);
}

export interface VelocitySample {
  /** Time (ms). */
  t: number;
  /** Finger position (px). */
  x: number;
}

/** The samples with a new one added, keeping only the last VELOCITY_WINDOW_MS. */
export function addVelocitySample(samples: readonly VelocitySample[], t: number, x: number): VelocitySample[] {
  return [...samples, { t, x }].filter((s) => t - s.t <= VELOCITY_WINDOW_MS);
}

/** The finger's speed (px/ms, positive = moving right) over the kept samples. */
export function velocityOf(samples: readonly VelocitySample[]): number {
  if (samples.length < 2) return 0;
  const first = samples[0];
  const last = samples[samples.length - 1];
  const dt = last.t - first.t;
  return dt > 0 ? (last.x - first.x) / dt : 0;
}

/**
 * On release: 1 = page to the next period (the finger went left), -1 = the
 * previous one, 0 = spring back. Past CALENDAR_COMMIT_RATIO of the width it
 * pages; before that a quick flick the same way pages too; a quick flick back
 * towards where the finger started springs back even past the threshold.
 */
export function calendarSwipeOutcome(dx: number, velocity: number, width: number): 1 | -1 | 0 {
  if (width <= 0 || dx === 0) return 0;
  const step = dx < 0 ? 1 : -1;
  const fast = Math.abs(velocity) >= FLICK_VELOCITY;
  const sameWay = Math.sign(velocity) === Math.sign(dx);
  if (fast && !sameWay) return 0;
  if (Math.abs(dx) >= width * CALENDAR_COMMIT_RATIO) return step;
  if (fast && sameWay && Math.abs(dx) >= FLICK_MIN_PX) return step;
  return 0;
}
