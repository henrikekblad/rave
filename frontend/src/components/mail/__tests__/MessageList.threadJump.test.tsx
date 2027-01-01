import { act, render } from "@testing-library/react";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { useUiStore } from "@/stores/useUiStore";

// Opening a message of the conversation that lives in another folder (a reply
// in Sent) from the thread view switches the list to that folder: the list
// shows the message's row, even when it is older than the folder's first
// page, and in conversation view the row of the conversation it belongs to,
// expanded, with the message's own line under it.

const { mockUseMessages, mockUseMessage, lines } = vi.hoisted(() => ({
  mockUseMessages: vi.fn(),
  mockUseMessage: vi.fn(),
  /** The list's lines as last laid out: key, top and height. */
  lines: { all: [] as { key: string; start: number; size: number }[] },
}));

// The rows from the top to a little past the visible part, as the real one
// (whose near-the-end check loads the next page).
// Lines are of two heights (an expanded conversation's are lower).
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count, estimateSize, getItemKey, getScrollElement }: {
    count: number;
    estimateSize: (index: number) => number;
    getItemKey: (index: number) => string;
    getScrollElement: () => HTMLElement | null;
  }) => {
    const items: { index: number; start: number; size: number }[] = [];
    let start = 0;
    for (let index = 0; index < count; index++) {
      const size = estimateSize(index);
      items.push({ index, start, size });
      start += size;
    }
    lines.all = items.map((item) => ({ key: getItemKey(item.index), start: item.start, size: item.size }));
    return {
      getVirtualItems: () => {
        const bottom = (getScrollElement()?.scrollTop ?? 0) + 5 * 64 + 10 * 64;
        return items.filter((item) => item.start < bottom);
      },
      getTotalSize: () => start,
    };
  },
}));
vi.mock("@/hooks/useMessages", () => ({
  useMessages: mockUseMessages,
  useMessage: mockUseMessage,
  usePrefetchMessage: () => () => {},
  useMessageByMessageId: () => ({ data: undefined, isPending: false }),
  useUpdateFlags: () => ({ mutate: vi.fn() }),
  useRefreshFolder: () => vi.fn(),
}));
vi.mock("@/hooks/useLayoutPrefs", () => ({
  useLayoutPrefs: () => ({ setReadingPane: vi.fn(), setConversationView: vi.fn(), setMarkReadDelay: vi.fn() }),
}));
vi.mock("@/hooks/useShownQuickFilters", () => ({ useShownQuickFilters: () => [] }));
vi.mock("@/hooks/useFolderSources", () => ({
  useListScope: () => ({ year: null, source: null, filters: [] }),
  useListTitle: () => "Mail",
  useFolderSources: () => ({ data: undefined }),
}));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [] } }),
  useTagMessages: () => ({ data: { messages: [], total_count: 0 }, isLoading: false, isFetching: false, isError: false, refetch: vi.fn() }),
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
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: [{ name: "INBOX", attributes: [] }, { name: "Sent", attributes: [] }] } }) }));
vi.mock("@tanstack/react-query", () => ({
  useQuery: () => ({ data: undefined }),
  useQueryClient: () => ({ invalidateQueries: vi.fn() }),
}));

// Expanded conversations' messages (none loaded here).
vi.mock("@/hooks/useConversationThreads", () => ({ useConversationThreads: () => new Map() }));
import { MessageList } from "../MessageList";

const ROW = 64; // comfortable density on a wide screen
const VIEW = 5 * ROW; // the list shows five rows
const PAGE = 50;

/** A message of a conversation, as the message's details list them. */
function threadMessage(folder: string, uid: number) {
  const m = message(folder, uid);
  return { ...m, message_id: `<${folder}-${uid}@example.com>`, in_reply_to: null, cc_addresses: "", flags: "\\Seen" };
}

/** Message uid n is dated n days after the epoch, so a higher uid is newer. */
function message(folder: string, uid: number) {
  return {
    uid,
    folder_id: `${folder}-token`,
    folder_name: folder,
    subject: `Subject ${uid}`,
    from_address: "sender@example.com",
    from_name: `Sender ${uid}`,
    to_addresses: '[{"name":null,"address":"receiver@example.com"}]',
    date: new Date(uid * 86_400_000).toISOString(),
    flags: "",
    size: 1024,
    has_attachments: false,
    snippet: "Snippet",
    reaction: null,
    tags: [],
    thread_count: threadCounts[`${folder}:${uid}`] ?? 1,
    unread_count: 0,
    fetched_from: null,
  };
}
const range = (from: number, to: number) => Array.from({ length: from - to + 1 }, (_, i) => from - i);

/** Each folder's rows, newest first, and how many pages of them are loaded. */
let folders: Record<string, { uids: number[]; loaded: number }> = {};
/** Rows that stand for more than one message of their conversation ("folder:uid" → count). */
let threadCounts: Record<string, number> = {};
let fetchNextPage = vi.fn();
let detail: { uid: number; folder_name: string; date: string; thread: ReturnType<typeof threadMessage>[] } | null = null;

function listQuery(folder: string) {
  // No folder: a slot of the inbox's sections not in use (hooks/useFolderLists).
  const f = folders[folder] ?? { uids: [], loaded: 0 };
  const pages = Array.from({ length: f.loaded }, (_, p) => ({
    messages: f.uids.slice(p * PAGE, (p + 1) * PAGE).map((uid) => message(folder, uid)),
    page: p,
    per_page: PAGE,
    total_count: f.uids.length,
    syncing: false,
  }));
  return {
    data: { pages },
    isPending: false,
    isLoading: false,
    isFetching: false,
    isError: false,
    isPlaceholderData: false,
    refetch: vi.fn(),
    fetchNextPage,
    hasNextPage: f.loaded * PAGE < f.uids.length,
    isFetchingNextPage: false,
  };
}

// jsdom has no layout: give the list a height and a scroll position.
const scrollTops = new WeakMap<Element, number>();
const scrollTopDesc = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTop");
const clientHeightDesc = Object.getOwnPropertyDescriptor(Element.prototype, "clientHeight");
beforeAll(() => {
  Object.defineProperty(Element.prototype, "scrollTop", {
    configurable: true,
    get() { return scrollTops.get(this) ?? 0; },
    set(v: number) { scrollTops.set(this, v); },
  });
  Object.defineProperty(Element.prototype, "clientHeight", { configurable: true, get: () => VIEW });
});
afterAll(() => {
  if (scrollTopDesc) Object.defineProperty(Element.prototype, "scrollTop", scrollTopDesc);
  if (clientHeightDesc) Object.defineProperty(Element.prototype, "clientHeight", clientHeightDesc);
});

function list(): HTMLElement {
  return document.querySelector("[data-row-uid]")!.parentElement!.parentElement as HTMLElement;
}
/**
 * Whether the line of this message is inside the list's visible part: its
 * row, or with `sub` its line in an expanded conversation ("folder:uid").
 */
function inView(folder: string, uid: number, sub = false): boolean {
  const line = lines.all.find((l) => (sub ? l.key.startsWith("sub:") && l.key.endsWith(`:${folder}:${uid}`) : l.key === String(uid)));
  if (!line) return false;
  const scrollTop = list().scrollTop;
  return line.start >= scrollTop && line.start + line.size <= scrollTop + VIEW;
}
/** The open line: a row's uid, or "sub:folder:uid" for a line in an expanded conversation. */
const selectedRow = () => {
  const line = document.querySelector('[aria-selected="true"]')?.closest("[data-row-uid], [data-sub-row]");
  const sub = line?.getAttribute("data-sub-row");
  return sub ? `sub:${sub}` : line?.getAttribute("data-row-uid");
};

/** Open a message of the conversation in another folder, as the thread view does. */
function jump(folder: string, uid: number, thread: number[] = [uid]) {
  detail = {
    uid,
    folder_name: folder,
    date: message(folder, uid).date,
    thread: thread.map((u) => threadMessage(folder, u)),
  };
  act(() => {
    useUiStore.getState().setActiveFolder(folder);
    useUiStore.getState().selectMessage(uid);
  });
}

describe("a thread message opened in another folder", () => {
  beforeEach(() => {
    folders = {
      INBOX: { uids: range(1000, 961), loaded: 1 },
      Sent: { uids: range(500, 301), loaded: 1 }, // four pages
    };
    detail = null;
    threadCounts = {};
    fetchNextPage = vi.fn(() => {
      const f = folders[useUiStore.getState().activeFolder];
      f.loaded = Math.min(f.loaded + 1, Math.ceil(f.uids.length / PAGE));
    });
    mockUseMessages.mockImplementation((folder: string) => listQuery(folder));
    mockUseMessage.mockImplementation((folder: string, uid: number) => ({
      data: detail && detail.folder_name === folder && detail.uid === uid ? detail : undefined,
      isPending: false,
      isLoading: false,
    }));
    useUiStore.setState({
      viewMode: "mail",
      activeFolder: "INBOX",
      activeTagId: null,
      readingPane: "right",
      density: "comfortable",
      effectiveAnimationMode: "off",
      conversationView: true,
      selectedMessageUid: 990,
      listCursorUid: null,
      selectedMessageUids: [],
      bulkSelectMode: false,
      searchActive: false,
    });
  });

  it("scrolls to it on the first page", () => {
    const { rerender } = render(<MessageList />);
    jump("Sent", 470);
    rerender(<MessageList />);
    expect(inView("Sent", 470)).toBe(true);
    expect(selectedRow()).toBe("470");
  });

  it("loads the pages up to it and scrolls to it", () => {
    const { rerender } = render(<MessageList />);
    jump("Sent", 380); // on the third page
    for (let i = 0; i < 5 && folders.Sent.loaded < 3; i++) {
      expect(fetchNextPage).toHaveBeenCalled();
      fetchNextPage.mockClear();
      rerender(<MessageList />);
    }
    expect(folders.Sent.loaded).toBe(3);
    rerender(<MessageList />);
    expect(inView("Sent", 380)).toBe(true);
    rerender(<MessageList />); // the rows of the new scroll position
    expect(selectedRow()).toBe("380");
    // No further pages than needed.
    expect(folders.Sent.loaded).toBe(3);
  });

  it("expands the conversation's row and scrolls to the message when it is an older one of it", () => {
    // The conversation's row in Sent is its newest message there, uid 460.
    folders.Sent.uids = folders.Sent.uids.filter((u) => u !== 330 && u !== 320);
    threadCounts = { "Sent:460": 3 };
    const { rerender } = render(<MessageList />);
    jump("Sent", 330, [320, 330, 460]);
    rerender(<MessageList />);
    expect(inView("Sent", 330, true)).toBe(true);
    rerender(<MessageList />);
    expect(selectedRow()).toBe("sub:Sent:330");
  });

  it("loads the pages up to the conversation's row", () => {
    folders.Sent.uids = folders.Sent.uids.filter((u) => u !== 330 && u !== 320);
    threadCounts = { "Sent:380": 3 };
    const { rerender } = render(<MessageList />);
    jump("Sent", 330, [320, 330, 380]); // its row, 380, is on the third page
    for (let i = 0; i < 5 && folders.Sent.loaded < 3; i++) rerender(<MessageList />);
    rerender(<MessageList />);
    expect(folders.Sent.loaded).toBe(3);
    expect(inView("Sent", 330, true)).toBe(true);
    rerender(<MessageList />);
    expect(selectedRow()).toBe("sub:Sent:330");
  });

  it("waits for the folder's rows while the previous folder's are still shown", () => {
    let sentArrived = false;
    mockUseMessages.mockImplementation((folder: string) =>
      folder === "Sent" && !sentArrived ? { ...listQuery("INBOX"), isPlaceholderData: true } : listQuery(folder),
    );
    const { rerender } = render(<MessageList />);
    jump("Sent", 380);
    rerender(<MessageList />);
    expect(fetchNextPage).not.toHaveBeenCalled(); // not the folder left behind's pages
    sentArrived = true;
    for (let i = 0; i < 5 && folders.Sent.loaded < 3; i++) rerender(<MessageList />);
    rerender(<MessageList />);
    expect(inView("Sent", 380)).toBe(true);
  });

  it("stops looking once the list is past the message's date", () => {
    folders.Sent.uids = folders.Sent.uids.filter((u) => u !== 470);
    const { rerender } = render(<MessageList />);
    jump("Sent", 470);
    rerender(<MessageList />);
    expect(fetchNextPage).not.toHaveBeenCalled();
    expect(list().scrollTop).toBe(0);
  });

  it("another folder from the folder list still starts at the top", () => {
    useUiStore.setState({ selectedMessageUid: 965 });
    render(<MessageList />);
    expect(list().scrollTop).toBeGreaterThan(0);
    act(() => useUiStore.getState().setActiveFolder("Sent"));
    expect(list().scrollTop).toBe(0);
  });

  // In the same folder: the thread view's message has a row of its own further
  // down (the list keeps it apart from the open conversation's row), so that
  // row is loaded and highlighted, not the open row kept.
  it("prefers a row of its own further down to the open conversation's row", () => {
    useUiStore.setState({ activeFolder: "Sent", selectedMessageUid: 460 });
    const { rerender } = render(<MessageList />);
    detail = {
      uid: 380,
      folder_name: "Sent",
      date: message("Sent", 380).date,
      thread: [460, 380].map((u) => threadMessage("Sent", u)),
    };
    act(() => useUiStore.getState().selectMessage(380));
    for (let i = 0; i < 5 && folders.Sent.loaded < 3; i++) rerender(<MessageList />);
    rerender(<MessageList />);
    expect(folders.Sent.loaded).toBe(3);
    expect(inView("Sent", 380)).toBe(true);
    rerender(<MessageList />);
    expect(selectedRow()).toBe("380");
  });

  it("uses the conversation's row at once when it holds the message", () => {
    folders.Sent.uids = folders.Sent.uids.filter((u) => u !== 380);
    threadCounts = { "Sent:490": 2 };
    useUiStore.setState({ activeFolder: "Sent", selectedMessageUid: 490 });
    const { rerender } = render(<MessageList />);
    detail = {
      uid: 380,
      folder_name: "Sent",
      date: message("Sent", 380).date,
      thread: [490, 380].map((u) => threadMessage("Sent", u)),
    };
    act(() => useUiStore.getState().selectMessage(380));
    rerender(<MessageList />);
    expect(fetchNextPage).not.toHaveBeenCalled();
    expect(selectedRow()).toBe("sub:Sent:380");
  });

  // Opened, then a message of the conversation in another folder, then the
  // first one again: the list is back at the top of its folder, so it is
  // scrolled to again (it was taken for done, as it had been scrolled to before).
  it("scrolls to a message again after a visit to another folder where nothing was scrolled to", () => {
    const { rerender } = render(<MessageList />);
    jump("Sent", 380, [380]);
    for (let i = 0; i < 5 && folders.Sent.loaded < 3; i++) rerender(<MessageList />);
    rerender(<MessageList />);
    expect(inView("Sent", 380)).toBe(true);
    // A message the other folder's list does not show (past its date).
    jump("INBOX", 5, [5]);
    rerender(<MessageList />);
    jump("Sent", 380, [380]);
    rerender(<MessageList />);
    expect(inView("Sent", 380)).toBe(true);
  });
});
