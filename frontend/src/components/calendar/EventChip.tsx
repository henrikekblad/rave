"use client";

import { useLongPress } from "@/hooks/useLongPress";
import { cn } from "@/lib/utils";
import type { CalendarEvent } from "@/types/calendar";
import type { ChipDrag } from "./useEventDrag";

/** Props for EventChip. */
type EventChipProps = {
  event: CalendarEvent;
  onClick: (e: React.MouseEvent) => void;
  /** Double-click: open the event in the editor. */
  onDoubleClick?: (e: React.MouseEvent) => void;
  onContextMenu: (x: number, y: number, event: CalendarEvent) => void;
  /** It can be dragged to another time or day (useEventDrag). */
  drag?: ChipDrag;
  className?: string;
  style?: React.CSSProperties;
  title?: string;
  children: React.ReactNode;
};

/**
 * Renders a calendar event as a button with right-click and long-press support.
 * Long-press fires the same context menu callback as right-click.
 * When a long press fires, the subsequent click event is suppressed.
 *
 * With `drag` it can also be dragged (a finger holds first: let go without
 * dragging, the hold opens the menu as a long press does), and in the time
 * grid its top and bottom edges change when it starts and ends.
 */
export function EventChip({
  event,
  onClick,
  onDoubleClick,
  onContextMenu,
  drag,
  className,
  style,
  title,
  children,
}: EventChipProps) {
  const longPress = useLongPress((e) => {
    onContextMenu(e.clientX, e.clientY, event);
  });

  const handleContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    // A finger holding a draggable chip: its release opens the menu.
    if (drag?.holding()) return;
    onContextMenu(e.clientX, e.clientY, event);
  };

  const handleClick = (e: React.MouseEvent) => {
    if (drag?.takeClick()) {
      e.stopPropagation();
      return;
    }
    if (longPress.triggered.current) {
      longPress.resetTriggered();
      return;
    }
    onClick(e);
  };

  const pointer = drag
    ? {
        onPointerDown: (e: React.PointerEvent<HTMLElement>) => {
          const { clientX, clientY } = e;
          drag.onPointerDown(e, () => onContextMenu(clientX, clientY, event));
        },
      }
    : longPress.handlers;

  return (
    <button
      type="button"
      data-event-id={event.id}
      className={cn(className, drag && "cursor-grab touch-manipulation", drag?.dragging && "opacity-40")}
      style={style}
      title={title}
      onClick={handleClick}
      onDoubleClick={onDoubleClick}
      onContextMenu={handleContextMenu}
      {...pointer}
    >
      {drag?.resizable && (
        <span aria-hidden data-drag-edge="start" className="absolute inset-x-0 top-0 h-1.5 cursor-ns-resize" />
      )}
      {children}
      {drag?.resizable && (
        <span aria-hidden data-drag-edge="end" className="absolute inset-x-0 bottom-0 h-1.5 cursor-ns-resize" />
      )}
    </button>
  );
}
