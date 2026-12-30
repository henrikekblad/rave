import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { useUiStore } from "@/stores/useUiStore";
import type { Task, TaskChange, TaskList } from "@/types/task";
import { applyBoardUpdate } from "@/hooks/useBoards";
import { TasksPanel } from "../TasksPanel";

/**
 * What an AI agent changed on a list of the user's own (backend tasks::seen):
 * shown as a list, the list's count in the sidebar, a mark on the task, and
 * *Mark all as seen* above it; opening the task sees it.
 */

const api = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn(), put: vi.fn(), patch: vi.fn(), del: vi.fn() }));
vi.mock("@/lib/api", () => ({ apiGet: api.get, apiPost: api.post, apiPut: api.put, apiPatch: api.patch, apiDelete: api.del }));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));
vi.mock("@/hooks/useIsMobile", () => ({ useIsMobile: () => false }));

const all = { priority: true, due_time: true, reminders: true };
const byAgent: TaskChange = { new: true, assigned: false, moved_from: null, comments: 0, edited: false, by: "", agent: true, at: 1 };

function task(id: string, title: string, change: TaskChange | null): Task {
  return {
    id,
    list_id: 1,
    uid: id,
    title,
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
    change,
  };
}

/** What the server holds: whether the agent's change is still unseen. */
let unseen = true;

function setup() {
  api.get.mockImplementation((path: string) => {
    const own: TaskList = { id: 1, name: "Tasks", color: "blue", kind: "local", account_id: null, account: null, can_write: true, open: 2, detached: false, features: all, view: "list", changed: unseen ? 1 : 0 };
    if (path === "/tasks/lists") return Promise.resolve({ lists: [own] });
    if (path === "/settings/display") return Promise.resolve({ calendar_hidden_task_lists: [] });
    if (path.startsWith("/tasks?")) return Promise.resolve({ tasks: [task("a", "Draft the plan", unseen ? byAgent : null), task("b", "Water the plants", null)] });
    if (/^\/tasks\/[^/]+\/comments$/.test(path)) return Promise.resolve({ shared: false, room: null, account: null, thread: null, comments: [] });
    return Promise.reject(new Error(`unexpected ${path}`));
  });
  api.post.mockImplementation(() => {
    unseen = false;
    return Promise.resolve({ seen: true });
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  renderWithIntl(
    <QueryClientProvider client={client}>
      <TasksPanel />
    </QueryClientProvider>,
  );
  return client;
}

describe("an agent's changes on a list of one's own", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    unseen = true;
    act(() => useUiStore.setState({ taskListId: 1, taskId: null, viewMode: "tasks" }));
  });

  it("are counted beside the list, marked on the task and all seen with Mark all as seen", async () => {
    setup();
    expect((await screen.findByTestId("list-changed")).textContent).toBe("1");
    const rows = await screen.findAllByTestId("task-row");
    const mark = within(rows[0]).getByTestId("card-change");
    expect(mark.getAttribute("title")).toBe("New, by an agent");
    expect(within(rows[1]).queryByTestId("card-change")).toBeNull();
    fireEvent.click(screen.getByTestId("list-mark-seen"));
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/tasks/lists/1/seen", {}));
    await waitFor(() => expect(screen.queryByTestId("card-change")).toBeNull());
    await waitFor(() => expect(screen.queryByTestId("list-changed")).toBeNull());
    expect(screen.queryByTestId("list-mark-seen")).toBeNull();
  });

  it("are seen when the task is opened", async () => {
    setup();
    await screen.findByTestId("card-change");
    act(() => useUiStore.setState({ taskId: "a" }));
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/tasks/a/seen", {}));
    await waitFor(() => expect(screen.queryByTestId("list-changed")).toBeNull());
  });

  it("show as the agent makes them, told by the server's BoardUpdate", async () => {
    unseen = false;
    const client = setup();
    await screen.findAllByTestId("task-row");
    expect(screen.queryByTestId("list-changed")).toBeNull();
    // The agent makes a task: the server tells the open Rave.
    unseen = true;
    act(() => applyBoardUpdate(client, { type: "BoardUpdate", data: { list_id: 1, kind: "changed", cards: [] } }));
    expect((await screen.findByTestId("list-changed")).textContent).toBe("1");
    expect((await screen.findByTestId("card-change")).getAttribute("title")).toBe("New, by an agent");
  });
});
