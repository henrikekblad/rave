import { describe, expect, it } from "vitest";
import { armRowForPointer, isTouchPointer, rowDragAllowed, touchStartedDrag, TOUCH_ROW_ATTR } from "../touchInput";

describe("touch input on list rows (#174)", () => {
  it("only a finger counts as touch", () => {
    expect(isTouchPointer("touch")).toBe(true);
    for (const t of ["mouse", "pen", "", undefined, null]) expect(isTouchPointer(t)).toBe(false);
  });

  it("a mouse or a pen may drag a row, a finger may not", () => {
    expect(rowDragAllowed("mouse")).toBe(true);
    expect(rowDragAllowed("pen")).toBe(true);
    expect(rowDragAllowed("touch")).toBe(false);
  });

  it("a finger turns a draggable row's drag off and marks it; a mouse turns both back", () => {
    const el = document.createElement("div");
    el.draggable = true;
    armRowForPointer(el, "touch", true);
    expect(el.draggable).toBe(false);
    expect(el.hasAttribute(TOUCH_ROW_ATTR)).toBe(true);
    expect(touchStartedDrag(el)).toBe(true);
    armRowForPointer(el, "mouse", true);
    expect(el.draggable).toBe(true);
    expect(el.hasAttribute(TOUCH_ROW_ATTR)).toBe(false);
    expect(touchStartedDrag(el)).toBe(false);
  });

  it("a row that never drags is only marked", () => {
    const el = document.createElement("div");
    armRowForPointer(el, "touch", false);
    expect(el.draggable).toBe(false);
    expect(el.hasAttribute(TOUCH_ROW_ATTR)).toBe(true);
    armRowForPointer(el, "pen", false);
    expect(el.draggable).toBe(false);
    expect(el.hasAttribute(TOUCH_ROW_ATTR)).toBe(false);
  });

  it("no element is no touch drag", () => {
    expect(touchStartedDrag(null)).toBe(false);
  });
});
