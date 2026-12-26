import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MessageHeader, ThreadMessage } from "@/types/message";

const m = vi.hoisted(() => ({
  run: vi.fn(),
  moveTo: vi.fn(),
  notSpam: vi.fn(),
  snooze: vi.fn(),
  unsnooze: vi.fn(),
  addTag: vi.fn(),
  removeTag: vi.fn(),
  confirm: vi.fn(),
  reply: vi.fn(),
  forward: vi.fn(),
  ensureMessage: vi.fn(),
  ensureReplyDraft: vi.fn(),
  toastError: vi.fn(),
  moveToTab: vi.fn(),
  tabs: [] as string[],
  folders: [] as { name: string; attributes: string[]; shared?: { mailbox_id: number; rights: string; kind?: string } | null }[],
}));

vi.mock("@/hooks/useSwipeActions", () => ({
  useSwipeActions: () => ({
    folders: { archive: "Archive", trash: "Trash", spam: "Spam", snoozed: "Snoozed" },
    foldersOf: () => ({ archive: "Archive", trash: "Trash", spam: "Spam", snoozed: "Snoozed" }),
    run: m.run,
    moveTo: m.moveTo,
    notSpam: m.notSpam,
  }),
  conversationUids: (row: MessageHeader, detail: { thread?: { uid: number; folder_name: string }[] } | null) => [
    row.uid,
    ...(detail?.thread ?? []).filter((t) => t.folder_name === row.folder_name && t.uid !== row.uid).map((t) => t.uid),
  ],
}));
vi.mock("@/hooks/useInboxTabs", () => ({ useShownTabs: () => m.tabs, useMoveToTab: () => m.moveToTab }));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: m.folders } }) }));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [{ id: "t1", name: "Receipts", color: "#0a0" }, { id: "t2", name: "Travel", color: "#00a" }] } }),
  useMessageTags: () => ({ data: { tags: [{ id: "t2" }] } }),
  useAddTagToMessage: () => ({ mutate: m.addTag }),
  useRemoveTagFromMessage: () => ({ mutate: m.removeTag }),
}));
vi.mock("../SnoozeMenu", () => ({
  SnoozePicker: ({ onPick }: { onPick: (at: Date) => void }) => (
    <button type="button" onClick={() => onPick(new Date("2030-01-01T08:00:00Z"))}>
      Tomorrow
    </button>
  ),
  useSnoozeWithUndo: () => m.snooze,
  useUnsnoozeNow: () => m.unsnooze,
}));
vi.mock("@tanstack/react-query", async (orig) => ({
  ...(await orig<typeof import("@tanstack/react-query")>()),
  useQueryClient: () => ({}),
}));
vi.mock("@/hooks/useMessages", () => ({ ensureMessage: m.ensureMessage }));
vi.mock("@/hooks/useCompose", () => ({ ensureReplyDraft: m.ensureReplyDraft }));
vi.mock("@/hooks/useReplyActions", () => ({ useReplyActions: () => ({ reply: m.reply, forward: m.forward }) }));
vi.mock("sonner", () => ({ toast: { error: m.toastError } }));
vi.mock("@/components/shared/ConfirmDialog", () => ({ confirmDialog: m.confirm }));
vi.mock("../FolderTree", () => ({
  formatFolderName: (name: string) => (name === "INBOX" ? "Inbox" : name),
  isDraftsFolder: (name: string) => name === "Drafts",
}));

import { MessageRowMenu, threadMessageAsRow, type RowMenuTarget } from "../MessageRowMenu";
import { useUiStore } from "@/stores/useUiStore";

function header(over: Partial<MessageHeader> = {}): MessageHeader {
  return {
    uid: 10,
    folder_id: "f" as MessageHeader["folder_id"],
    folder_name: "INBOX",
    subject: "Quarterly report",
    from_address: "alice@example.com",
    from_name: "Alice",
    to_addresses: "",
    date: "2026-12-01T10:00:00Z",
    flags: "\\Seen",
    size: 1,
    has_attachments: false,
    snippet: "",
    reaction: null,
    tags: [],
    thread_count: 3,
    unread_count: 0,
    fetched_from: null,
    ...over,
  };
}

function open(over: Partial<RowMenuTarget> = {}, sheet = false) {
  const onClose = vi.fn();
  const onSelect = vi.fn();
  const target: RowMenuTarget = { message: header(), single: false, at: { x: 40, y: 50 }, returnFocus: null, ...over };
  const utils = render(<MessageRowMenu target={target} sheet={sheet} onClose={onClose} onSelect={onSelect} />);
  return { ...utils, onClose, onSelect, target };
}

const items = () => screen.getAllByRole("menuitem").map((b) => b.dataset.testid?.replace("row-menu-", ""));

describe("MessageRowMenu", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    m.folders = ["INBOX", "Archive", "Trash", "Spam", "Snoozed", "Work"].map((name) => ({ name, attributes: [] }));
    m.folders.push({ name: "Shared/team/INBOX", attributes: [], shared: { mailbox_id: 1, rights: "read", kind: "inbox" } });
    m.confirm.mockResolvedValue(true);
    m.tabs = [];
  });
  afterEach(() => vi.useRealTimers());

  it("lists the actions for a row in the inbox, as a menu at the pointer", () => {
    open();
    expect(screen.getByTestId("row-menu").style.left).toBe("40px");
    expect(screen.getByRole("menu", { name: "Actions for “Quarterly report”" })).toBeTruthy();
    expect(items()).toEqual(["reply", "replyAll", "forward", "archive", "delete", "move", "tag", "snooze", "unread", "star", "spam", "select"]);
  });

  it("hides what does not apply: archive in Archive, spam in Spam (Not spam there)", () => {
    const { unmount } = open({ message: header({ folder_name: "Archive" }) });
    expect(items()).not.toContain("archive");
    unmount();
    open({ message: header({ folder_name: "Spam" }) });
    expect(items()).toContain("notSpam");
    expect(items()).not.toContain("spam");
    fireEvent.click(screen.getByTestId("row-menu-notSpam"));
    expect(m.notSpam).toHaveBeenCalledWith(expect.objectContaining({ folder_name: "Spam", uid: 10 }));
  });

  it("offers only read/unread and Select in a read-only shared folder", () => {
    open({ message: header({ folder_name: "Shared/team/INBOX" }) });
    expect(items()).toEqual(["reply", "replyAll", "forward", "unread", "select"]);
  });

  it("runs an action on the row and closes", () => {
    const { onClose } = open();
    fireEvent.click(screen.getByTestId("row-menu-archive"));
    expect(m.run).toHaveBeenCalledWith("archive", expect.objectContaining({ uid: 10, thread_count: 3 }));
    expect(onClose).toHaveBeenCalled();
  });

  it("Reply, Reply all and Forward load the row's message and open the composer (#171)", async () => {
    const detail = { uid: 10, subject: "Quarterly report", raw_headers: "Message-ID: <q4@example.com>\r\nSubject: x" };
    const draft = { uuid: "d1", imap_uid: 3, draft_folder_id: "f2" };
    m.ensureMessage.mockResolvedValue(detail);
    m.ensureReplyDraft.mockResolvedValue(draft);

    let utils = open();
    await act(async () => {
      fireEvent.click(screen.getByTestId("row-menu-reply"));
    });
    expect(utils.onClose).toHaveBeenCalled();
    expect(m.ensureMessage).toHaveBeenCalledWith(expect.anything(), "INBOX", 10);
    expect(m.ensureReplyDraft).toHaveBeenCalledWith(expect.anything(), "<q4@example.com>");
    expect(m.reply).toHaveBeenLastCalledWith(detail, { all: false, existing: draft });
    utils.unmount();

    utils = open();
    await act(async () => {
      fireEvent.click(screen.getByTestId("row-menu-replyAll"));
    });
    expect(m.reply).toHaveBeenLastCalledWith(detail, { all: true, existing: draft });
    utils.unmount();

    open();
    await act(async () => {
      fireEvent.click(screen.getByTestId("row-menu-forward"));
    });
    expect(m.forward).toHaveBeenCalledWith(detail);
    expect(m.reply).toHaveBeenCalledTimes(2);
  });

  it("says so when the message cannot be loaded to reply", async () => {
    m.ensureMessage.mockRejectedValue(new Error("not found"));
    open();
    await act(async () => {
      fireEvent.click(screen.getByTestId("row-menu-reply"));
    });
    expect(m.reply).not.toHaveBeenCalled();
    expect(m.toastError).toHaveBeenCalledWith("Could not open the message: not found");
  });

  it("offers no Reply or Forward on a draft", () => {
    open({ message: header({ folder_name: "Drafts" }) });
    expect(items()).not.toContain("reply");
    expect(items()).not.toContain("forward");
  });

  it("Mark as unread and Unstar go through the swipe's toggles", () => {
    const { unmount } = open();
    fireEvent.click(screen.getByTestId("row-menu-unread"));
    expect(m.run).toHaveBeenLastCalledWith("read", expect.anything());
    unmount();
    open({ message: header({ flags: "\\Seen \\Flagged" }) });
    fireEvent.click(screen.getByTestId("row-menu-unstar"));
    expect(m.run).toHaveBeenLastCalledWith("star", expect.anything());
  });

  it("asks before deleting for good in Trash", async () => {
    open({ message: header({ folder_name: "Trash" }) });
    expect(screen.getByTestId("row-menu-delete").textContent).toBe("Delete for good");
    await act(async () => {
      fireEvent.click(screen.getByTestId("row-menu-delete"));
    });
    expect(m.confirm).toHaveBeenCalled();
    expect(m.run).toHaveBeenCalledWith("delete", expect.objectContaining({ folder_name: "Trash" }));
  });

  it("Select hands the row to the list (selection mode with it selected)", () => {
    const { onSelect, onClose } = open();
    fireEvent.click(screen.getByTestId("row-menu-select"));
    expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({ uid: 10 }));
    expect(onClose).toHaveBeenCalled();
  });

  it("Move to lists the other folders it can go to and moves there", () => {
    const { onClose } = open();
    fireEvent.click(screen.getByTestId("row-menu-move"));
    const names = screen.getAllByRole("menuitem").map((b) => b.textContent);
    expect(names).toContain("Work");
    expect(names).not.toContain("Inbox");
    expect(names).not.toContain("Shared/team/INBOX");
    fireEvent.click(screen.getByRole("menuitem", { name: "Work" }));
    expect(m.moveTo).toHaveBeenCalledWith(expect.objectContaining({ uid: 10 }), "Work");
    expect(onClose).toHaveBeenCalled();
  });

  it("Move to tab takes a conversation's messages in the folder; a line of it just its own", async () => {
    m.tabs = ["primary", "promotions"];
    useUiStore.setState({ activeFolder: "INBOX", searchActive: false, activeTagId: null });
    m.ensureMessage.mockResolvedValue({
      uid: 10,
      thread: [
        { uid: 10, folder_name: "INBOX" },
        { uid: 11, folder_name: "INBOX" },
        { uid: 4, folder_name: "Sent" },
      ],
    });
    const { unmount } = open();
    fireEvent.click(screen.getByTestId("row-menu-inboxTab"));
    fireEvent.click(screen.getByTestId("row-menu-tab-promotions"));
    await vi.waitFor(() => expect(m.moveToTab).toHaveBeenCalledWith({ folder: "INBOX", uids: [10, 11], tab: "promotions" }));
    unmount();

    m.moveToTab.mockClear();
    open({ message: header({ uid: 11, thread_count: 1 }), single: true });
    fireEvent.click(screen.getByTestId("row-menu-inboxTab"));
    fireEvent.click(screen.getByTestId("row-menu-tab-promotions"));
    await vi.waitFor(() => expect(m.moveToTab).toHaveBeenCalledWith({ folder: "INBOX", uids: [11], tab: "promotions" }));
  });

  it("Tags toggles the row's own message's tags and stays open", () => {
    const { onClose } = open();
    fireEvent.click(screen.getByTestId("row-menu-tag"));
    const travel = screen.getByRole("menuitemcheckbox", { name: "Travel" });
    expect(travel.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(travel);
    expect(m.removeTag).toHaveBeenCalledWith({ tagId: "t2", messageUid: 10, messageFolder: "INBOX" });
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Receipts" }));
    expect(m.addTag).toHaveBeenCalledWith({ tagId: "t1", messageUid: 10, messageFolder: "INBOX" });
    expect(onClose).not.toHaveBeenCalled();
  });

  it("Snooze picks a time and snoozes; Back returns to the actions", () => {
    open();
    fireEvent.click(screen.getByTestId("row-menu-snooze"));
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(items()).toContain("snooze");
    fireEvent.click(screen.getByTestId("row-menu-snooze"));
    fireEvent.click(screen.getByRole("button", { name: "Tomorrow" }));
    expect(m.snooze).toHaveBeenCalledWith("INBOX", [10], new Date("2030-01-01T08:00:00Z"));
  });

  it("a line of a conversation acts on that message alone, without Select", () => {
    const line = {
      uid: 7,
      folder_id: "f",
      folder_name: "INBOX",
      message_id: null,
      in_reply_to: null,
      subject: "Re: Quarterly report",
      from_address: "bob@example.com",
      from_name: "Bob",
      to_addresses: "",
      cc_addresses: "",
      date: "2026-12-02T10:00:00Z",
      flags: "",
      size: 1,
      has_attachments: false,
      snippet: "",
    } as unknown as ThreadMessage;
    open({ message: threadMessageAsRow(line), single: true });
    expect(items()).not.toContain("select");
    expect(items()).toContain("read");
    fireEvent.click(screen.getByTestId("row-menu-read"));
    expect(m.run).toHaveBeenCalledWith("read", expect.objectContaining({ uid: 7, thread_count: 1, unread_count: 1 }));
  });

  it("Escape closes and gives the focus back to the row", () => {
    const row = document.createElement("div");
    row.tabIndex = 0;
    document.body.appendChild(row);
    const { onClose } = open({ returnFocus: row });
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalled();
    expect(document.activeElement).toBe(row);
    row.remove();
  });

  it("is a sheet from the bottom on a phone", () => {
    open({}, true);
    expect(screen.getByTestId("row-menu-sheet")).toBeTruthy();
    expect(screen.getByText("Alice")).toBeTruthy();
    expect(items()).toContain("archive");
  });
});
