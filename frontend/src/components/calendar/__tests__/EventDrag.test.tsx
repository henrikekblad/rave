import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderWithIntl } from "@/test/intl";
import { answerConfirm } from "@/test/confirm";
import { useCalendarStore } from "@/stores/useCalendarStore";
import type { CalendarEvent, InvitationsOutcome } from "@/types/calendar";

/*
 * Dragging events (#270): moving and resizing in the week and day views,
 * snapping, Escape, a repeating event's choice, events that may not move,
 * Undo and Send now in the toast, the month view, touch and the keyboard.
 */

const state = vi.hoisted(() => ({
  events: [] as CalendarEvent[],
  invitations: undefined as InvitationsOutcome | undefined,
  mutate: vi.fn(),
  post: vi.fn(),
}));

vi.mock("@/hooks/useIsMobile", () => ({ useIsMobile: () => false }));
vi.mock("@/hooks/useCalendar", async (orig) => ({
  ...(await orig<typeof import("@/hooks/useCalendar")>()),
  useCalendarEvents: () => ({ data: { events: state.events } }),
  useUpdateEvent: () => ({ mutateAsync: state.mutate, isPending: false }),
}));
vi.mock("../TaskChip", () => ({ TaskChip: () => null, useTasksByDay: () => new Map() }));
vi.mock("../dayNotes", () => ({
  DayNoteMark: () => null,
  useCalendarDayNotes: () => ({ notes: new Map(), open: vi.fn() }),
  useOpenDayNoteAction: () => vi.fn(),
}));
vi.mock("@/lib/api", async (orig) => ({ ...(await orig<typeof import("@/lib/api")>()), apiPost: state.post }));
const toastMock = vi.hoisted(() => Object.assign(vi.fn(), { error: vi.fn(), success: vi.fn(), info: vi.fn() }));
vi.mock("sonner", () => ({ toast: toastMock }));

import { WeekView } from "../WeekView";
import { DayView } from "../DayView";
import { MonthView } from "../MonthView";

const ev = (over: Partial<CalendarEvent> = {}): CalendarEvent => ({
  id: "ev-1",
  title: "Planning",
  description: "",
  location: "",
  start_time: "2027-03-02T10:00:00",
  end_time: "2027-03-02T11:00:00",
  all_day: false,
  recurrence_rule: null,
  attendees: "[]",
  organizer: "",
  status: "confirmed",
  source: "local",
  source_uid: null,
  meeting_url: null,
  color: "blue",
  reminder_minutes: null,
  created_at: "",
  updated_at: "",
  calendar_id: 1,
  ...over,
});

function rect(left: number, top: number, width: number, height: number): DOMRect {
  return { left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => ({}) } as DOMRect;
}

/** Columns 100 px wide side by side, a minute per pixel from the top (as the grid draws). */
function layOutColumns(testId: string) {
  screen.getAllByTestId(testId).forEach((el, i) => {
    el.getBoundingClientRect = () => rect(100 + i * 100, 0, 100, 1440);
  });
}

/** The month's 42 cells, 100 px squares, seven a row. */
function layOutMonth() {
  screen.getAllByTestId("month-day-cell").forEach((el, i) => {
    el.getBoundingClientRect = () => rect((i % 7) * 100, Math.floor(i / 7) * 100, 100, 100);
  });
}

function renderView(ui: React.ReactElement) {
  return renderWithIntl(<QueryClientProvider client={new QueryClient()}>{ui}</QueryClientProvider>);
}

const chip = (id = "ev-1") => document.querySelector<HTMLElement>(`[data-event-id="${id}"]`)!;
const mouse = { pointerId: 1, pointerType: "mouse", button: 0 };

/** A mouse drag on `el` from (x0, y0) to (x1, y1). */
async function drag(el: Element, [x0, y0]: [number, number], [x1, y1]: [number, number], extra: Record<string, unknown> = {}) {
  fireEvent.pointerDown(el, { ...mouse, clientX: x0, clientY: y0 });
  fireEvent.pointerMove(document.body, { ...mouse, clientX: (x0 + x1) / 2, clientY: (y0 + y1) / 2, ...extra });
  fireEvent.pointerMove(document.body, { ...mouse, clientX: x1, clientY: y1, ...extra });
  await act(async () => {
    fireEvent.pointerUp(document.body, { ...mouse, clientX: x1, clientY: y1, ...extra });
  });
}

/** The body of the n-th save (PUT). */
const saved = (n = 0) => state.mutate.mock.calls[n][0];

beforeEach(() => {
  useCalendarStore.setState({ selectedDate: new Date(2027, 2, 2), selectedEvent: null });
  state.events = [ev()];
  state.invitations = undefined;
  state.mutate.mockReset();
  state.mutate.mockImplementation(async (args: { id: string }) => ({ ...ev(), id: args.id, invitations: state.invitations }));
  state.post.mockReset();
  state.post.mockResolvedValue({});
  toastMock.mockClear();
  toastMock.error.mockClear();
  toastMock.success.mockClear();
});

describe("dragging in the week view", () => {
  // Week of Monday 1 March 2027: the event is on Tuesday (column 1, x 200–300), 10:00–11:00.
  function renderWeek() {
    renderView(<WeekView weekStartsOn={1} timeFormat="24h" />);
    layOutColumns("week-day-column");
  }

  it("moves an event to another day and time, snapped to 15 minutes, with a ghost showing the new time", async () => {
    renderWeek();
    // Taken 10 minutes below its start, dropped on Thursday at 14:07 + 10.
    fireEvent.pointerDown(chip(), { ...mouse, clientX: 250, clientY: 610 });
    fireEvent.pointerMove(document.body, { ...mouse, clientX: 450, clientY: 857 });
    const ghost = screen.getByTestId("calendar-drag-ghost");
    expect(ghost.textContent).toContain("14:00 – 15:00");
    expect(chip().className).toContain("opacity-40");
    await act(async () => {
      fireEvent.pointerUp(document.body, { ...mouse, clientX: 450, clientY: 857 });
    });
    expect(screen.queryByTestId("calendar-drag-ghost")).toBeNull();
    expect(saved()).toMatchObject({ id: "ev-1", defer: true, start_time: "2027-03-04T14:00:00", end_time: "2027-03-04T15:00:00", all_day: false });
    expect(saved().scope).toBeUndefined();
    expect(toastMock.mock.calls[0][0]).toMatch(/^Moved to /);
    // The click that ends a drag does not open the event.
    fireEvent.click(chip());
    expect(useCalendarStore.getState().selectedEvent).toBeNull();
  });

  it("snaps to 5 minutes with Alt held", async () => {
    renderWeek();
    await drag(chip(), [250, 600], [250, 847], { altKey: true });
    expect(saved()).toMatchObject({ start_time: "2027-03-02T14:05:00", end_time: "2027-03-02T15:05:00" });
  });

  it("changes when it ends from its bottom edge, and when it starts from its top edge", async () => {
    renderWeek();
    await drag(chip().querySelector("[data-drag-edge='end']")!, [250, 659], [250, 727]);
    expect(saved()).toMatchObject({ start_time: "2027-03-02T10:00:00", end_time: "2027-03-02T12:00:00" });
    expect(toastMock.mock.calls[0][0]).toMatch(/^Changed to /);
    await drag(chip().querySelector("[data-drag-edge='start']")!, [250, 601], [250, 541]);
    expect(saved(1)).toMatchObject({ start_time: "2027-03-02T09:00:00", end_time: "2027-03-02T11:00:00" });
  });

  it("never makes an event shorter than the step", async () => {
    renderWeek();
    await drag(chip().querySelector("[data-drag-edge='end']")!, [250, 659], [250, 500]);
    expect(saved()).toMatchObject({ start_time: "2027-03-02T10:00:00", end_time: "2027-03-02T10:15:00" });
  });

  it("cancels with Escape: nothing saved, and the click after it opens nothing", async () => {
    renderWeek();
    fireEvent.pointerDown(chip(), { ...mouse, clientX: 250, clientY: 610 });
    fireEvent.pointerMove(document.body, { ...mouse, clientX: 450, clientY: 900 });
    expect(screen.getByTestId("calendar-drag-ghost")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("calendar-drag-ghost")).toBeNull();
    fireEvent.pointerUp(document.body, { ...mouse, clientX: 450, clientY: 900 });
    fireEvent.click(chip());
    expect(state.mutate).not.toHaveBeenCalled();
    expect(useCalendarStore.getState().selectedEvent).toBeNull();
  });

  it("a click without moving still opens the event", () => {
    renderWeek();
    fireEvent.pointerDown(chip(), { ...mouse, clientX: 250, clientY: 610 });
    fireEvent.pointerMove(document.body, { ...mouse, clientX: 251, clientY: 611 });
    fireEvent.pointerUp(document.body, { ...mouse, clientX: 251, clientY: 611 });
    fireEvent.click(chip());
    expect(useCalendarStore.getState().selectedEvent).toBe("ev-1");
    expect(state.mutate).not.toHaveBeenCalled();
  });

  it("puts it back with Undo, and offers Send now while the guests' update waits", async () => {
    state.invitations = { status: "deferred", guests: 2, method: "REQUEST", from: "alice@example.com", code: null, outbox: ["out-1"], due: 0 };
    renderWeek();
    await drag(chip(), [250, 600], [250, 720]);
    const [, opts] = toastMock.mock.calls[0];
    expect(opts.description).toBe("The 2 guests are sent the update in a minute.");
    expect(opts.cancel.label).toBe("Send now");
    await act(async () => opts.cancel.onClick());
    expect(state.post).toHaveBeenCalledWith("/outbox/out-1/send-now", {});
    expect(opts.action.label).toBe("Undo");
    await act(async () => opts.action.onClick());
    expect(saved(1)).toMatchObject({ id: "ev-1", defer: true, start_time: "2027-03-02T10:00:00", end_time: "2027-03-02T11:00:00" });
    // Once only.
    await act(async () => opts.action.onClick());
    expect(state.mutate).toHaveBeenCalledTimes(2);
  });

  it("asks which occurrences of a repeating event move, as the form does", async () => {
    state.events = [ev({ id: "ev-1_20270302T100000", series_id: "ev-1", recurrence_rule: "FREQ=WEEKLY" })];
    state.mutate.mockImplementation(async () => ({ ...ev(), id: "new-series" }));
    renderWeek();
    await drag(chip("ev-1_20270302T100000"), [250, 600], [250, 720]);
    expect(await answerConfirm("This and following events")).toBe("Change a repeating event");
    await waitFor(() => expect(state.mutate).toHaveBeenCalled());
    expect(saved()).toMatchObject({ id: "ev-1_20270302T100000", scope: "following", start_time: "2027-03-02T12:00:00" });
    // Undo moves the series split off back whole.
    await act(async () => toastMock.mock.calls[0][1].action.onClick());
    expect(saved(1)).toMatchObject({ id: "new-series", scope: "all", start_time: "2027-03-02T10:00:00" });
  });

  it("moves nothing when the choice is cancelled", async () => {
    state.events = [ev({ recurrence_rule: "FREQ=DAILY" })];
    renderWeek();
    await drag(chip(), [250, 600], [250, 720]);
    await answerConfirm("Cancel");
    expect(state.mutate).not.toHaveBeenCalled();
  });

  it.each([
    ["a subscribed calendar's", { source: "subscription" }],
    ["a read-only Google calendar's", { source: "google-readonly" }],
    ["someone else's meeting", { guest_copy: true }],
    ["an accepted invitation", { source: "invite" }],
    ["a shared calendar's read-only", { shared: { share: "s", owner: "bob@example.com", owner_name: "Bob", role: "read" as const, can_edit: false } }],
    ["a meeting whose times its organizer keeps", { shared: { share: "s", owner: "bob@example.com", owner_name: "Bob", role: "write" as const, can_edit: true, times_locked: true } }],
    ["a cancelled", { status: "cancelled" }],
  ])("does not move %s event", async (_, over) => {
    state.events = [ev(over as Partial<CalendarEvent>)];
    renderWeek();
    expect(chip().querySelector("[data-drag-edge]")).toBeNull();
    await drag(chip(), [250, 600], [450, 800]);
    expect(screen.queryByTestId("calendar-drag-ghost")).toBeNull();
    expect(state.mutate).not.toHaveBeenCalled();
  });

  it("moves an all-day event to another day in the all-day row", async () => {
    state.events = [ev({ all_day: true, start_time: "2027-03-02T00:00:00", end_time: "2027-03-03T23:59:59" })];
    renderView(<WeekView weekStartsOn={1} timeFormat="24h" />);
    screen.getAllByTestId("week-allday-cell").forEach((el, i) => {
      el.getBoundingClientRect = () => rect(100 + i * 100, 0, 100, 30);
    });
    // Taken on Wednesday (its second day), dropped on Friday: Thursday to Friday.
    const wednesday = document.querySelectorAll<HTMLElement>('[data-event-id="ev-1"]')[1];
    await drag(wednesday, [350, 10], [550, 10]);
    expect(saved()).toMatchObject({ start_time: "2027-03-04T00:00:00", end_time: "2027-03-05T23:59:59", all_day: true });
  });

  it("moves with the keyboard from the event's menu, telling screen readers", async () => {
    renderWeek();
    fireEvent.contextMenu(chip());
    fireEvent.click(screen.getByText("Move…"));
    expect(screen.getByTestId("calendar-drag-live").textContent).toContain("Moving Planning.");
    expect(document.activeElement).toBe(chip());
    fireEvent.keyDown(window, { key: "ArrowDown" });
    fireEvent.keyDown(window, { key: "ArrowDown" });
    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(screen.getByTestId("calendar-drag-ghost").textContent).toContain("10:30 – 11:30");
    fireEvent.keyDown(window, { key: "ArrowDown", shiftKey: true });
    await act(async () => {
      fireEvent.keyDown(window, { key: "Enter" });
    });
    expect(saved()).toMatchObject({ start_time: "2027-03-03T10:30:00", end_time: "2027-03-03T11:45:00" });
  });

  it("drops a keyboard move with Escape", () => {
    renderWeek();
    fireEvent.contextMenu(chip());
    fireEvent.click(screen.getByText("Move…"));
    fireEvent.keyDown(window, { key: "ArrowDown" });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("calendar-drag-ghost")).toBeNull();
    expect(screen.getByTestId("calendar-drag-live").textContent).toBe("Not moved");
    expect(state.mutate).not.toHaveBeenCalled();
  });

  it("offers no Move… for an event that cannot move", () => {
    state.events = [ev({ guest_copy: true })];
    renderWeek();
    fireEvent.contextMenu(chip());
    expect(screen.queryByText("Move…")).toBeNull();
  });
});

describe("dragging with a finger", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());
  const touch = { pointerId: 7, pointerType: "touch", button: 0 };

  function renderDay() {
    renderView(<DayView timeFormat="24h" />);
    screen.getByTestId("day-column").getBoundingClientRect = () => rect(60, 0, 300, 1440);
  }

  it("leaves a finger that moves at once to scrolling and paging", () => {
    renderDay();
    fireEvent.pointerDown(chip(), { ...touch, clientX: 100, clientY: 610 });
    fireEvent.pointerMove(document.body, { ...touch, clientX: 100, clientY: 680 });
    act(() => vi.advanceTimersByTime(600));
    fireEvent.pointerMove(document.body, { ...touch, clientX: 100, clientY: 700 });
    expect(screen.queryByTestId("calendar-drag-ghost")).toBeNull();
    // Nor does the page stop scrolling.
    const scroll = new Event("touchmove", { bubbles: true, cancelable: true });
    chip().dispatchEvent(scroll);
    expect(scroll.defaultPrevented).toBe(false);
  });

  it("drags after holding still, and the page does not scroll meanwhile", async () => {
    renderDay();
    fireEvent.pointerDown(chip(), { ...touch, clientX: 100, clientY: 610 });
    act(() => vi.advanceTimersByTime(500));
    expect(screen.getByTestId("calendar-drag-ghost")).toBeTruthy();
    const scroll = new Event("touchmove", { bubbles: true, cancelable: true });
    chip().dispatchEvent(scroll);
    expect(scroll.defaultPrevented).toBe(true);
    fireEvent.pointerMove(document.body, { ...touch, clientX: 100, clientY: 730 });
    await act(async () => {
      fireEvent.pointerUp(document.body, { ...touch, clientX: 100, clientY: 730 });
    });
    expect(saved()).toMatchObject({ start_time: "2027-03-02T12:00:00", end_time: "2027-03-02T13:00:00" });
  });

  it("opens the menu when held and let go without dragging", () => {
    renderDay();
    fireEvent.pointerDown(chip(), { ...touch, clientX: 100, clientY: 610 });
    act(() => vi.advanceTimersByTime(500));
    // The browser's own long-press menu waits for the finger.
    fireEvent.contextMenu(chip());
    expect(screen.queryByText("Move…")).toBeNull();
    fireEvent.pointerUp(document.body, { ...touch, clientX: 100, clientY: 610 });
    expect(screen.getByText("Move…")).toBeTruthy();
    expect(state.mutate).not.toHaveBeenCalled();
  });
});

describe("dragging in the month view", () => {
  // March 2027 starts on a Monday: cell 0 is 1 March.
  function renderMonth() {
    renderView(<MonthView weekStartsOn={1} timeFormat="24h" />);
    layOutMonth();
  }

  it("moves an event to another day at the same time of day", async () => {
    renderMonth();
    // Tuesday 2 March (cell 1) to Friday 12 March (cell 11).
    await drag(chip(), [150, 50], [450, 150]);
    expect(saved()).toMatchObject({ start_time: "2027-03-12T10:00:00", end_time: "2027-03-12T11:00:00" });
  });

  it("moves a multi-day event whole, from whichever of its days it is taken", async () => {
    state.events = [ev({ all_day: true, start_time: "2027-03-02T00:00:00", end_time: "2027-03-04T23:59:59" })];
    renderMonth();
    // Its third day (Thursday 4 March, cell 3) dropped on Thursday 11 March (cell 10).
    const thursday = document.querySelectorAll<HTMLElement>('[data-event-id="ev-1"]')[2];
    fireEvent.pointerDown(thursday, { ...mouse, clientX: 350, clientY: 50 });
    fireEvent.pointerMove(document.body, { ...mouse, clientX: 350, clientY: 150 });
    // The days it would cover are marked.
    const cells = screen.getAllByTestId("month-day-cell");
    expect([8, 9, 10].every((i) => cells[i].className.includes("ring-primary"))).toBe(true);
    expect(cells[11].className).not.toContain("ring-primary");
    await act(async () => {
      fireEvent.pointerUp(document.body, { ...mouse, clientX: 350, clientY: 150 });
    });
    expect(saved()).toMatchObject({ start_time: "2027-03-09T00:00:00", end_time: "2027-03-11T23:59:59", all_day: true });
  });
});
