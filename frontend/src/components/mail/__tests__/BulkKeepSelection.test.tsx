import { describe, it, expect, vi, beforeEach } from "vitest";
import type { ReactNode } from "react";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useUiStore } from "@/stores/useUiStore";
import { BulkActionBar } from "../BulkActionBar";
import { noteCursorSelection, noteImplicitSelection, runShortcutHandler } from "@/lib/shortcuts/handlers";

// #156: actions that leave the mail where it is (read, unread, star, tags)
// keep the selection, as in Gmail; moves (archive, delete, spam, move,
// snooze) still end it. A row selected only so a key could act on it is let
// go either way.

// role: what the server says the archive, trash and spam folder are (GET /api/folders).
const ROLES: Record<string, "archive" | "trash" | "spam"> = { Archive: "archive", Trash: "trash", Spam: "spam" };
const FOLDERS = ["INBOX", "Archive", "Trash", "Spam"].map((name) => ({ name, id: `id-${name}`, attributes: [], unread_count: 0, total_count: 0, role: ROLES[name] }));

const api = vi.hoisted(() => ({
  post: vi.fn(async (path: string, body?: unknown): Promise<unknown> => {
    void path;
    void body;
    return { failed_uids: [] };
  }),
  patch: vi.fn(async (path: string, body?: unknown): Promise<unknown> => {
    void path;
    void body;
    return { failed_uids: [] };
  }),
}));
const tags = vi.hoisted(() => ({ add: vi.fn(), remove: vi.fn() }));

vi.mock("@/lib/api", async (orig) => ({
  ...(await orig<typeof import("@/lib/api")>()),
  apiPost: (path: string, body?: unknown) => api.post(path, body),
  apiPatch: (path: string, body?: unknown) => api.patch(path, body),
  apiGet: async () => ({ capabilities: [] }),
}));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: FOLDERS } }) }));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [{ id: "t1", name: "Work", color: "#3366ff" }] } }),
  useBulkAddTag: () => ({ mutate: tags.add }),
  useBulkRemoveTag: () => ({ mutate: tags.remove }),
  useCreateTag: () => ({ mutateAsync: vi.fn(), isPending: false }),
}));
vi.mock("@/hooks/useSnooze", () => ({ useSnoozedFolder: () => "Snoozed" }));
vi.mock("@/components/mail/SnoozeMenu", () => ({ SnoozePicker: () => null, useSnoozeWithUndo: () => vi.fn(), useUnsnoozeNow: () => vi.fn() }));

function wrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  client.setQueryData(["folders"], { folders: FOLDERS });
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  }
  return Wrapper;
}

const selected = () => useUiStore.getState().selectedMessageUids;

beforeEach(() => {
  api.post.mockClear();
  api.patch.mockClear();
  tags.add.mockClear();
  tags.remove.mockClear();
  noteCursorSelection(null);
  noteImplicitSelection(null);
  useUiStore.setState({
    activeFolder: "INBOX",
    activeYear: null,
    activeSource: null,
    listFilters: [],
    activeTagId: null,
    searchActive: false,
    searchQuery: "",
    conversationView: false,
    selectedMessageUids: [3, 4],
    selectAllMatchingFor: null,
    selectedMessageUid: null,
  });
});

describe("the selection after an action on it (#156)", () => {
  it.each(["Mark as read", "Mark as unread", "Star"])("%s keeps it", async (name) => {
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByRole("button", { name })).toHaveProperty("disabled", false));
    expect(selected()).toEqual([3, 4]);
  });

  it("the keys Shift+I and Shift+U keep it too", async () => {
    render(<BulkActionBar />, { wrapper: wrapper() });
    act(() => {
      runShortcutHandler("bulk", "markRead");
    });
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    act(() => {
      runShortcutHandler("bulk", "markUnread");
    });
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(2));
    expect(selected()).toEqual([3, 4]);
  });

  it("adding and removing a tag keep it", async () => {
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Add tag" }));
    fireEvent.click(within(screen.getByRole("listbox")).getByRole("option", { name: /Work/ }));
    expect(tags.add).toHaveBeenCalledWith(expect.objectContaining({ tagId: "t1" }));
    expect(selected()).toEqual([3, 4]);
    fireEvent.click(screen.getByRole("button", { name: "Add tag" }));
    fireEvent.click(screen.getByRole("button", { name: "Remove tag “Work”" }));
    expect(tags.remove).toHaveBeenCalledWith(expect.objectContaining({ tagId: "t1" }));
    expect(selected()).toEqual([3, 4]);
  });

  it("Archive and Delete, which move the mail, end it", async () => {
    const { unmount } = render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Archive" }));
    await waitFor(() => expect(selected()).toEqual([]));
    unmount();
    useUiStore.setState({ selectedMessageUids: [3, 4] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(selected()).toEqual([]));
  });

  it("a row selected only for Shift+I on the list's cursor is let go", async () => {
    const picked = [7];
    noteCursorSelection(picked);
    useUiStore.setState({ selectedMessageUids: picked });
    render(<BulkActionBar />, { wrapper: wrapper() });
    act(() => {
      runShortcutHandler("bulk", "markRead");
    });
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(selected()).toEqual([]));
  });

  it("a row selected only for a key's menu (l, .) is let go after a pick; one selected by hand stays", async () => {
    useUiStore.setState({ selectedMessageUids: [7] });
    noteImplicitSelection(7);
    const { unmount } = render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Add tag" }));
    fireEvent.click(within(screen.getByRole("listbox")).getByRole("option", { name: /Work/ }));
    expect(tags.add).toHaveBeenCalledTimes(1);
    expect(selected()).toEqual([]);
    unmount();

    useUiStore.setState({ selectedMessageUids: [7] });
    noteImplicitSelection(7);
    render(<BulkActionBar />, { wrapper: wrapper() });
    act(() => {
      runShortcutHandler("bulk", "moreActions");
    });
    fireEvent.click(within(screen.getByTestId("bulk-more-menu")).getByRole("menuitem", { name: "Mark as read" }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(selected()).toEqual([]));

    act(() => useUiStore.setState({ selectedMessageUids: [7, 8] }));
    act(() => {
      runShortcutHandler("bulk", "moreActions");
    });
    fireEvent.click(within(screen.getByTestId("bulk-more-menu")).getByRole("menuitem", { name: "Star" }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(2));
    expect(selected()).toEqual([7, 8]);
  });
});
