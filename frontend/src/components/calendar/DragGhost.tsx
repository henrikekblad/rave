"use client";

import { useUiStore } from "@/stores/useUiStore";
import { cn } from "@/lib/utils";
import { formatTime, getEventPosition } from "./calendarUtils";
import { overlapsDay } from "./eventMove";
import type { DragPreview } from "./useEventDrag";

/**
 * Where a dragged event would go in one column of the time grid, with its
 * new times; nothing when it does not reach that day. Follows the pointer
 * without animating when motion is reduced.
 */
export function GridGhost({ preview, day, timeFormat, compact = false }: { preview: DragPreview | null; day: Date; timeFormat: string; compact?: boolean }) {
  const animate = useUiStore((s) => s.effectiveAnimationMode) !== "off";
  if (!preview || preview.event.all_day || !overlapsDay(preview.times, day, false)) return null;
  const { start, end } = preview.times;
  const pos = getEventPosition(start.toISOString(), end.toISOString(), day);
  return (
    <div
      data-testid="calendar-drag-ghost"
      aria-hidden
      className={cn(
        "pointer-events-none absolute inset-x-0.5 z-30 overflow-hidden rounded border-2 border-dashed border-primary bg-primary/15 px-1 py-0.5 leading-tight text-foreground shadow-md",
        compact ? "text-[10px]" : "text-xs",
        animate && "transition-[top,height] duration-75 ease-out",
      )}
      style={{ top: `${pos.top}px`, height: `${pos.height}px` }}
    >
      <div className="truncate font-medium">{preview.event.title}</div>
      <div className="tabular-nums">
        {formatTime(start.toISOString(), timeFormat)} – {formatTime(end.toISOString(), timeFormat)}
      </div>
    </div>
  );
}

/** Whether a day cell (month view, all-day row) is where a dragged event would be. */
export function dayIsTarget(preview: DragPreview | null, day: Date): boolean {
  return !!preview && overlapsDay(preview.times, day, true);
}

/** Classes of a day cell a dragged event would cover. */
export const DAY_TARGET_CLASS = "ring-2 ring-inset ring-primary bg-primary/10";

/** Tells screen readers where an event moved with the keyboard would go. */
export function DragLive({ text }: { text: string }) {
  return (
    <p className="sr-only" aria-live="polite" data-testid="calendar-drag-live">
      {text}
    </p>
  );
}
