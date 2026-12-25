import { act, fireEvent, screen, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { useUiStore } from "@/stores/useUiStore";
import type { Board, BoardCard, Task, TaskList } from "@/types/task";
import { TasksPanel } from "../TasksPanel";
import { forgetShownColumns } from "../BoardView";

const api = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn(), put: vi.fn(), patch: vi.fn(), del: vi.fn() }));
vi.mock("@/lib/api", () => ({ apiGet: api.get, apiPost: api.post, apiPut: api.put, apiPatch: api.patch, apiDelete: api.del }));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));
const env = vi.hoisted(() => ({ mobile: true, reduced: false }));
vi.mock("@/hooks/useIsMobile", () => ({ useIsMobile: () => env.mobile }));
vi.mock("framer-motion", async (importOriginal) => ({
  ...(await importOriginal<typeof import("framer-motion")>()),
  useReducedMotion: () => env.reduced,
}));

const WIDTH = 400;
const vibrate = vi.fn();

function list(): TaskList {
  return {
    id: 1,
    name: "Project",
    color: "blue",
    kind: "local",
    account_id: null,
    account: null,
    can_write: true,
    open: 3,
    detached: false,
    features: { priority: true, due_time: true, reminders: true },
    view: "board",
  };
}

function card(over: Partial<BoardCard>): BoardCard {
  return {
    id: "t",
    list_id: 1,
    uid: "u",
    title: "Task",
    notes: "",
    due: null,
    due_all_day: false,
    due_zone: null,
    priority: 0,
    completed: false,
    completed_at: null,
    parent_id: null,
    reminder_minutes: null,
    mail: null,
    created_at: null,
    updated_at: null,
    can_write: true,
    position: 0,
    assignees: [],
    assigned_to_me: false,
    column: "todo",
    order_key: "",
    archived: false,
    ...over,
  };
}

const board: Board = {
  list_id: 1,
  kind: "local",
  can_write: true,
  view: "board",
  format: 1,
  default: true,
  columns: [
    { id: "todo", name: "", role: "todo" },
    { id: "doing", name: "", role: "in_progress" },
    { id: "done", name: "", role: "done" },
  ],
  cards: [
    card({ id: "a", title: "Draft the plan" }),
    card({ id: "c", title: "Ship it", column: "doing" }),
    card({ id: "d", title: "Kick-off", column: "done", completed: true }),
  ],
};

async function setup() {
  api.get.mockImplementation((path: string) => {
    if (path === "/tasks/lists") return Promise.resolve({ lists: [list()] });
    if (path === "/tasks/lists/1/board") return Promise.resolve(board);
    if (path.startsWith("/tasks?")) return Promise.resolve({ tasks: board.cards as Task[] });
    return Promise.reject(new Error(`unexpected ${path}`));
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  renderWithIntl(
    <QueryClientProvider client={client}>
      <TasksPanel />
    </QueryClientProvider>,
  );
  await screen.findByTestId("board-pager");
  // Timers from here on: the slides.
  vi.useFakeTimers();
  const pager = screen.getByTestId("board-pager");
  const track = () => screen.getByTestId("board-pager-track");
  const panes = () => [...track().querySelectorAll<HTMLElement>("[data-board-pane]")];
  const shown = () => screen.getByTestId("board-column").dataset.column;
  const selected = () => screen.getAllByRole("tab").find((t) => t.getAttribute("aria-selected") === "true")?.textContent;
  return { pager, track, panes, shown, selected };
}

function touch(target: EventTarget, type: string, points: [number, number][] = []) {
  const e = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(e, "touches", { value: points.map(([clientX, clientY]) => ({ clientX, clientY })) });
  act(() => {
    target.dispatchEvent(e);
  });
  return e;
}

/** A finger from x0 to x1 (same height), in steps, then lifted. */
function swipe(target: EventTarget, x0: number, x1: number, lift = true) {
  touch(target, "touchstart", [[x0, 300]]);
  touch(target, "touchmove", [[x0 + Math.sign(x1 - x0) * 12, 300]]);
  touch(target, "touchmove", [[x1, 300]]);
  if (lift) touch(target, "touchend");
}

describe("board columns on a phone, swiped", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    forgetShownColumns();
    act(() => useUiStore.setState({ taskListId: 1, taskId: null, viewMode: "tasks" }));
    env.mobile = true;
    env.reduced = false;
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(WIDTH);
    Object.defineProperty(window, "innerWidth", { value: WIDTH, configurable: true });
    Object.defineProperty(navigator, "vibrate", { value: vibrate, configurable: true });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("draws the column after the shown one beside it, hidden and inert; none before the first", async () => {
    const { panes, pager } = await setup();
    expect(panes().map((p) => p.dataset.boardPane)).toEqual(["current", "next"]);
    expect(panes()[1].hasAttribute("inert")).toBe(true);
    expect(panes()[1].getAttribute("aria-hidden")).toBe("true");
    expect(panes()[1].style.transform).toBe("translateX(100%)");
    expect(within(panes()[1]).getByTestId("board-column-beside").dataset.column).toBe("doing");
    // One column for the screen reader and the tests: the one shown.
    expect(screen.getAllByTestId("board-column")).toHaveLength(1);
    expect(screen.getAllByRole("region", { name: /cards?$/ })).toHaveLength(1);
    expect(pager.style.touchAction).toBe("pan-y pinch-zoom");
  });

  it("lets the columns follow the finger, buzzes once at the threshold, and slides the next one in", async () => {
    const { pager, track, panes, shown, selected } = await setup();
    touch(pager, "touchstart", [[300, 300]]);
    const move = touch(pager, "touchmove", [[285, 301]]);
    expect(move.defaultPrevented).toBe(true);
    expect(track().style.transform).toBe("translateX(-15px)");
    touch(pager, "touchmove", [[200, 302]]);
    expect(track().style.transform).toBe("translateX(-100px)");
    expect(vibrate).not.toHaveBeenCalled();
    touch(pager, "touchmove", [[150, 302]]);
    touch(pager, "touchmove", [[140, 302]]);
    expect(vibrate).toHaveBeenCalledTimes(1);
    touch(pager, "touchend");
    expect(track().style.transform).toBe("translateX(-100%)");
    // The tab is picked at once, the column follows when the slide ends.
    expect(selected()).toMatch(/^In progress/);
    expect(shown()).toBe("todo");
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("doing");
    expect(track().style.transform).toBe("");
    expect(panes().map((p) => p.dataset.boardPane)).toEqual(["prev", "current", "next"]);
  });

  it("swiping right goes to the column before", async () => {
    const { pager, shown } = await setup();
    swipe(pager, 300, 100);
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("doing");
    swipe(pager, 100, 300);
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("todo");
  });

  it("springs back from a short swipe", async () => {
    const { pager, track, shown, selected } = await setup();
    vi.setSystemTime(0);
    touch(pager, "touchstart", [[300, 300]]);
    touch(pager, "touchmove", [[288, 300]]);
    act(() => vi.advanceTimersByTime(200)); // slow: no flick
    touch(pager, "touchmove", [[260, 300]]);
    act(() => vi.advanceTimersByTime(200));
    touch(pager, "touchend");
    expect(track().style.transform).toBe("");
    expect(track().style.transition).toContain("transform");
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("todo");
    expect(selected()).toMatch(/^To do/);
  });

  it("holds back like a rubber band past the first and last column, without buzzing or paging", async () => {
    const { pager, track, shown } = await setup();
    swipe(pager, 100, 300, false);
    const offset = Number(/translateX\((-?[\d.]+)px\)/.exec(track().style.transform)?.[1]);
    expect(offset).toBeGreaterThan(0);
    expect(offset).toBeLessThan(200 / 2);
    touch(pager, "touchend");
    expect(vibrate).not.toHaveBeenCalled();
    expect(track().style.transform).toBe("");
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("todo");
    // The last column: no wrap to the first.
    fireEvent.click(screen.getByRole("tab", { name: /Done/ }));
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("done");
    swipe(pager, 300, 50);
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("done");
    expect(vibrate).not.toHaveBeenCalled();
  });

  it("leaves a vertical move to the column's scrolling", async () => {
    const { pager, track } = await setup();
    touch(pager, "touchstart", [[200, 300]]);
    const move = touch(pager, "touchmove", [[203, 250]]);
    touch(pager, "touchmove", [[150, 200]]);
    expect(move.defaultPrevented).toBe(false);
    expect(track().style.transform).toBe("");
    touch(pager, "touchend");
  });

  it("opens a card on a tap, but not on the click that ends a swipe", async () => {
    const { pager } = await setup();
    const body = within(within(screen.getByTestId("board-column")).getByTestId("board-card")).getAllByRole("button")[0];
    swipe(body, 300, 250);
    fireEvent.click(body);
    expect(useUiStore.getState().taskId).toBeNull();
    act(() => vi.advanceTimersByTime(1000));
    // Back where it was (a short swipe), and a plain tap opens the card.
    fireEvent.click(within(within(screen.getByTestId("board-column")).getByTestId("board-card")).getAllByRole("button")[0]);
    expect(useUiStore.getState().taskId).toBe("a");
    expect(pager).toBeTruthy();
  });

  it("slides a tapped tab's column in from its side, even from further away", async () => {
    const { track, panes, shown, selected } = await setup();
    fireEvent.click(screen.getByRole("tab", { name: /Done/ }));
    // Done is drawn beside To do, in place of In progress, and slid to.
    expect(selected()).toMatch(/^Done/);
    expect(within(panes()[1]).getByTestId("board-column-beside").dataset.column).toBe("done");
    expect(track().style.transform).toBe("translateX(-100%)");
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("done");
    expect(panes().map((p) => p.dataset.boardPane)).toEqual(["prev", "current"]);
    // Back to the first: from the left.
    fireEvent.click(screen.getByRole("tab", { name: /To do/ }));
    expect(track().style.transform).toBe("translateX(100%)");
    act(() => vi.advanceTimersByTime(400));
    expect(shown()).toBe("todo");
  });

  it("switches at once with reduced motion", async () => {
    env.reduced = true;
    const { pager, track, shown } = await setup();
    swipe(pager, 300, 100);
    expect(shown()).toBe("doing");
    expect(track().style.transform).toBe("");
    fireEvent.click(screen.getByRole("tab", { name: /Done/ }));
    expect(shown()).toBe("done");
  });

  it("does not swipe while a card is being dragged", async () => {
    const { pager, track } = await setup();
    fireEvent.dragStart(within(screen.getByTestId("board-column")).getByTestId("board-card"));
    swipe(pager, 300, 100, false);
    expect(track().style.transform).toBe("");
    touch(pager, "touchend");
  });

  it("keeps the columns side by side on a wide screen, with no swipe", async () => {
    env.mobile = false;
    api.get.mockImplementation((path: string) => {
      if (path === "/tasks/lists") return Promise.resolve({ lists: [list()] });
      if (path === "/tasks/lists/1/board") return Promise.resolve(board);
      if (path.startsWith("/tasks?")) return Promise.resolve({ tasks: board.cards as Task[] });
      return Promise.reject(new Error(`unexpected ${path}`));
    });
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    renderWithIntl(
      <QueryClientProvider client={client}>
        <TasksPanel />
      </QueryClientProvider>,
    );
    await screen.findByTestId("task-board");
    expect(screen.queryByTestId("board-pager")).toBeNull();
    expect(screen.getAllByTestId("board-column")).toHaveLength(3);
  });
});
