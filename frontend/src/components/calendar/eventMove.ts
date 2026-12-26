/**
 * Moving and resizing events by dragging them (or with the keyboard): which
 * events may move, the times a drag gives, and the times as the API takes
 * them. Pure, so the views and their tests share it.
 */
import type { CalendarEvent } from "@/types/calendar";
import { formatDateISO, isReadOnlyEvent } from "./calendarUtils";

/** Minutes a drag snaps to; with Alt (Option) held, the fine step. */
export const SNAP_MINUTES = 15;
export const FINE_SNAP_MINUTES = 5;
/** Pixels a mouse moves before a press becomes a drag. */
export const DRAG_THRESHOLD_PX = 4;
/** How long a finger holds still before the event can be dragged. */
export const TOUCH_HOLD_MS = 450;
/** How far a finger may wander while holding (more is a scroll or a swipe). */
export const TOUCH_SLOP_PX = 8;
const DAY_MS = 86_400_000;

/**
 * Whether the user may change an event's times by dragging it: as for its
 * times in the event form. Not read-only calendars (subscriptions, Google,
 * CalDAV or Outlook calendars the user may only read, free/busy), not a
 * meeting someone else organizes (an invitation, a guest's copy), not one
 * whose times a shared calendar keeps to its organizer, not a cancelled one.
 */
export function canMoveEvent(ev: CalendarEvent): boolean {
  if (isReadOnlyEvent(ev) || ev.guest_copy || ev.source === "invite") return false;
  if (ev.shared && (!ev.shared.can_edit || ev.shared.times_locked)) return false;
  return ev.status?.toLowerCase() !== "cancelled";
}

/** What a drag changes: the whole event, or one of its edges. */
export type DragMode = "move" | "start" | "end";

/** New times of an event (all-day: the first and the last day, at midnight). */
export type EventTimes = { start: Date; end: Date };

/** Minutes rounded to the step. */
export function snap(minutes: number, step: number): number {
  return Math.round(minutes / step) * step;
}

/**
 * `day` at midnight plus `minutes` of elapsed time, as the grid places
 * events (`getEventPosition`) and as `minutesInto` measures: on a day the
 * clocks change, 10:00 is 9 hours after midnight in spring, 11 in autumn.
 */
export function atMinutes(day: Date, minutes: number): Date {
  const midnight = new Date(day);
  midnight.setHours(0, 0, 0, 0);
  return new Date(midnight.getTime() + minutes * 60_000);
}

/** Elapsed minutes from `day`'s midnight to `t` (the grid's measure, see `atMinutes`). */
export function minutesInto(day: Date, t: Date): number {
  const midnight = new Date(day);
  midnight.setHours(0, 0, 0, 0);
  return Math.round((t.getTime() - midnight.getTime()) / 60_000);
}

/** `d` moved by whole days, keeping its clock time across DST. */
export function addDays(d: Date, days: number): Date {
  const out = new Date(d);
  out.setDate(out.getDate() + days);
  return out;
}

/** An event's times as Dates (an all-day event's days at midnight). */
export function eventTimes(ev: Pick<CalendarEvent, "start_time" | "end_time" | "all_day">): EventTimes {
  if (ev.all_day) {
    const day = (s: string) => {
      const [y, m, d] = s.slice(0, 10).split("-").map(Number);
      return new Date(y, m - 1, d);
    };
    return { start: day(ev.start_time), end: day(ev.end_time) };
  }
  return { start: new Date(ev.start_time), end: new Date(ev.end_time) };
}

/**
 * A drag in the day and week views' time grid: the pointer is over column
 * `day` at `minute` (from midnight). `grab`: for a move, how far below the
 * event's start the pointer took hold (minutes). Returns the new times,
 * snapped to `step`; an event never ends up shorter than one step.
 */
export function gridDrag(
  mode: DragMode,
  orig: EventTimes,
  origDay: Date,
  day: Date,
  minute: number,
  grab: number,
  step: number,
): EventTimes {
  const length = orig.end.getTime() - orig.start.getTime();
  if (mode === "move") {
    const startMin = Math.min(Math.max(snap(minute - grab, step), 0), 24 * 60 - step);
    const start = atMinutes(day, startMin);
    return { start, end: new Date(start.getTime() + length) };
  }
  if (mode === "start") {
    const latest = orig.end.getTime() - step * 60_000;
    const m = Math.max(snap(minute, step), 0);
    const start = atMinutes(origDay, m);
    return { start: start.getTime() > latest ? new Date(latest) : start, end: orig.end };
  }
  const earliest = orig.start.getTime() + step * 60_000;
  const end = atMinutes(day, Math.min(snap(minute, step), 24 * 60));
  return { start: orig.start, end: end.getTime() < earliest ? new Date(earliest) : end };
}

/** A move by whole days (the month view, all-day rows): times of day kept. */
export function dayShift(orig: EventTimes, days: number): EventTimes {
  return { start: addDays(orig.start, days), end: addDays(orig.end, days) };
}

/** A keyboard step in the time grid: minutes later (negative: earlier), or days. */
export function keyboardStep(mode: "move" | "end", orig: EventTimes, minutes: number, step: number): EventTimes {
  const ms = minutes * 60_000;
  if (mode === "move") return { start: new Date(orig.start.getTime() + ms), end: new Date(orig.end.getTime() + ms) };
  const end = new Date(orig.end.getTime() + ms);
  const earliest = orig.start.getTime() + step * 60_000;
  return { start: orig.start, end: end.getTime() < earliest ? new Date(earliest) : end };
}

/** Whether two sets of times are the same (to the minute). */
export function sameTimes(a: EventTimes, b: EventTimes): boolean {
  return Math.abs(a.start.getTime() - b.start.getTime()) < 60_000 && Math.abs(a.end.getTime() - b.end.getTime()) < 60_000;
}

function localTime(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${formatDateISO(d)}T${pad(d.getHours())}:${pad(d.getMinutes())}:00`;
}

/**
 * The times as the event form saves them: local wall time (with the
 * browser's zone sent beside), an all-day event from its first day's start
 * to its last day's end.
 */
export function timesBody(times: EventTimes, allDay: boolean): { start_time: string; end_time: string; all_day: boolean } {
  if (allDay) {
    return { start_time: `${formatDateISO(times.start)}T00:00:00`, end_time: `${formatDateISO(times.end)}T23:59:59`, all_day: true };
  }
  return { start_time: localTime(times.start), end_time: localTime(times.end), all_day: false };
}

/** Whether `times` show on `day` (any part of it). */
export function overlapsDay(times: EventTimes, day: Date, allDay: boolean): boolean {
  const start = new Date(day);
  start.setHours(0, 0, 0, 0);
  const end = start.getTime() + DAY_MS;
  if (allDay) {
    const last = new Date(times.end);
    last.setHours(0, 0, 0, 0);
    return start.getTime() >= new Date(times.start).setHours(0, 0, 0, 0) && start.getTime() <= last.getTime();
  }
  return times.start.getTime() < end && times.end.getTime() > start.getTime();
}

/** The event with these times, as the calendar lists it (for the view until the server answers). */
export function withTimes<E extends CalendarEvent>(ev: E, times: EventTimes): E {
  const body = timesBody(times, ev.all_day);
  return { ...ev, start_time: body.start_time, end_time: body.end_time };
}
