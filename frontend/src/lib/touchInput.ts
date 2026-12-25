/**
 * Touch gestures on list rows follow the input, not the screen width (#174):
 * a finger swipes and presses and holds on any layout, so a touch laptop, a
 * touch monitor or a tablet in the wide layout has them too, while a mouse on
 * the same device keeps dragging rows to folders and selecting text.
 */

/** A finger, as opposed to a mouse or a pen. */
export function isTouchPointer(pointerType: string | undefined | null): boolean {
  return pointerType === "touch";
}

/**
 * A row may start a native drag (to a folder) for this pointer: a mouse or a
 * pen, not a finger, whose press and hold would otherwise start the browser's
 * touch drag instead of the row's menu, and whose sideways move is a swipe.
 */
export function rowDragAllowed(pointerType: string | undefined | null): boolean {
  return !isTouchPointer(pointerType);
}

/** Marks a row the finger is on (`data-touch`): no text selection or callout on a press and hold. */
export const TOUCH_ROW_ATTR = "data-touch";

/** Classes for a row that may be marked: while a finger is on it a press and hold selects no text and shows no callout. */
export const TOUCH_ROW_CLASS = "data-[touch]:select-none data-[touch]:[-webkit-touch-callout:none]";

/**
 * Sets a draggable row up for the pointer that just went down on it (call it
 * on pointerdown, in the capture phase so it runs first): a finger turns the
 * row's native drag off and marks it, so a press and hold opens the row's
 * menu rather than dragging it or selecting its text; a mouse or a pen turns
 * both back. Only the DOM is changed, so the row does not re-render, and
 * React keeps it (it writes `draggable` only when the prop changes).
 */
export function armRowForPointer(el: HTMLElement, pointerType: string, draggable: boolean): void {
  const touch = isTouchPointer(pointerType);
  if (draggable) el.draggable = rowDragAllowed(pointerType);
  if (touch) el.setAttribute(TOUCH_ROW_ATTR, "");
  else el.removeAttribute(TOUCH_ROW_ATTR);
}

/** A drag that a finger started on a row: refused (browsers that ignore the change of `draggable`). */
export function touchStartedDrag(el: Element | null): boolean {
  return !!el?.hasAttribute(TOUCH_ROW_ATTR);
}
