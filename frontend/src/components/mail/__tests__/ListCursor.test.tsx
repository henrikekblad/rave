import { act, render } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useUiStore } from "@/stores/useUiStore";
import { selectsAllMatching } from "@/lib/messageSelection";

// The list's keyboard cursor (#156): drawn over the row, so it shows on
// unread, read, starred and selected rows in every layout; and a list just
// entered (page load, another folder, g i) puts it on its first row, as Gmail
// does, unless the folder opened its newest message in the reading pane.

const { mockUseMessages } = vi.hoisted(() => ({ mockUseMessages: vi.fn() }));

vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count, estimateSize }: { count: number; estimateSize: () => number }) => {
    const size = estimateSize();
    return {
      getVirtualItems: () => Array.from({ length: count }, (_, index) => ({ index, start: index * size, size })),
      getTotalSize: () => count * size,
    };
  },
}));

vi.mock("@/hooks/useMessages", () => ({
  useMessages: mockUseMessages,
  usePrefetchMessage: () => () => {},
  useMessage: () => ({ data: null, isPending: false }),
  useMessageByMessageId: () => ({ data: undefined, isPending: false }),
  useUpdateFlags: () => ({ mutate: vi.fn() }),
  useRefreshFolder: () => vi.fn(),
}));
vi.mock("@/hooks/useSearch", () => ({ useSearch: () => ({ data: undefined }) }));
vi.mock("@/hooks/useReplyToOpenMessage", () => ({ useReplyToOpenMessage: () => null }));
vi.mock("@/hooks/useLayoutPrefs", () => ({
  useLayoutPrefs: () => ({ setReadingPane: vi.fn(), setConversationView: vi.fn(), setMarkReadDelay: vi.fn() }),
}));
vi.mock("@/hooks/useShownQuickFilters", () => ({ useShownQuickFilters: () => [] }));
vi.mock("@/hooks/useFolderSources", () => ({
  useListScope: () => ({ year: null, source: null, filters: [] }),
  useListTitle: () => "Inbox",
  useFolderSources: () => ({ data: undefined }),
}));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [] } }),
  useTagMessages: () => ({ data: { messages: [], total_count: 0 }, isLoading: false, isFetching: false, isError: false, refetch: vi.fn() }),
  useRemoveTagFromMessage: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/hooks/useCompose", () => ({
  useGetDraftAttachments: () => ({ data: null, isPending: false }),
  useOutboxList: () => ({ data: { entries: [] } }),
}));
vi.mock("@/hooks/useSwipeActions", () => ({
  useRowSwipe: () => ({ swipe: undefined, snoozeTarget: null, closeSnooze: () => {}, pickSnooze: () => {} }),
}));
vi.mock("@/hooks/useSnooze", () => ({
  DEFAULT_SNOOZED_FOLDER: "Snoozed",
  useSnoozedFolder: () => "Snoozed",
  useSnoozeTimes: () => new Map(),
}));
vi.mock("../BulkActionBar", () => ({ BulkActionBar: () => null }));
vi.mock("@/hooks/useSavedSearches", () => ({
  useSavedSearches: () => ({ data: [] }),
  useSaveSearch: () => ({ mutate: vi.fn() }),
  useDeleteSavedSearch: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/hooks/useAutocomplete", () => ({ useAutocomplete: () => ({ results: [], isLoading: false, error: null }) }));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: [{ name: "INBOX", attributes: [] }] } }) }));
vi.mock("@/hooks/useRecentSearches", () => ({
  useRecentSearches: () => ({ data: [] }),
  useRememberSearch: () => vi.fn(),
  useForgetSearch: () => vi.fn(),
}));
vi.mock("@tanstack/react-query", () => ({
  useQuery: () => ({ data: undefined }),
  useQueryClient: () => ({ invalidateQueries: vi.fn() }),
}));

// Expanded conversations' messages (none loaded here).
vi.mock("@/hooks/useConversationThreads", () => ({ useConversationThreads: () => new Map() }));
import { MessageList } from "../MessageList";
import { ConversationSubRow } from "../ConversationSubRow";
import { useKeyboardShortcuts } from "@/hooks/useKeyboardShortcuts";

function message(uid: number, flags: string[] = ["\\Seen"]) {
  return {
    uid,
    folder_id: "inbox-token",
    folder_name: "INBOX",
    subject: `Subject ${uid}`,
    from_address: "sender@example.com",
    from_name: `Sender ${uid}`,
    to_addresses: '[{"name":null,"address":"receiver@example.com"}]',
    date: "2026-03-14T00:00:00Z",
    flags: flags.join(","),
    size: 1024,
    has_attachments: false,
    snippet: "Snippet",
    reaction: null,
    tags: [],
    thread_count: 1,
    unread_count: flags.includes("\\Seen") ? 0 : 1,
    fetched_from: null,
  };
}

/** 10 unread, 9 read, 8 starred and unread, 7 starred and read. */
const MESSAGES = [message(10, []), message(9), message(8, ["\\Flagged"]), message(7, ["\\Seen", "\\Flagged"])];

function setMessages(messages: ReturnType<typeof message>[], placeholder = false) {
  mockUseMessages.mockReturnValue({
    data: { pages: [{ messages, total_count: messages.length, syncing: false }] },
    isPending: false,
    isLoading: false,
    isFetching: false,
    isError: false,
    isPlaceholderData: placeholder,
    refetch: vi.fn(),
    fetchNextPage: vi.fn(),
    hasNextPage: false,
    isFetchingNextPage: false,
  });
}

function Mail() {
  useKeyboardShortcuts();
  return <MessageList />;
}

const rowOf = (uid: number) => document.querySelector(`[data-row-uid="${uid}"]`) as HTMLElement;
const cursorRows = () =>
  Array.from(document.querySelectorAll<HTMLElement>(".list-cursor")).map((el) => el.dataset.rowUid);
const pressKey = (key: string) =>
  act(() => {
    document.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  });

beforeEach(() => {
  vi.useFakeTimers();
  setMessages(MESSAGES);
  useUiStore.setState({
    viewMode: "mail",
    shortcutPreset: "gmail",
    activeFolder: "INBOX",
    activeTagId: null,
    readingPane: "off",
    density: "comfortable",
    listAvatarsWide: false,
    effectiveAnimationMode: "off",
    selectedMessageUid: null,
    listCursorUid: null,
    listCursorToFirst: false,
    selectedMessageUids: [],
    selectAllMatchingFor: null,
    activeTab: null,
    bulkSelectMode: false,
    searchActive: false,
    searchQuery: "",
    shortcutsOpen: false,
    commandPaletteOpen: false,
  });
});

describe("the cursor is drawn over its row", () => {
  it("on unread, read, starred and selected rows, in comfortable and compact rows, with and without circles", () => {
    for (const density of ["comfortable", "compact"] as const) {
      for (const circles of [false, true]) {
        for (const uid of [10, 9, 8, 7]) {
          for (const selected of [false, true]) {
            act(() =>
              useUiStore.setState({
                density,
                listAvatarsWide: circles,
                listCursorUid: uid,
                selectedMessageUids: selected ? [uid] : [],
              }),
            );
            const { unmount } = render(<Mail />);
            const what = `${density} circles=${circles} uid=${uid} selected=${selected}`;
            // The frame is on the row's wrapper, over the row and its own background.
            expect(cursorRows(), what).toEqual([String(uid)]);
            expect(rowOf(uid).getAttribute("data-row-cursor"), what).toBe("true");
            // Not the old ring, which lay under the row's background.
            expect(rowOf(uid).className, what).not.toContain("ring-");
            unmount();
          }
        }
      }
    }
  });

  it("not while a message is open: the open row has its own highlight", () => {
    useUiStore.setState({ selectedMessageUid: 9 });
    render(<Mail />);
    expect(cursorRows()).toEqual([]);
  });

  it("a line of an expanded conversation shows it too", () => {
    const line = { ...message(5), message_id: "<m5@example.com>", in_reply_to: null, cc_addresses: "" };
    render(
      <ConversationSubRow
        message={line}
        activeFolder="INBOX"
        isSelected={false}
        isCursor
        density="comfortable"
        mobile={false}
        onOpen={() => {}}
      />,
    );
    const row = document.querySelector('[data-testid="conversation-sub-row"]') as HTMLElement;
    expect(row.classList.contains("list-cursor")).toBe(true);
    expect(row.className).not.toContain("ring-");
  });

  it("is an overlay in the accent colour, above the row's background (app/globals.css)", () => {
    const css = readFileSync(join(process.cwd(), "src/app/globals.css"), "utf8");
    const rule = css.slice(css.indexOf(".list-cursor::after"), css.indexOf("}", css.indexOf(".list-cursor::after")));
    expect(rule).toContain("position: absolute");
    expect(rule).toContain("inset: 0");
    expect(rule).toContain("z-index: 1");
    expect(rule).toContain("pointer-events: none");
    expect(rule).toMatch(/box-shadow:\s*inset 4px 0 0 var\(--list-cursor\),\s*inset 0 0 0 2px var\(--list-cursor\)/);
  });
});

describe("a list just entered puts the cursor on its first row", () => {
  it("on page load, so x selects the first row at once", () => {
    useUiStore.setState({ listCursorToFirst: true });
    render(<Mail />);
    expect(useUiStore.getState().listCursorUid).toBe(10);
    expect(cursorRows()).toEqual(["10"]);
    expect(useUiStore.getState().listCursorToFirst).toBe(false);
    pressKey("x");
    expect(useUiStore.getState().selectedMessageUids).toHaveLength(1);
    // j goes on to the second row.
    pressKey("j");
    expect(useUiStore.getState().listCursorUid).toBe(9);
  });

  it("after g i, also in the folder already open, with the cursor further down", () => {
    useUiStore.setState({ listCursorUid: 8 });
    render(<Mail />);
    pressKey("g");
    pressKey("i");
    expect(useUiStore.getState().activeFolder).toBe("INBOX");
    expect(useUiStore.getState().listCursorUid).toBe(10);
    expect(useUiStore.getState().selectedMessageUid).toBeNull();
  });

  it("in another folder once its own rows are there, not on the previous folder's rows", () => {
    const { rerender } = render(<Mail />);
    // The previous folder's rows stay on screen while the new folder loads.
    setMessages(MESSAGES, true);
    act(() => useUiStore.getState().setActiveFolder("Archive"));
    expect(useUiStore.getState().listCursorUid).toBeNull();
    expect(useUiStore.getState().listCursorToFirst).toBe(true);
    setMessages([3, 2].map((uid) => ({ ...message(uid), folder_name: "Archive" })));
    rerender(<Mail />);
    expect(useUiStore.getState().listCursorUid).toBe(3);
    expect(useUiStore.getState().activeFolder).toBe("Archive");
  });

  it("not when the folder opens its newest message in the reading pane: j/k step through messages", () => {
    useUiStore.setState({ readingPane: "right", listCursorToFirst: true });
    render(<Mail />);
    // The message opens once the list has painted (#282); the cursor stays off meanwhile.
    expect(useUiStore.getState().listCursorUid).toBeNull();
    act(() => vi.advanceTimersByTime(50));
    expect(useUiStore.getState().selectedMessageUid).toBe(10);
    expect(useUiStore.getState().selectedAutoOpened).toBe(true);
    expect(useUiStore.getState().listCursorUid).toBeNull();
    pressKey("j");
    expect(useUiStore.getState().selectedMessageUid).toBe(9);
  });

  it("a message picked before the list has painted stays open, not the newest", () => {
    useUiStore.setState({ readingPane: "right", listCursorToFirst: true });
    render(<Mail />);
    act(() => useUiStore.getState().selectMessage(8));
    act(() => vi.advanceTimersByTime(50));
    expect(useUiStore.getState().selectedMessageUid).toBe(8);
    expect(useUiStore.getState().selectedAutoOpened).toBe(false);
  });

  it("another folder opened before the list has painted opens its own newest message", () => {
    useUiStore.setState({ readingPane: "right", listCursorToFirst: true });
    const { rerender } = render(<Mail />);
    act(() => useUiStore.getState().setActiveFolder("Archive"));
    setMessages([3, 2].map((uid) => ({ ...message(uid), folder_name: "Archive" })));
    rerender(<Mail />);
    act(() => vi.advanceTimersByTime(50));
    expect(useUiStore.getState().activeFolder).toBe("Archive");
    expect(useUiStore.getState().selectedMessageUid).toBe(3);
  });

  it("not with keyboard shortcuts off, nor while messages are selected", () => {
    useUiStore.setState({ shortcutPreset: "off", listCursorToFirst: true });
    const { unmount } = render(<Mail />);
    expect(useUiStore.getState().listCursorUid).toBeNull();
    unmount();
    useUiStore.setState({ shortcutPreset: "gmail", listCursorToFirst: true, selectedMessageUids: [9] });
    render(<Mail />);
    expect(useUiStore.getState().listCursorUid).toBeNull();
  });

  it("leaves the focus in a text field alone", () => {
    const input = document.createElement("input");
    document.body.appendChild(input);
    try {
      input.focus();
      useUiStore.setState({ listCursorToFirst: true });
      render(<Mail />);
      expect(useUiStore.getState().listCursorUid).toBe(10);
      expect(document.activeElement).toBe(input);
    } finally {
      input.remove();
    }
  });
});

describe("g i and the selection (#156)", () => {
  it("in the Inbox already: the selection stays, the open message closes and the cursor goes to the first row", () => {
    useUiStore.setState({ selectedMessageUids: [8, 7], bulkSelectMode: true, listCursorUid: 8 });
    render(<Mail />);
    pressKey("g");
    pressKey("i");
    expect(useUiStore.getState().selectedMessageUids).toEqual([8, 7]);
    expect(useUiStore.getState().listCursorUid).toBe(10);
    expect(cursorRows()).toEqual(["10"]);

    // With a message open beside the list, too.
    act(() => useUiStore.setState({ readingPane: "right", selectedMessageUid: 9, listCursorUid: null }));
    pressKey("g");
    pressKey("i");
    expect(useUiStore.getState().selectedMessageUid).toBeNull();
    expect(useUiStore.getState().selectedMessageUids).toEqual([8, 7]);
    expect(useUiStore.getState().listCursorUid).toBe(10);
  });

  it("from another folder, a search or a quick filter: the selection ends", () => {
    useUiStore.setState({ activeFolder: "Archive", selectedMessageUids: [8], bulkSelectMode: true });
    const { unmount } = render(<Mail />);
    pressKey("g");
    pressKey("i");
    expect(useUiStore.getState().activeFolder).toBe("INBOX");
    expect(useUiStore.getState().selectedMessageUids).toEqual([]);
    unmount();

    useUiStore.setState({ activeFolder: "INBOX", listFilters: ["unread"], selectedMessageUids: [8], bulkSelectMode: true });
    const second = render(<Mail />);
    pressKey("g");
    pressKey("i");
    expect(useUiStore.getState().listFilters).toEqual([]);
    expect(useUiStore.getState().selectedMessageUids).toEqual([]);
    second.unmount();

    // An inbox tab other than Primary: g i goes to Primary.
    useUiStore.setState({ activeFolder: "INBOX", activeTab: "promotions", selectedMessageUids: [8], bulkSelectMode: true });
    render(<Mail />);
    pressKey("g");
    pressKey("i");
    expect(useUiStore.getState().activeTab).toBeNull();
    expect(useUiStore.getState().selectedMessageUids).toEqual([]);
  });

  it("selected rows that leave the list (read under the Unread filter) are no longer selected", () => {
    useUiStore.setState({ selectedMessageUids: [10, 8, 9], bulkSelectMode: true });
    const { rerender } = render(<Mail />);
    setMessages([message(9), message(7, ["\\Seen", "\\Flagged"])]);
    rerender(<Mail />);
    expect(useUiStore.getState().selectedMessageUids).toEqual([9]);
    setMessages([message(7, ["\\Seen", "\\Flagged"])]);
    rerender(<Mail />);
    expect(useUiStore.getState().selectedMessageUids).toEqual([]);
  });

  it("a conversation whose row now stands for a newer message stays selected, and Select all N matching stays on", () => {
    const conversation = (uid: number) => ({ ...message(uid), thread_count: 2, thread_key: "<root@example.com>" });
    setMessages([conversation(10), message(9), message(8)]);
    useUiStore.setState({ selectedMessageUids: [10, 9], bulkSelectMode: true });
    const { rerender } = render(<Mail />);
    act(() => useUiStore.getState().setSelectAllMatching(true));
    expect(selectsAllMatching(useUiStore.getState())).toBe(true);
    // A reply came in (the conversation's row is 11 now) and 8 left the list.
    setMessages([conversation(11), message(9)]);
    rerender(<Mail />);
    expect(useUiStore.getState().selectedMessageUids).toEqual([11, 9]);
    expect(selectsAllMatching(useUiStore.getState())).toBe(true);
    // A selected row that left for good still goes, and all matching stays on.
    setMessages([conversation(11)]);
    rerender(<Mail />);
    expect(useUiStore.getState().selectedMessageUids).toEqual([11]);
    expect(selectsAllMatching(useUiStore.getState())).toBe(true);
  });
});
