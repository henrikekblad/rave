import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MessageDetail, MessageHeader } from "@/types/message";

const m = vi.hoisted(() => ({
  setFlags: vi.fn(),
  move: vi.fn(),
  remove: vi.fn(),
  spam: vi.fn(),
  ham: vi.fn(),
  ensureMessage: vi.fn(),
  folders: [] as { name: string; attributes: string[]; shared?: { mailbox_id: number; kind?: string }; server_shared?: { root: string; kind?: string }; role?: "archive" | "trash" | "spam" }[],
  toast: Object.assign(vi.fn(), { error: vi.fn() }),
  confirm: vi.fn(),
}));

vi.mock("@tanstack/react-query", () => ({ useQueryClient: () => ({}) }));
vi.mock("sonner", () => ({ toast: m.toast }));
vi.mock("@/hooks/useMessages", () => ({
  ensureMessage: m.ensureMessage,
  useUpdateFlags: () => ({ mutate: m.setFlags }),
  useMoveMessage: () => ({ mutateAsync: m.move }),
  useDeleteMessage: () => ({ mutate: m.remove }),
}));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: m.folders } }) }));
vi.mock("@/hooks/useSpamReport", () => ({
  useReportSpam: () => ({ mutate: m.spam }),
  useReportHam: () => ({ mutate: m.ham }),
}));
vi.mock("@/hooks/useSnooze", () => ({ useSnoozedFolder: () => "Snoozed" }));
vi.mock("@/components/shared/ConfirmDialog", () => ({ confirmDialog: m.confirm }));

import { conversationUids, unreadConversationUids, useSwipeActions } from "../useSwipeActions";
import { useUiStore } from "@/stores/useUiStore";

function row(over: Partial<MessageHeader> = {}): MessageHeader {
  return {
    uid: 10,
    folder_id: "f" as MessageHeader["folder_id"],
    folder_name: "INBOX",
    subject: "Hi",
    from_address: "a@x",
    from_name: "A",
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
    ...over,
  };
}

function thread(...items: [number, string, string][]): MessageDetail {
  return {
    thread: items.map(([uid, folder_name, flags]) => ({ uid, folder_name, flags })),
  } as unknown as MessageDetail;
}

// role: what the server says the archive, trash and spam folder are (GET /api/folders).
const ROLES: Record<string, "archive" | "trash" | "spam"> = { Archive: "archive", Trash: "trash", Spam: "spam" };
const folderList = (...names: string[]) => names.map((name) => ({ name, attributes: [], role: ROLES[name] }));

describe("conversation helpers", () => {
  it("takes the row's folder only, row first, without duplicates", () => {
    const detail = thread([8, "INBOX", "\\Seen"], [10, "INBOX", ""], [3, "Sent", "\\Seen"], [9, "INBOX", ""]);
    expect(conversationUids(row(), detail)).toEqual([10, 8, 9]);
    expect(conversationUids(row(), null)).toEqual([10]);
  });

  it("finds the unread messages of the conversation", () => {
    const detail = thread([8, "INBOX", "\\Seen"], [9, "INBOX", ""], [10, "INBOX", "\\Seen"]);
    expect(unreadConversationUids(row({ flags: "\\Seen" }), detail)).toEqual([9]);
    expect(unreadConversationUids(row(), detail)).toEqual([10, 9]);
    expect(unreadConversationUids(row({ flags: "\\Seen" }), null)).toEqual([10]);
  });
});

describe("useSwipeActions", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    m.folders = folderList("INBOX", "Archive", "Trash", "Spam");
    m.move.mockImplementation(async ({ uid }: { uid: number }) => ({ status: "ok", new_uid: uid + 100 }));
  });

  async function run(action: Parameters<ReturnType<typeof useSwipeActions>["run"]>[0], r: MessageHeader) {
    const { result } = renderHook(() => useSwipeActions());
    await act(() => result.current.run(action, r));
    return result.current;
  }

  it("resolves the account's special folders", () => {
    m.folders = [{ name: "INBOX", attributes: [] }, { name: "Skräp", attributes: ["\\Junk"], role: "spam" }];
    const { result } = renderHook(() => useSwipeActions());
    expect(result.current.folders).toEqual({ archive: null, trash: null, spam: "Skräp", snoozed: "Snoozed" });
  });

  it("read on an unread conversation marks all its unread messages read", async () => {
    m.ensureMessage.mockResolvedValue(thread([10, "INBOX", ""], [7, "INBOX", ""], [6, "INBOX", "\\Seen"]));
    await run("read", row({ thread_count: 3, unread_count: 2 }));
    expect(m.setFlags.mock.calls.map((c) => [c[0].uid, c[0].add])).toEqual([[10, true], [7, true]]);
  });

  it("read on a read row marks it unread", async () => {
    await run("read", row({ flags: "\\Seen", unread_count: 0 }));
    expect(m.ensureMessage).not.toHaveBeenCalled();
    expect(m.setFlags).toHaveBeenCalledWith({ folder: "INBOX", uid: 10, flags: ["\\Seen"], add: false });
  });

  it("star toggles the row's star", async () => {
    await run("star", row({ flags: "\\Seen,\\Flagged" }));
    expect(m.setFlags).toHaveBeenCalledWith({ folder: "INBOX", uid: 10, flags: ["\\Flagged"], add: false });
  });

  it("archive moves the whole conversation and Undo moves it back", async () => {
    m.ensureMessage.mockResolvedValue(thread([10, "INBOX", ""], [7, "INBOX", ""], [3, "Sent", ""]));
    await run("archive", row({ thread_count: 3 }));
    expect(m.move.mock.calls.map((c) => c[0])).toEqual([
      { fromFolder: "INBOX", toFolder: "Archive", uid: 10 },
      { fromFolder: "INBOX", toFolder: "Archive", uid: 7 },
    ]);
    expect(m.toast).toHaveBeenCalledWith("Archived", expect.objectContaining({ action: expect.any(Object) }));
    const undo = m.toast.mock.calls[0][1].action.onClick;
    m.move.mockClear();
    undo();
    expect(m.move.mock.calls.map((c) => c[0])).toEqual([
      { fromFolder: "Archive", toFolder: "INBOX", uid: 110 },
      { fromFolder: "Archive", toFolder: "INBOX", uid: 107 },
    ]);
  });

  it("delete moves to Trash, and deletes for good in Trash", async () => {
    await run("delete", row());
    expect(m.move).toHaveBeenCalledWith({ fromFolder: "INBOX", toFolder: "Trash", uid: 10 });
    expect(m.toast).toHaveBeenCalledWith("Moved to trash", expect.anything());

    await run("delete", row({ folder_name: "Trash", uid: 4 }));
    expect(m.remove).toHaveBeenCalledWith({ folder: "Trash", uid: 4 }, expect.anything());
    expect(m.confirm).not.toHaveBeenCalled();
  });

  it("delete without a trash asks first, also in a server-shared group without one", async () => {
    const group = "Shared Folders/sales@example.com";
    m.folders = [...folderList("INBOX", "Trash"), { name: `${group}/INBOX`, attributes: [], server_shared: { root: group, kind: "inbox" } }];
    m.confirm.mockResolvedValue(false);
    await run("delete", row({ folder_name: `${group}/INBOX`, uid: 4 }));
    expect(m.confirm).toHaveBeenCalledWith(expect.objectContaining({ destructive: true }));
    expect(m.move).not.toHaveBeenCalled();
    expect(m.remove).not.toHaveBeenCalled();

    m.confirm.mockResolvedValue(true);
    await run("delete", row({ folder_name: `${group}/INBOX`, uid: 4 }));
    expect(m.remove).toHaveBeenCalledWith({ folder: `${group}/INBOX`, uid: 4 }, expect.anything());
    expect(m.move).not.toHaveBeenCalled();
  });

  it("not junk in a group's Junk Mail goes back to the group's Inbox", async () => {
    const group = "Shared Folders/family@example.com";
    const inTree = (leaf: string, kind: string) => ({ name: `${group}/${leaf}`, attributes: [], server_shared: { root: group, kind } });
    m.folders = [...folderList("INBOX", "Trash", "Spam"), inTree("INBOX", "inbox"), inTree("Junk Mail", "junk")];
    const { result } = renderHook(() => useSwipeActions());
    await act(() => result.current.notSpam(row({ folder_name: `${group}/Junk Mail`, uid: 3 })));
    expect(m.move).toHaveBeenCalledWith({ fromFolder: `${group}/Junk Mail`, toFolder: `${group}/INBOX`, uid: 3 });
  });

  it("spam reports and moves; Undo reports ham and moves back", async () => {
    await run("spam", row());
    expect(m.spam).toHaveBeenCalledWith({ folder: "INBOX", uid: 10 });
    expect(m.move).toHaveBeenCalledWith({ fromFolder: "INBOX", toFolder: "Spam", uid: 10 });
    m.toast.mock.calls[0][1].action.onClick();
    expect(m.ham).toHaveBeenCalledWith({ folder: "Spam", uid: 110 });
    expect(m.move).toHaveBeenLastCalledWith({ fromFolder: "Spam", toFolder: "INBOX", uid: 110 });
  });

  it("a row of another mailbox than the open folder's uses that mailbox's own folders (All Sent, a search)", async () => {
    const shared = (name: string, kind?: string) => ({ name, attributes: [], shared: { mailbox_id: 7, kind } });
    m.folders = [...folderList("INBOX", "Archive", "Trash", "Spam"), shared("shared/team@example.com/Sent", "sent"), shared("shared/team@example.com/Trash", "trash")];
    useUiStore.setState({ activeFolder: "INBOX" });
    const team = row({ folder_name: "shared/team@example.com/Sent", uid: 5 });
    await run("delete", team);
    expect(m.move).toHaveBeenCalledWith({ fromFolder: "shared/team@example.com/Sent", toFolder: "shared/team@example.com/Trash", uid: 5 });
    // The team has no archive: nothing goes to the user's own.
    m.move.mockClear();
    await run("archive", team);
    expect(m.move).not.toHaveBeenCalled();
    // And the other way round: the user's own row while the team's folder is open.
    useUiStore.setState({ activeFolder: "shared/team@example.com/Sent" });
    await run("archive", row({ folder_name: "Sent", uid: 6 }));
    expect(m.move).toHaveBeenCalledWith({ fromFolder: "Sent", toFolder: "Archive", uid: 6 });
    const { result } = renderHook(() => useSwipeActions());
    expect(result.current.foldersOf("shared/team@example.com/Sent").trash).toBe("shared/team@example.com/Trash");
    useUiStore.setState({ activeFolder: "INBOX" });
  });

  it("a failed move says so", async () => {
    m.move.mockRejectedValue(new Error("offline"));
    await run("archive", row());
    expect(m.toast.error).toHaveBeenCalledWith("Failed: offline");
    expect(m.toast).not.toHaveBeenCalled();
  });
});

describe("archiving the open message (toolbar)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    m.move.mockResolvedValue({ new_uid: 99 });
  });

  it("moves the conversation in this folder to the server's archive folder, as the server names it", async () => {
    m.folders = [{ name: "INBOX", attributes: [] }, { name: "Arkiv", attributes: ["\\Archive"], role: "archive" }];
    const { result } = renderHook(() => useSwipeActions());
    const detail = { ...thread([10, "INBOX", ""], [11, "INBOX", ""], [12, "Sent", ""]), uid: 10 } as unknown as MessageDetail;
    await act(() => result.current.archiveOpen(detail, "INBOX"));
    expect(m.move.mock.calls.map((c) => c[0])).toEqual([
      { fromFolder: "INBOX", toFolder: "Arkiv", uid: 10 },
      { fromFolder: "INBOX", toFolder: "Arkiv", uid: 11 },
    ]);
  });

  it("says so when the server has no archive folder", async () => {
    m.folders = folderList("INBOX", "Sent");
    const { result } = renderHook(() => useSwipeActions());
    await act(() => result.current.archiveOpen({ uid: 10, thread: [] } as unknown as MessageDetail, "INBOX"));
    expect(m.move).not.toHaveBeenCalled();
    expect(m.toast.error).toHaveBeenCalled();
  });
});

describe("the row menu's Move to and Not spam (#160)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    m.folders = folderList("INBOX", "Archive", "Trash", "Spam", "Work");
    m.move.mockImplementation(async ({ uid }: { uid: number }) => ({ status: "ok", new_uid: uid + 100 }));
  });

  it("moves the conversation in its folder, with Undo", async () => {
    m.ensureMessage.mockResolvedValue(thread([10, "INBOX", ""], [7, "INBOX", ""], [3, "Sent", ""]));
    const { result } = renderHook(() => useSwipeActions());
    await act(() => result.current.moveTo(row({ thread_count: 3 }), "Work"));
    expect(m.move.mock.calls.map((c) => c[0])).toEqual([
      { fromFolder: "INBOX", toFolder: "Work", uid: 10 },
      { fromFolder: "INBOX", toFolder: "Work", uid: 7 },
    ]);
    expect(m.toast).toHaveBeenCalledWith("Moved to Work", expect.objectContaining({ action: expect.any(Object) }));
  });

  it("a one-message row (a line of a conversation) moves that message alone", async () => {
    const { result } = renderHook(() => useSwipeActions());
    await act(() => result.current.moveTo(row({ uid: 7, thread_count: 1 }), "Work"));
    expect(m.ensureMessage).not.toHaveBeenCalled();
    expect(m.move.mock.calls.map((c) => c[0])).toEqual([{ fromFolder: "INBOX", toFolder: "Work", uid: 7 }]);
  });

  it("Not spam reports ham and moves to the inbox; Undo reports spam again", async () => {
    const { result } = renderHook(() => useSwipeActions());
    await act(() => result.current.notSpam(row({ folder_name: "Spam", uid: 5 })));
    expect(m.ham).toHaveBeenCalledWith({ folder: "Spam", uid: 5 });
    expect(m.move).toHaveBeenCalledWith({ fromFolder: "Spam", toFolder: "INBOX", uid: 5 });
    m.toast.mock.calls[0][1].action.onClick();
    expect(m.spam).toHaveBeenCalledWith({ folder: "INBOX", uid: 105 });
    expect(m.move).toHaveBeenLastCalledWith({ fromFolder: "INBOX", toFolder: "Spam", uid: 105 });
  });
});
