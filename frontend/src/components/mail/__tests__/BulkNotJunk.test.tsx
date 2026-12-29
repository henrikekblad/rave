import { describe, it, expect, vi, beforeEach } from "vitest";
import type { ReactNode } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { toast } from "sonner";
import { useUiStore } from "@/stores/useUiStore";
import { BulkActionBar } from "../BulkActionBar";
import { runLastUndo } from "@/lib/shortcuts/handlers";

// #184: "Not junk" for a selection in the spam folder, as a single message's:
// each back to its own mailbox's inbox, reported as not spam, its sender no
// longer sent to Spam; Undo moves it back and reports it as spam.

const SHARED = "shared/desk@example.com";
// role: what the server says the archive, trash and spam folder are (GET /api/folders).
const ROLES: Record<string, "archive" | "trash" | "spam"> = { Archive: "archive", Trash: "trash", Spam: "spam" };
const FOLDERS = [
  ...["INBOX", "Archive", "Trash", "Spam"].map((name) => ({ name, id: `id-${name}`, attributes: [], unread_count: 0, total_count: 0, role: ROLES[name] })),
  ...[["INBOX", "inbox"], ["Junk", "junk"]].map(([name, kind]) => ({
    name: `${SHARED}/${name}`,
    id: `id-${SHARED}/${name}`,
    attributes: [],
    unread_count: 0,
    total_count: 0,
    shared: { mailbox_id: 7, mailbox_name: "Desk", kind, rights: "send" },
  })),
];

const api = vi.hoisted(() => ({
  /** Addresses that were blocked (junk-sender answers changed: true). */
  blocked: new Set<string>(),
  post: vi.fn(async (path: string, body?: unknown): Promise<unknown> => {
    if (path === "/messages/move/bulk") {
      const { uids } = body as { uids: number[] };
      return { failed_uids: [], moved: uids.map((uid) => ({ uid, new_uid: uid + 100 })) };
    }
    if (path === "/filters/junk-sender") {
      const { address } = body as { address: string };
      return { changed: api.blocked.has(address), rule: "r" };
    }
    if (path === "/bulk-jobs") return { job_id: "j1", total: 2 };
    return {};
  }),
}));

vi.mock("sonner", async (orig) => {
  const real = await orig<typeof import("sonner")>();
  return { ...real, toast: Object.assign(vi.fn(), real.toast, { warning: vi.fn(), error: vi.fn() }) };
});
vi.mock("@/lib/api", async (orig) => ({
  ...(await orig<typeof import("@/lib/api")>()),
  apiPost: (path: string, body?: unknown) => api.post(path, body),
  apiPatch: async () => ({ failed_uids: [] }),
  apiGet: async () => ({ capabilities: [] }),
}));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: FOLDERS } }) }));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [] } }),
  useBulkAddTag: () => ({ mutate: vi.fn() }),
  useBulkRemoveTag: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/hooks/useSnooze", () => ({ useSnoozedFolder: () => "Snoozed" }));
vi.mock("@/components/mail/SnoozeMenu", () => ({ SnoozePicker: () => null, useSnoozeWithUndo: () => vi.fn(), useUnsnoozeNow: () => vi.fn() }));

const row = (folder: string, uid: number, from: string) => ({ uid, folder_name: folder, from_address: from });

function wrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  client.setQueryData(["folders"], { folders: FOLDERS });
  client.setQueryData(["messages", "Spam"], {
    pages: [{ messages: [row("Spam", 3, "News@example.com"), row("Spam", 4, "alice@example.com"), row("Spam", 5, "news@example.com")] }],
    pageParams: [1],
  });
  client.setQueryData(["search", "anything", undefined, "date_desc", undefined], {
    pages: [{ results: [row("INBOX", 9, "bob@example.com"), row(`${SHARED}/Junk`, 6, "carol@example.com")] }],
    pageParams: [0],
  });
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  }
  return Wrapper;
}

const calls = (path: string) => api.post.mock.calls.filter(([p]) => p === path).map(([, b]) => b as Record<string, unknown>);
const posted = (suffix: string) => api.post.mock.calls.map(([p]) => p).filter((p) => p.endsWith(suffix));

beforeEach(() => {
  api.post.mockClear();
  api.blocked.clear();
  vi.mocked(toast).mockClear();
  useUiStore.setState({
    activeFolder: "Spam",
    activeYear: null,
    activeSource: null,
    listFilters: [],
    activeTagId: null,
    searchActive: false,
    searchQuery: "",
    conversationView: false,
    selectedMessageUids: [3, 4, 5],
    selectAllMatchingFor: null,
    selectedMessageUid: null,
  });
});

describe("Not junk on a selection (#184)", () => {
  it("is offered in the spam folder instead of Mark as junk, and not elsewhere", () => {
    const { unmount } = render(<BulkActionBar />, { wrapper: wrapper() });
    expect(screen.getByRole("button", { name: "Not junk" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Mark as junk" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "More actions" }));
    expect(screen.getByRole("menuitem", { name: "Not junk" })).toBeTruthy();
    unmount();

    useUiStore.setState({ activeFolder: "INBOX", selectedMessageUids: [1, 2] });
    render(<BulkActionBar />, { wrapper: wrapper() });
    expect(screen.queryByRole("button", { name: "Not junk" })).toBeNull();
    expect(screen.getByRole("button", { name: "Mark as junk" })).toBeTruthy();
  });

  it("reports each as not spam, moves them to the inbox and unblocks each sender once", async () => {
    api.blocked.add("news@example.com");
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Not junk" }));
    await waitFor(() => expect(useUiStore.getState().selectedMessageUids).toEqual([]));

    expect(posted("/report-ham").sort()).toEqual(["/messages/id-Spam/3/report-ham", "/messages/id-Spam/4/report-ham", "/messages/id-Spam/5/report-ham"]);
    expect(calls("/messages/move/bulk")).toEqual([expect.objectContaining({ from_folder: "id-Spam", to_folder: "id-INBOX", uids: [3, 4, 5] })]);
    await waitFor(() => expect(calls("/filters/junk-sender")).toHaveLength(2));
    expect(calls("/filters/junk-sender")).toEqual(
      expect.arrayContaining([{ address: "news@example.com", blocked: false }, { address: "alice@example.com", blocked: false }]),
    );
    // One toast for the one sender that was blocked, one for the move.
    await waitFor(() => expect(toast).toHaveBeenCalledWith("Mail from news@example.com is no longer sent to Spam"));
    expect(toast).toHaveBeenCalledWith("3 messages moved back to the Inbox", expect.anything());
  });

  it("Undo moves them back to Spam and reports them as spam", async () => {
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Not junk" }));
    await waitFor(() => expect(calls("/messages/move/bulk")).toHaveLength(1));
    await waitFor(() => expect(toast).toHaveBeenCalledWith("3 messages moved back to the Inbox", expect.anything()));
    api.post.mockClear();
    runLastUndo();
    await waitFor(() => expect(calls("/messages/move/bulk")).toHaveLength(1));
    expect(calls("/messages/move/bulk")[0]).toEqual(expect.objectContaining({ from_folder: "id-INBOX", to_folder: "id-Spam", uids: [103, 104, 105] }));
    expect(posted("/report-spam").sort()).toEqual(["/messages/id-INBOX/103/report-spam", "/messages/id-INBOX/104/report-spam", "/messages/id-INBOX/105/report-spam"]);
  });

  it("a shared mailbox's junk goes to that mailbox's inbox; mail outside a spam folder stays", async () => {
    useUiStore.setState({
      activeFolder: "INBOX",
      searchActive: true,
      searchQuery: "anything",
      selectedMessageUids: ["9:INBOX", `6:${SHARED}/Junk`],
    });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Not junk" }));
    await waitFor(() => expect(calls("/messages/move/bulk")).toHaveLength(1));
    expect(calls("/messages/move/bulk")[0]).toEqual(
      expect.objectContaining({ from_folder: `id-${SHARED}/Junk`, to_folder: `id-${SHARED}/INBOX`, uids: [6] }),
    );
    expect(posted("/report-ham")).toEqual([`/messages/${encodeURIComponent(`id-${SHARED}/Junk`)}/6/report-ham`]);
    await waitFor(() => expect(calls("/filters/junk-sender")).toEqual([{ address: "carol@example.com", blocked: false }]));
  });

  it("all matching in the spam folder moves the whole list to the inbox", async () => {
    const selected = [3, 4, 5];
    useUiStore.setState({ selectedMessageUids: selected, selectAllMatchingFor: selected });
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Not junk" }));
    await waitFor(() => expect(calls("/bulk-jobs")).toHaveLength(1));
    expect(calls("/bulk-jobs")[0]).toEqual(expect.objectContaining({ action: "move", to: "id-INBOX" }));
  });
});
