import { describe, it, expect, vi, beforeEach } from "vitest";
import type { ReactNode } from "react";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useUiStore } from "@/stores/useUiStore";
import { answerConfirm } from "@/test/confirm";
import { BulkActionBar } from "../BulkActionBar";
import { toast } from "sonner";
import { noteImplicitSelection, noteSingleMessageSelection, runLastUndo, runShortcutHandler } from "@/lib/shortcuts/handlers";

// role: what the server says the archive, trash and spam folder are (GET /api/folders).
const ROLES: Record<string, "archive" | "trash" | "spam"> = { Archive: "archive", Trash: "trash", Spam: "spam" };
const FOLDERS = ["INBOX", "Archive", "Trash", "Spam", "Homelab", "Snoozed"].map((name) => ({ name, id: `id-${name}`, attributes: [], unread_count: 0, total_count: 0, role: ROLES[name] }));

/*
 * The folder "Homelab" in conversation view: 14 alerts in two conversations
 * (uids 1-11, newest 11, and 12-14, newest 14) between mail of its own (20,
 * 21). The list shows rows 21, 14, 11 and 20; Ctrl-click on the first and the
 * last row of a conversation selects their newest messages only.
 */
const CONVERSATIONS: Record<number, number[]> = {
  11: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
  14: [12, 13, 14],
  20: [20],
  21: [21],
};

const api = vi.hoisted(() => ({
  gone: new Set<number>(),
  /** The server says where moved messages went (UIDPLUS), as 100, 101, … */
  copyuid: false,
  post: vi.fn(async (path: string, body?: unknown): Promise<unknown> => {
    const { uids } = body as { uids: number[] };
    if (path.endsWith("/conversations")) {
      const present = uids.filter((u) => !api.gone.has(u));
      return {
        uids: present.flatMap((u) => CONVERSATIONS[u] ?? [u]).filter((u) => !api.gone.has(u)),
        missing: uids.filter((u) => api.gone.has(u)),
      };
    }
    if (path === "/export/mbox") return { token: "tok", fileName: "x.mbox", count: 1 };
    if (path === "/messages/move/bulk" || path.endsWith("/delete/bulk")) {
      const failed_uids = uids.filter((u) => api.gone.has(u));
      if (!api.copyuid || !path.includes("move")) return { failed_uids };
      return { failed_uids, moved: uids.filter((u) => !api.gone.has(u)).map((uid, i) => ({ uid, new_uid: 100 + i })) };
    }
    return {};
  }),
  patch: vi.fn(async (path: string, body?: unknown): Promise<unknown> => {
    void path;
    void body;
    return { failed_uids: [] };
  }),
}));

const toasts = vi.hoisted(() => ({ warning: vi.fn(), error: vi.fn() }));
const unsnoozeNow = vi.hoisted(() => vi.fn());
vi.mock("sonner", async (orig) => {
  const real = await orig<typeof import("sonner")>();
  return { ...real, toast: Object.assign(vi.fn(), real.toast, toasts) };
});

vi.mock("@/lib/api", async (orig) => ({
  ...(await orig<typeof import("@/lib/api")>()),
  apiPost: (path: string, body?: unknown) => api.post(path, body),
  apiPatch: (path: string, body?: unknown) => api.patch(path, body),
  apiGet: async () => ({ capabilities: [] }),
  downloadViaLink: () => {},
}));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: FOLDERS } }) }));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [] } }),
  useBulkAddTag: () => ({ mutate: vi.fn() }),
  useBulkRemoveTag: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/hooks/useSnooze", () => ({ useSnoozedFolder: () => "Snoozed" }));
vi.mock("@/components/mail/SnoozeMenu", () => ({ SnoozePicker: () => null, useSnoozeWithUndo: () => vi.fn(), useUnsnoozeNow: () => unsnoozeNow }));

let client: QueryClient;
function wrapper() {
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  client.setQueryData(["folders"], { folders: FOLDERS });
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  }
  return Wrapper;
}

const bodies = (path: string) =>
  api.post.mock.calls.filter(([p]) => p === path).map(([, b]) => b as Record<string, unknown>);

beforeEach(() => {
  api.post.mockClear();
  api.patch.mockClear();
  api.gone.clear();
  api.copyuid = false;
  vi.mocked(toast).mockClear();
  toasts.warning.mockClear();
  unsnoozeNow.mockClear();
  useUiStore.setState({
    activeFolder: "Homelab",
    activeYear: null,
    activeSource: null,
    listFilters: [],
    activeTagId: null,
    searchActive: false,
    searchQuery: "",
    conversationView: true,
    selectedMessageUids: [14, 11],
    selectAllMatchingFor: null,
    selectedMessageUid: null,
  });
});

describe("Acting on conversation rows", () => {
  it("Delete moves every message of the selected conversations in the folder to the trash", async () => {
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(1));
    expect(bodies("/messages/id-Homelab/conversations")).toEqual([{ uids: [14, 11], list: "" }]);
    const move = bodies("/messages/move/bulk")[0];
    expect(move.from_folder).toBe("id-Homelab");
    expect(move.to_folder).toBe("id-Trash");
    expect([...(move.uids as number[])].sort((a, b) => a - b)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
    expect(useUiStore.getState().selectedMessageUids).toEqual([]);
    expect(toasts.warning).not.toHaveBeenCalled();
  });

  it("a conversation's row alone takes its whole conversation, with the list's filters", async () => {
    useUiStore.setState({ selectedMessageUids: [11], listFilters: ["unread"] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Archive" }));
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(1));
    expect(bodies("/messages/id-Homelab/conversations")).toEqual([{ uids: [11], list: "unread=1" }]);
    expect(bodies("/messages/move/bulk")[0]).toMatchObject({ to_folder: "id-Archive", uids: CONVERSATIONS[11] });
  });

  it("a key on one message of an expanded conversation takes that message alone", async () => {
    // Selected by # on the line of message 5 under row 11 (useKeyboardShortcuts).
    const picked = [5];
    noteSingleMessageSelection(picked);
    useUiStore.setState({ selectedMessageUids: picked });
    render(<BulkActionBar />, { wrapper: wrapper() });
    act(() => {
      runShortcutHandler("bulk", "delete");
    });
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(1));
    expect(bodies("/messages/id-Homelab/conversations")).toEqual([]);
    expect(bodies("/messages/move/bulk")[0]).toMatchObject({ to_folder: "id-Trash", uids: [5] });

    // The row's own selection (the same message, selected by hand) is its conversation again.
    api.post.mockClear();
    act(() => useUiStore.setState({ selectedMessageUids: [11] }));
    fireEvent.click(await screen.findByRole("button", { name: "Archive" }));
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(1));
    expect(bodies("/messages/move/bulk")[0]).toMatchObject({ to_folder: "id-Archive", uids: CONVERSATIONS[11] });
    noteSingleMessageSelection(null);
  });

  it("rows already gone are reported and the list loaded again instead of nothing happening", async () => {
    api.gone.add(14);
    render(<BulkActionBar />, { wrapper: wrapper() });
    const invalidate = vi.spyOn(client, "invalidateQueries");
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(1));
    // The row gone already is sent along: the server reports it as not found.
    expect(bodies("/messages/move/bulk")[0].uids).toEqual([...CONVERSATIONS[11], 14]);
    await waitFor(() => expect(toasts.warning).toHaveBeenCalledWith("1 message could not be found and was skipped"));
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ["messages", "Homelab"] });
  });

  it("in the trash the question counts every message deleted for good", async () => {
    useUiStore.setState({ activeFolder: "Trash", selectedMessageUids: [14] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(await answerConfirm("Delete")).toContain("3 messages");
    await waitFor(() => expect(bodies("/messages/id-Trash/delete/bulk")).toEqual([{ uids: [12, 13, 14] }]));
  });

  it("mark as read takes the conversations; star stays with the row's own message", async () => {
    const { unmount } = render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Mark as read" }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    expect((api.patch.mock.calls[0][1] as { uids: number[] }).uids).toHaveLength(14);
    unmount();

    api.post.mockClear();
    api.patch.mockClear();
    useUiStore.setState({ selectedMessageUids: [14, 11] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Star" }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    expect(api.patch.mock.calls[0][1]).toEqual({ uids: [14, 11], flags: ["\\Flagged"], add: true });
    expect(bodies("/messages/id-Homelab/conversations")).toEqual([]);
  });

  it("Unsnooze on a conversation row wakes every snoozed message of it", async () => {
    useUiStore.setState({ activeFolder: "Snoozed", selectedMessageUids: [14] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Unsnooze" }));
    await waitFor(() => expect(unsnoozeNow).toHaveBeenCalledTimes(1));
    expect(bodies("/messages/id-Snoozed/conversations")).toEqual([{ uids: [14], list: "" }]);
    expect(unsnoozeNow).toHaveBeenCalledWith([12, 13, 14]);
    expect(useUiStore.getState().selectedMessageUids).toEqual([]);
  });

  it("Export as mbox takes each row's whole conversation, across folders (#80)", async () => {
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Export as mbox" }));
    await waitFor(() => expect(bodies("/export/mbox")).toHaveLength(1));
    // The server takes each row's conversation (replies in Sent too); the
    // folder's own grouping is not asked for.
    expect(bodies("/export/mbox")[0]).toEqual({
      kind: "threads",
      messages: [{ folder: "id-Homelab", uid: 14 }, { folder: "id-Homelab", uid: 11 }],
    });
    expect(bodies("/messages/id-Homelab/conversations")).toEqual([]);
  });

  it("with conversations off, Export as mbox takes the selected messages", async () => {
    useUiStore.setState({ conversationView: false });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Export as mbox" }));
    await waitFor(() => expect(bodies("/export/mbox")).toHaveLength(1));
    expect(bodies("/export/mbox")[0]).toEqual({
      kind: "messages",
      messages: [{ folder: "id-Homelab", uid: 14 }, { folder: "id-Homelab", uid: 11 }],
    });
  });

  it("with conversations off each row is just its message", async () => {
    useUiStore.setState({ conversationView: false });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(1));
    expect(bodies("/messages/id-Homelab/conversations")).toEqual([]);
    expect(bodies("/messages/move/bulk")[0].uids).toEqual([14, 11]);
  });

  it("a move of the selection says how many went where, with Undo (also z) that moves them back (#156)", async () => {
    api.copyuid = true;
    useUiStore.setState({ conversationView: false });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Archive" }));
    await waitFor(() => expect(toast).toHaveBeenCalledWith("2 messages archived", expect.anything()));
    const options = vi.mocked(toast).mock.calls.at(-1)![1] as { action: { label: string; onClick: () => void } };
    expect(options.action.label).toBe("Undo");
    options.action.onClick();
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(2));
    expect(bodies("/messages/move/bulk")[1]).toEqual({ from_folder: "id-Archive", to_folder: "id-Homelab", uids: [100, 101] });
    // z runs the same Undo.
    expect(runLastUndo()).toBe(true);
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(3));
  });

  it("delete and spam of the selection offer Undo too; without the server's word on where they went, none", async () => {
    api.copyuid = true;
    useUiStore.setState({ conversationView: false });
    const { unmount } = render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(toast).toHaveBeenCalledWith("2 messages moved to the trash", expect.anything()));
    unmount();

    // ! with a selection: the bar's spam, as its button.
    useUiStore.setState({ selectedMessageUids: [20] });
    const second = render(<BulkActionBar />, { wrapper: wrapper() });
    expect(runShortcutHandler("bulk", "spam")).toBe(true);
    await waitFor(() => expect(toast).toHaveBeenCalledWith("1 message marked as junk", expect.anything()));
    second.unmount();

    api.copyuid = false;
    vi.mocked(toast).mockClear();
    useUiStore.setState({ selectedMessageUids: [21] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Archive" }));
    await waitFor(() => expect(bodies("/messages/move/bulk").length).toBeGreaterThan(0));
    await waitFor(() => expect(useUiStore.getState().selectedMessageUids).toEqual([]));
    expect(toast).not.toHaveBeenCalled();
  });

  it("Undo of a spam move tells the spam filter they are not spam, then moves them back", async () => {
    api.copyuid = true;
    useUiStore.setState({ conversationView: false, selectedMessageUids: [20, 21] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    expect(runShortcutHandler("bulk", "spam")).toBe(true);
    await waitFor(() => expect(toast).toHaveBeenCalledWith("2 messages marked as junk", expect.anything()));
    expect(api.post.mock.calls.filter(([p]) => p.endsWith("/report-spam")).map(([p]) => p).sort()).toEqual([
      "/messages/id-Homelab/20/report-spam",
      "/messages/id-Homelab/21/report-spam",
    ]);
    const options = vi.mocked(toast).mock.calls.at(-1)![1] as { action: { label: string; onClick: () => void } };
    options.action.onClick();
    await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(2));
    expect(bodies("/messages/move/bulk")[1]).toEqual({ from_folder: "id-Spam", to_folder: "id-Homelab", uids: [100, 101] });
    // In the spam folder under the UIDs the move gave them.
    expect(api.post.mock.calls.filter(([p]) => p.endsWith("/report-ham")).map(([p]) => p)).toEqual([
      "/messages/id-Spam/100/report-ham",
      "/messages/id-Spam/101/report-ham",
    ]);
  });

  it("the more actions menu (Gmail's .) lists the bar's actions and runs the one picked (#156)", async () => {
    useUiStore.setState({ selectedMessageUids: [14] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    act(() => {
      runShortcutHandler("bulk", "moreActions");
    });
    const menu = screen.getByTestId("bulk-more-menu");
    expect(within(menu).getByRole("menuitem", { name: "Delete" })).toBeTruthy();
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Mark as read" }));
    await waitFor(() => expect(api.patch).toHaveBeenCalledTimes(1));
    expect(screen.queryByTestId("bulk-more-menu")).toBeNull();
  });

  it("a row selected only for a key's menu is let go when the menu closes without a pick", async () => {
    useUiStore.setState({ selectedMessageUids: [21] });
    noteImplicitSelection(21);
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Move to folder" }));
    fireEvent.keyDown(document, { key: "Escape" });
    expect(useUiStore.getState().selectedMessageUids).toEqual([]);

    // A selection made by hand stays.
    act(() => useUiStore.setState({ selectedMessageUids: [21] }));
    fireEvent.click(screen.getByRole("button", { name: "Move to folder" }));
    fireEvent.keyDown(document, { key: "Escape" });
    expect(useUiStore.getState().selectedMessageUids).toEqual([21]);
  });
});

describe("A selection over several mailboxes (All Sent, #267)", () => {
  it("archive and delete take each message to its own mailbox's folder; one without an archive keeps its mail", async () => {
    const shared = (name: string, kind: string, mailbox_id: number) => ({
      name, id: `id-${name}`, attributes: [], unread_count: 0, total_count: 0,
      shared: { mailbox_id, mailbox_name: `Box ${mailbox_id}`, kind, rights: "send" },
    });
    const extra = [
      { name: "Sent", id: "id-Sent", attributes: ["\\Sent"], unread_count: 0, total_count: 0 },
      shared("shared/team@example.com/Sent", "sent", 7),
      shared("shared/team@example.com/Archive", "archive", 7),
      shared("shared/team@example.com/Trash", "trash", 7),
      shared("shared/desk@example.com/Sent", "sent", 8),
    ];
    FOLDERS.push(...(extra as typeof FOLDERS));
    try {
      useUiStore.setState({
        activeFolder: "INBOX",
        searchActive: true,
        searchQuery: "in:all-sent",
        selectedMessageUids: ["1:Sent", "2:shared/team@example.com/Sent", "3:shared/desk@example.com/Sent"],
      });
      render(<BulkActionBar />, { wrapper: wrapper() });
      fireEvent.click(screen.getByRole("button", { name: "Archive" }));
      await waitFor(() => expect(bodies("/messages/move/bulk")).toHaveLength(2));
      expect(bodies("/messages/move/bulk")).toEqual([
        { from_folder: "id-Sent", to_folder: "id-Archive", uids: [1] },
        { from_folder: "id-shared/team@example.com/Sent", to_folder: "id-shared/team@example.com/Archive", uids: [2] },
      ]);
      // The desk has no archive: its message stays, and the toast says one was skipped.
      await waitFor(() => expect(toasts.warning).toHaveBeenCalled());
    } finally {
      FOLDERS.splice(FOLDERS.length - extra.length, extra.length);
    }
  });

  it("in All Archive, mail in a folder under an archive is archived already and stays", async () => {
    const extra = [{ name: "Archive/2023", id: "id-Archive/2023", attributes: [], unread_count: 0, total_count: 0 }];
    FOLDERS.push(...(extra as typeof FOLDERS));
    try {
      useUiStore.setState({
        activeFolder: "INBOX",
        searchActive: true,
        searchQuery: "in:all-archive",
        selectedMessageUids: ["1:Archive/2023", "2:Archive"],
      });
      render(<BulkActionBar />, { wrapper: wrapper() });
      // Nothing there would leave its folder: Archive is not offered.
      const archive = screen.queryByRole("button", { name: "Archive" });
      if (archive) fireEvent.click(archive);
      await new Promise((r) => setTimeout(r, 20));
      expect(bodies("/messages/move/bulk")).toEqual([]);
    } finally {
      FOLDERS.splice(FOLDERS.length - extra.length, extra.length);
    }
  });
});
