"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { translate } from "@/lib/i18n";
import type { CalendarEvent } from "@/types/calendar";
import {
  DRAG_THRESHOLD_PX,
  FINE_SNAP_MINUTES,
  SNAP_MINUTES,
  TOUCH_HOLD_MS,
  TOUCH_SLOP_PX,
  canMoveEvent,
  dayShift,
  eventTimes,
  gridDrag,
  keyboardStep,
  minutesInto,
  sameTimes,
  type DragMode,
  type EventTimes,
} from "./eventMove";

/** Where an event being dragged would go, for the view to draw. */
export type DragPreview = {
  event: CalendarEvent;
  times: EventTimes;
  mode: DragMode;
  /** Moved with the arrow keys (from the event's menu). */
  keyboard: boolean;
};

/** What an event chip needs to be dragged (EventChip's `drag`). */
export type ChipDrag = {
  /** A press on the chip; `onHoldRelease`: a finger held and lifted without dragging (the menu). */
  onPointerDown: (e: React.PointerEvent<HTMLElement>, onHoldRelease: () => void) => void;
  /** The click after a drag or a hold is not a click (true once, then false). */
  takeClick: () => boolean;
  /** A finger is holding the chip: its own release opens the menu, not the browser's long press. */
  holding: () => boolean;
  /** Top and bottom edges resize it (timed events in the day and week views). */
  resizable: boolean;
  /** This chip is being dragged (its place stays, faded). */
  dragging: boolean;
};

type Options = {
  /** `grid`: the day and week views' time columns; `days`: month cells, the all-day row. */
  layout: "grid" | "days";
  /** The day of each column or cell, in order. */
  days: Date[];
  /** The columns or cells, in the same order (their positions are read during a drag). */
  cells: React.RefObject<(HTMLElement | null)[]>;
  /** The time grid's scroller: scrolled when a drag nears its top or bottom. */
  scroll?: React.RefObject<HTMLElement | null>;
  /** Off for a page shown only beside the current one (the swipe neighbours). */
  enabled: boolean;
  /** The new times, at a drop (or Enter). */
  onDrop: (ev: CalendarEvent, times: EventTimes, kind: "move" | "resize") => void;
  /** Words for a time, for screen readers. */
  describe: (times: EventTimes, allDay: boolean) => string;
};

type Gesture = {
  ev: CalendarEvent;
  pointerId: number;
  touch: boolean;
  mode: DragMode;
  orig: EventTimes;
  /** The column or cell it was taken from. */
  from: number;
  /** For a move in the grid: minutes between the event's start and where it was taken. */
  grab: number;
  x0: number;
  y0: number;
  x: number;
  y: number;
  alt: boolean;
  phase: "pending" | "holding" | "armed" | "dragging";
  timer: ReturnType<typeof setTimeout> | null;
  onHoldRelease: () => void;
  times: EventTimes;
};

const AUTOSCROLL_EDGE_PX = 40;
const AUTOSCROLL_STEP_PX = 12;

/**
 * Dragging events to move them, and their top or bottom edge to change
 * their length (#270), in one calendar view. A mouse drags after a few
 * pixels; a finger holds still for a moment first (so scrolling and the
 * swipe between periods keep working; a hold let go without dragging opens
 * the event's menu, as before). The drag snaps to 15 minutes (5 with
 * Alt/Option), Escape cancels it, and the view draws `preview` while it
 * lasts. `startKeyboard` moves an event with the arrow keys instead.
 */
export function useEventDrag({ layout, days, cells, scroll, enabled, onDrop, describe }: Options) {
  const [preview, setPreview] = useState<DragPreview | null>(null);
  const [liveText, setLiveText] = useState("");
  const gesture = useRef<Gesture | null>(null);
  const swallowClick = useRef(false);
  const detach = useRef<(() => void) | null>(null);
  const opts = useRef({ layout, days, onDrop, describe });
  useEffect(() => {
    opts.current = { layout, days, onDrop, describe };
  });

  /** The column or cell under the pointer (the nearest column in the grid). */
  const cellAt = useCallback(
    (x: number, y: number): { index: number; rect: DOMRect } | null => {
      const list = cells.current ?? [];
      const rects = list.map((el) => el?.getBoundingClientRect() ?? null);
      if (opts.current.layout === "grid") {
        let best = -1;
        let bestDist = Infinity;
        rects.forEach((r, i) => {
          if (!r) return;
          const dist = x < r.left ? r.left - x : x >= r.right ? x - r.right + 1 : 0;
          if (dist < bestDist) {
            best = i;
            bestDist = dist;
          }
        });
        return best >= 0 ? { index: best, rect: rects[best]! } : null;
      }
      const i = rects.findIndex((r) => !!r && x >= r.left && x < r.right && y >= r.top && y < r.bottom);
      return i >= 0 ? { index: i, rect: rects[i]! } : null;
    },
    [cells],
  );

  /** The times for the pointer where it is now. */
  const timesAt = useCallback(
    (g: Gesture): EventTimes => {
      const hit = cellAt(g.x, g.y);
      if (!hit) return g.times;
      const { days: ds } = opts.current;
      if (opts.current.layout === "grid") {
        const minute = Math.min(Math.max(g.y - hit.rect.top, 0), 24 * 60);
        const step = g.alt ? FINE_SNAP_MINUTES : SNAP_MINUTES;
        return gridDrag(g.mode, g.orig, ds[g.from], ds[hit.index], minute, g.grab, step);
      }
      const delta = Math.round((ds[hit.index].getTime() - ds[g.from].getTime()) / 86_400_000);
      return dayShift(g.orig, delta);
    },
    [cellAt],
  );

  const show = useCallback((g: Gesture, keyboard = false) => {
    setPreview((p) =>
      p && p.event.id === g.ev.id && p.mode === g.mode && sameTimes(p.times, g.times) && p.keyboard === keyboard
        ? p
        : { event: g.ev, times: g.times, mode: g.mode, keyboard },
    );
  }, []);

  const end = useCallback(() => {
    const g = gesture.current;
    if (g?.timer) clearTimeout(g.timer);
    gesture.current = null;
    detach.current?.();
    detach.current = null;
    setPreview(null);
    if (typeof document !== "undefined") document.body.style.removeProperty("user-select");
  }, []);

  // A view going away (or turned off) mid-drag leaves no listeners behind.
  useEffect(
    () => () => {
      const g = gesture.current;
      if (g?.timer) clearTimeout(g.timer);
      gesture.current = null;
      detach.current?.();
      detach.current = null;
      if (typeof document !== "undefined") document.body.style.removeProperty("user-select");
    },
    [enabled],
  );

  const commit = useCallback(
    (g: Gesture) => {
      const times = g.times;
      const changed = !sameTimes(times, g.orig);
      end();
      if (changed) opts.current.onDrop(g.ev, times, g.mode === "move" ? "move" : "resize");
    },
    [end],
  );

  const onPointerDown = useCallback(
    (e: React.PointerEvent<HTMLElement>, ev: CalendarEvent, from: number, onHoldRelease: () => void) => {
      if (!enabled || e.button !== 0 || gesture.current) return;
      const touch = e.pointerType === "touch";
      const edge = (e.target as HTMLElement).closest?.("[data-drag-edge]")?.getAttribute("data-drag-edge");
      const mode: DragMode = edge === "start" || edge === "end" ? edge : "move";
      const orig = eventTimes(ev);
      let grab = 0;
      if (opts.current.layout === "grid") {
        const col = cells.current?.[from]?.getBoundingClientRect();
        if (col) grab = e.clientY - col.top - minutesInto(opts.current.days[from], orig.start);
      }
      const g: Gesture = {
        ev,
        pointerId: e.pointerId,
        touch,
        mode,
        orig,
        from,
        grab,
        x0: e.clientX,
        y0: e.clientY,
        x: e.clientX,
        y: e.clientY,
        alt: e.altKey,
        phase: touch ? "holding" : "pending",
        timer: null,
        onHoldRelease,
        times: orig,
      };
      gesture.current = g;
      swallowClick.current = false;
      if (touch) {
        g.timer = setTimeout(() => {
          if (gesture.current !== g) return;
          g.phase = "armed";
          g.timer = null;
          navigator.vibrate?.(10);
          show(g);
        }, TOUCH_HOLD_MS);
      }

      let frame = 0;
      const autoscroll = () => {
        frame = 0;
        const cur = gesture.current;
        const el = scroll?.current;
        if (!cur || cur.phase !== "dragging" || !el || opts.current.layout !== "grid") return;
        const r = el.getBoundingClientRect();
        if (r.height <= 0) return;
        const dy = cur.y < r.top + AUTOSCROLL_EDGE_PX ? -AUTOSCROLL_STEP_PX : cur.y > r.bottom - AUTOSCROLL_EDGE_PX ? AUTOSCROLL_STEP_PX : 0;
        if (dy === 0) return;
        el.scrollTop += dy;
        cur.times = timesAt(cur);
        show(cur);
        frame = requestAnimationFrame(autoscroll);
      };

      const move = (pe: PointerEvent) => {
        const cur = gesture.current;
        if (!cur || pe.pointerId !== cur.pointerId) return;
        cur.x = pe.clientX;
        cur.y = pe.clientY;
        cur.alt = pe.altKey;
        const far = Math.hypot(cur.x - cur.x0, cur.y - cur.y0);
        if (cur.phase === "holding") {
          // Moving before the hold: a scroll or a swipe, not ours.
          if (far > TOUCH_SLOP_PX) end();
          return;
        }
        if (cur.phase === "pending") {
          if (far < DRAG_THRESHOLD_PX) return;
          cur.phase = "dragging";
          document.body.style.setProperty("user-select", "none");
        }
        if (cur.phase === "armed") {
          if (far < DRAG_THRESHOLD_PX) return;
          cur.phase = "dragging";
        }
        cur.times = timesAt(cur);
        show(cur);
        if (!frame) frame = requestAnimationFrame(autoscroll);
      };
      const up = (pe: PointerEvent) => {
        const cur = gesture.current;
        if (!cur || pe.pointerId !== cur.pointerId) return;
        if (cur.phase === "dragging") {
          swallowClick.current = true;
          cur.x = pe.clientX;
          cur.y = pe.clientY;
          cur.times = timesAt(cur);
          commit(cur);
        } else if (cur.phase === "armed") {
          // Held and let go: the menu, as a long press always opened.
          swallowClick.current = true;
          const release = cur.onHoldRelease;
          end();
          release();
        } else {
          end();
        }
      };
      const cancel = (pe: PointerEvent) => {
        const cur = gesture.current;
        if (!cur || pe.pointerId !== cur.pointerId) return;
        if (cur.phase === "dragging" || cur.phase === "armed") swallowClick.current = true;
        end();
      };
      const key = (ke: KeyboardEvent) => {
        const cur = gesture.current;
        if (!cur) return;
        if (ke.key === "Escape") {
          ke.preventDefault();
          ke.stopPropagation();
          if (cur.phase === "dragging" || cur.phase === "armed") swallowClick.current = true;
          end();
        } else if (ke.key === "Alt" && cur.phase === "dragging") {
          cur.alt = ke.type === "keydown";
          cur.times = timesAt(cur);
          show(cur);
        }
      };
      // Once held, the finger drags the event: no scrolling, no paging.
      const touchGuard = (te: TouchEvent) => {
        const cur = gesture.current;
        if (!cur || !(cur.phase === "armed" || cur.phase === "dragging")) return;
        if (te.cancelable) te.preventDefault();
        te.stopPropagation();
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", cancel);
      window.addEventListener("keydown", key, true);
      window.addEventListener("keyup", key, true);
      window.addEventListener("touchmove", touchGuard, { capture: true, passive: false });
      detach.current = () => {
        if (frame) cancelAnimationFrame(frame);
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", cancel);
        window.removeEventListener("keydown", key, true);
        window.removeEventListener("keyup", key, true);
        window.removeEventListener("touchmove", touchGuard, true);
      };
    },
    [enabled, cells, scroll, timesAt, show, end, commit],
  );

  /** Move an event with the arrow keys (from its menu): Enter saves, Escape cancels. */
  const startKeyboard = useCallback(
    (ev: CalendarEvent, from: number) => {
      if (!enabled || !canMoveEvent(ev)) return;
      end();
      const t = translate("calendar.move");
      const grid = opts.current.layout === "grid" && !ev.all_day;
      const orig = eventTimes(ev);
      const g: Gesture = {
        ev, pointerId: -1, touch: false, mode: "move", orig, from, grab: 0,
        x0: 0, y0: 0, x: 0, y: 0, alt: false, phase: "dragging", timer: null, onHoldRelease: () => {}, times: orig,
      };
      gesture.current = g;
      const chip =
        typeof document !== "undefined"
          ? [...document.querySelectorAll<HTMLElement>("[data-event-id]")].find((el) => el.dataset.eventId === ev.id)
          : undefined;
      chip?.focus({ preventScroll: true });
      show(g, true);
      setLiveText(`${t(grid ? "keyboardHelpGrid" : "keyboardHelpDays", { title: ev.title })} ${opts.current.describe(orig, ev.all_day)}`);
      const key = (ke: KeyboardEvent) => {
        const cur = gesture.current;
        if (cur !== g) return;
        const step = ke.altKey ? FINE_SNAP_MINUTES : SNAP_MINUTES;
        let next: EventTimes | null = null;
        let mode: DragMode = cur.mode;
        switch (ke.key) {
          case "ArrowUp":
          case "ArrowDown": {
            const sign = ke.key === "ArrowUp" ? -1 : 1;
            if (grid) {
              mode = ke.shiftKey ? "end" : "move";
              next = keyboardStep(ke.shiftKey ? "end" : "move", cur.times, sign * step, step);
            } else {
              next = dayShift(cur.times, sign * 7);
            }
            break;
          }
          case "ArrowLeft":
          case "ArrowRight":
            next = dayShift(cur.times, ke.key === "ArrowLeft" ? -1 : 1);
            break;
          case "Enter": {
            ke.preventDefault();
            ke.stopPropagation();
            const changed = !sameTimes(cur.times, cur.orig);
            const kind = cur.times.end.getTime() - cur.times.start.getTime() === cur.orig.end.getTime() - cur.orig.start.getTime() ? "move" : "resize";
            const times = cur.times;
            end();
            setLiveText("");
            if (changed) opts.current.onDrop(cur.ev, times, kind);
            return;
          }
          case "Escape":
            ke.preventDefault();
            ke.stopPropagation();
            end();
            setLiveText(t("cancelled"));
            return;
          default:
            return;
        }
        ke.preventDefault();
        ke.stopPropagation();
        cur.mode = mode;
        cur.times = next;
        show(cur, true);
        setLiveText(opts.current.describe(next, cur.ev.all_day));
      };
      window.addEventListener("keydown", key, true);
      // A click elsewhere ends it, unsaved.
      const away = () => {
        if (gesture.current === g) end();
      };
      window.addEventListener("pointerdown", away, true);
      detach.current = () => {
        window.removeEventListener("keydown", key, true);
        window.removeEventListener("pointerdown", away, true);
      };
    },
    [enabled, end, show],
  );

  const takeClick = useCallback(() => {
    const s = swallowClick.current;
    swallowClick.current = false;
    return s;
  }, []);
  const holding = useCallback(() => {
    const g = gesture.current;
    return !!g && g.touch && (g.phase === "holding" || g.phase === "armed");
  }, []);

  const chipDrag = useCallback(
    (ev: CalendarEvent, from: number): ChipDrag | undefined => {
      if (!enabled || !canMoveEvent(ev)) return undefined;
      return {
        onPointerDown: (e, onHoldRelease) => onPointerDown(e, ev, from, onHoldRelease),
        takeClick,
        holding,
        resizable: layout === "grid" && !ev.all_day,
        dragging: preview?.event.id === ev.id,
      };
    },
    [enabled, onPointerDown, takeClick, holding, layout, preview],
  );

  return { preview, chipDrag, startKeyboard, liveText };
}
