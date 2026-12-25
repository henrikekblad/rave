import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MessageHeader, ThreadMessage } from "@/types/message";

vi.mock("@/hooks/useSenderImage", () => ({ useSenderImage: () => undefined }));
vi.mock("@/hooks/useMessages", () => ({
  useUpdateFlags: () => ({ mutate: vi.fn() }),
  usePrefetchMessage: () => vi.fn(),
}));

import { MessageListItem } from "../MessageListItem";
import { ConversationSubRow } from "../ConversationSubRow";

// Swipes and press and hold follow the finger on every layout, not the screen width (#174).

const message = {
  uid: 7,
  folder_id: "f",
  folder_name: "INBOX",
  subject: "Hello",
  from_address: "alice@example.com",
  from_name: "Alice",
  to_addresses: "",
  date: "2026-12-01T10:00:00Z",
  flags: "",
  size: 1,
  has_attachments: false,
  snippet: "",
  reaction: null,
  tags: [],
  thread_count: 1,
  unread_count: 1,
  fetched_from: null,
} as unknown as MessageHeader;

type Props = React.ComponentProps<typeof MessageListItem>;

function swipeOf(right: string, left: string) {
  const onAction = vi.fn();
  const swipe = { right, left, folders: {}, reducedMotion: true, onAction } as unknown as Props["swipe"];
  return { swipe, onAction };
}

function row(props: Partial<Props> = {}) {
  const onOpenMenu = vi.fn();
  const onClick = vi.fn();
  const r = render(
    <MessageListItem
      message={message}
      isSelected={false}
      density="comfortable"
      onClick={onClick}
      bulkSelectMode={false}
      isBulkSelected={false}
      onBulkToggle={vi.fn()}
      effectiveAnimationMode="off"
      onOpenMenu={onOpenMenu}
      {...props}
    />,
  );
  return { el: screen.getByRole("row"), onOpenMenu, onClick, unmount: r.unmount };
}

const pointer = (el: Element, type: string, x: number, y: number, pointerType: string) =>
  fireEvent(el, Object.assign(new MouseEvent(type, { bubbles: true, clientX: x, clientY: y }), { pointerType }));

/** A touch event jsdom can dispatch (it has no Touch constructor). */
function touch(el: Element, type: string, x?: number) {
  const e = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(e, "touches", { value: x === undefined ? [] : [{ clientX: x, clientY: 100 }] });
  act(() => {
    el.dispatchEvent(e);
  });
}

function swipeLeft(el: Element) {
  touch(el, "touchstart", 300);
  touch(el, "touchmove", 285);
  touch(el, "touchmove", 100);
  touch(el, "touchend");
}

function dragStart(el: Element) {
  const e = new Event("dragstart", { bubbles: true, cancelable: true });
  Object.defineProperty(e, "dataTransfer", { value: { setData: vi.fn(), effectAllowed: "" } });
  act(() => {
    el.dispatchEvent(e);
  });
  return e;
}

describe("touch gestures on wide layouts (#174)", () => {
  beforeEach(() => {
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(400);
    Object.defineProperty(window, "innerWidth", { value: 1280, configurable: true });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("a finger swipes comfortable and compact rows with the chosen actions", () => {
    for (const density of ["comfortable", "compact"] as const) {
      const { swipe, onAction } = swipeOf("read", "star");
      const { el, unmount } = row({ density, swipe });
      swipeLeft(el);
      expect(onAction).toHaveBeenCalledWith("star", message);
      unmount();
    }
  });

  it("a mouse moving sideways over a row does not swipe it", () => {
    const { swipe, onAction } = swipeOf("read", "archive");
    const { el } = row({ swipe });
    pointer(el, "pointerdown", 300, 100, "mouse");
    pointer(el, "pointermove", 100, 100, "mouse");
    pointer(el, "pointerup", 100, 100, "mouse");
    fireEvent.mouseDown(el, { clientX: 300, clientY: 100 });
    fireEvent.mouseMove(el, { clientX: 100, clientY: 100 });
    fireEvent.mouseUp(el, { clientX: 100, clientY: 100 });
    expect(onAction).not.toHaveBeenCalled();
    expect(screen.queryByTestId("swipe-background")).toBeNull();
  });

  it("does not swipe while messages are selected", () => {
    const { swipe, onAction } = swipeOf("read", "archive");
    const { el } = row({ swipe, bulkSelectMode: true });
    swipeLeft(el);
    expect(onAction).not.toHaveBeenCalled();
  });

  it("a finger on a row turns its drag to folders off; a mouse turns it back on", () => {
    const { el } = row();
    expect(el.draggable).toBe(true);
    pointer(el, "pointerdown", 10, 10, "touch");
    expect(el.draggable).toBe(false);
    expect(el.hasAttribute("data-touch")).toBe(true);
    // A browser that drags anyway (its touch drag after a long press) is refused.
    expect(dragStart(el).defaultPrevented).toBe(true);
    pointer(el, "pointerup", 10, 10, "touch");

    pointer(el, "pointerdown", 10, 10, "mouse");
    expect(el.draggable).toBe(true);
    expect(el.hasAttribute("data-touch")).toBe(false);
    expect(dragStart(el).defaultPrevented).toBe(false);
  });

  it("text selection is off only while a finger is on the row", () => {
    const { el } = row();
    expect(el.className).toContain("data-[touch]:select-none");
    expect(el.className).not.toMatch(/(^| )select-none/);
  });

  it("a long press with a finger opens the row's menu on a wide row; a held mouse does not", () => {
    vi.useFakeTimers();
    const { el, onOpenMenu, onClick } = row({ density: "compact" });
    pointer(el, "pointerdown", 100, 50, "mouse");
    act(() => vi.advanceTimersByTime(800));
    expect(onOpenMenu).not.toHaveBeenCalled();
    pointer(el, "pointerup", 100, 50, "mouse");

    pointer(el, "pointerdown", 100, 50, "touch");
    act(() => vi.advanceTimersByTime(500));
    expect(onOpenMenu).toHaveBeenCalledWith(message, { x: 100, y: 50 }, el);
    pointer(el, "pointerup", 100, 50, "touch");
    fireEvent.click(el);
    expect(onClick).not.toHaveBeenCalled();
  });

  it("a long press set to Select selects a wide row", () => {
    vi.useFakeTimers();
    const onHold = vi.fn();
    const { el, onOpenMenu } = row({ onHold });
    pointer(el, "pointerdown", 100, 50, "touch");
    act(() => vi.advanceTimersByTime(500));
    expect(onHold).toHaveBeenCalledWith(message);
    expect(onOpenMenu).not.toHaveBeenCalled();
  });

  it("a Menu swipe opens the menu by the row (a popover), not the phone's sheet", () => {
    const { swipe, onAction } = swipeOf("read", "menu");
    const { el, onOpenMenu } = row({ swipe });
    vi.spyOn(el, "getBoundingClientRect").mockReturnValue({ left: 200, bottom: 80 } as DOMRect);
    swipeLeft(el);
    expect(onOpenMenu).toHaveBeenCalledWith(message, { x: 224, y: 80 }, el);
    expect(onAction).not.toHaveBeenCalled();
  });

  it("on a phone a Menu swipe still goes to the list (its sheet)", () => {
    Object.defineProperty(window, "innerWidth", { value: 400, configurable: true });
    const { swipe, onAction } = swipeOf("read", "menu");
    const { el, onOpenMenu } = row({ swipe, mobile: true });
    swipeLeft(el);
    expect(onAction).toHaveBeenCalledWith("menu", message);
    expect(onOpenMenu).not.toHaveBeenCalled();
  });

  it("a line of an expanded conversation is marked for a finger on a wide layout", () => {
    const line = { ...message, message_id: null, in_reply_to: null, cc_addresses: "" } as unknown as ThreadMessage;
    render(
      <ConversationSubRow
        message={line}
        activeFolder="INBOX"
        isSelected={false}
        isCursor={false}
        density="comfortable"
        mobile={false}
        onOpen={vi.fn()}
        onOpenMenu={vi.fn()}
      />,
    );
    const el = screen.getByTestId("conversation-sub-row");
    pointer(el, "pointerdown", 10, 10, "touch");
    expect(el.hasAttribute("data-touch")).toBe(true);
    expect(el.draggable).toBe(false);
    pointer(el, "pointerdown", 10, 10, "mouse");
    expect(el.hasAttribute("data-touch")).toBe(false);
  });
});
