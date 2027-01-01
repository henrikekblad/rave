import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useUiStore } from "@/stores/useUiStore";
import { useConversationRowsStore } from "@/stores/useConversationRowsStore";
import type { ListScope } from "@/lib/messageLists";

// Inbox types (#200): Unread first, Starred first and Sections show the
// inbox as sections, each its own list from the server (section= / except=),
// each with a head that folds it; the keys, selection and opening go across
// sections as across one list.

const { mockUseMessages } = vi.hoisted(() => ({ mockUseMessages: vi.fn() }));

vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count, estimateSize }: { count: number; estimateSize: (i: number) => number }) => {
    const items: { index: number; start: number; size: number }[] = [];
    let start = 0;
    for (let index = 0; index < count; index++) {
      const size = estimateSize(index);
      items.push({ index, start, size });
      start += size;
    }
    return { getVirtualItems: () => items, getTotalSize: () => start };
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
  sourceLabel: (source: string) => (source === "direct" ? "Other" : null),
}));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [{ id: "t1", name: "Projects" }] } }),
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
vi.mock("../InboxTabs", () => ({ InboxTabs: () => null }));
vi.mock("@/hooks/useSavedSearches", () => ({
  useSavedSearches: () => ({ data: [{ id: 3, name: "Receipts", query: "has:attachment" }] }),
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
vi.mock("@/hooks/useConversationThreads", () => ({ useConversationThreads: () => new Map() }));

import { MessageList } from "../MessageList";
import { useKeyboardShortcuts } from "@/hooks/useKeyboardShortcuts";

type Row = ReturnType<typeof message>;

function message(uid: number, { unread = false, tag = false } = {}) {
  return {
    uid,
    folder_id: "inbox-token",
    folder_name: "INBOX",
    subject: `Subject ${uid}`,
    from_address: "bob@example.com",
    from_name: `Bob ${uid}`,
    to_addresses: "alice@example.com",
    date: new Date(uid * 86_400_000).toISOString(),
    flags: [unread ? "" : "\\Seen", tag ? "projects" : ""].filter(Boolean).join(","),
    size: 1024,
    has_attachments: false,
    snippet: "Snippet",
    reaction: null,
    tags: tag ? [{ id: "t1", name: "Projects", color: "blue" }] : [],
    thread_count: 1,
    unread_count: unread ? 1 : 0,
    fetched_from: null,
  };
}

/** 10 and 8 unread, 9 tagged Projects, 7 and 6 read. */
const INBOX: Row[] = [message(10, { unread: true }), message(9, { tag: true }), message(8, { unread: true }), message(7), message(6)];

/** Which rows a section's list holds, as the server would answer (see the backend's tests). */
function holds(spec: string, m: Row): boolean {
  if (spec === "unread") return m.unread_count > 0;
  if (spec === "tag:t1") return m.tags.length > 0;
  return false;
}

function listQuery(rows: Row[]) {
  return {
    data: { pages: [{ messages: rows, page: 0, per_page: 50, total_count: rows.length, syncing: false }] },
    isPending: false,
    isLoading: false,
    isFetching: false,
    isError: false,
    isPlaceholderData: false,
    refetch: vi.fn(),
    fetchNextPage: vi.fn(),
    hasNextPage: false,
    isFetchingNextPage: false,
  };
}

function Mail() {
  useKeyboardShortcuts();
  return <MessageList />;
}

const rowUids = () => Array.from(document.querySelectorAll("[data-row-uid]")).map((el) => Number(el.getAttribute("data-row-uid")));
const heads = () => Array.from(document.querySelectorAll('[data-testid="inbox-section-header"]')).map((el) => el.querySelector("span")?.textContent);
const head = (key: string) => document.querySelector(`[data-testid="inbox-section-header"][data-section="${key}"]`) as HTMLElement;
const pressKey = (key: string) =>
  act(() => {
    document.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  });

beforeEach(() => {
  mockUseMessages.mockReset();
  mockUseMessages.mockImplementation((folder: string, scope: ListScope | null) => {
    if (!folder) return listQuery([]);
    const section = scope?.section ?? null;
    const except = scope?.except ?? [];
    return listQuery(INBOX.filter((m) => (section === null || holds(section, m)) && !except.some((e) => holds(e, m))));
  });
  useConversationRowsStore.setState({ expanded: [], folded: null, order: null, orderAt: -1 });
  useUiStore.setState({
    viewMode: "mail",
    shortcutPreset: "gmail",
    activeFolder: "INBOX",
    activeYear: null,
    activeTagId: null,
    readingPane: "off",
    density: "comfortable",
    effectiveAnimationMode: "off",
    conversationView: false,
    selectedMessageUid: null,
    listCursorUid: null,
    listCursorToFirst: false,
    selectedMessageUids: [],
    selectAllMatchingFor: null,
    bulkSelectMode: false,
    searchActive: false,
    searchQuery: "",
    inboxView: { type: "unread", sections: [] },
    collapsedSections: [],
  });
});

describe("Unread first", () => {
  it("lists the unread, then everything else, each its own list with its own head and count", () => {
    render(<Mail />);
    expect(heads()).toEqual(["Unread", "Everything else"]);
    expect(rowUids()).toEqual([10, 8, 9, 7, 6]);
    expect(head("unread").textContent).toContain("2 messages");
    expect(head("rest").textContent).toContain("3 messages");
    const scopes = mockUseMessages.mock.calls.filter(([folder]) => folder === "INBOX").map(([, scope]) => scope as ListScope);
    expect(scopes.some((s) => s.section === "unread" && (s.except ?? []).length === 0)).toBe(true);
    expect(scopes.some((s) => s.section === null && s.except?.join() === "unread")).toBe(true);
    // The whole list's count in the header; no "select all matching" across sections.
    expect(screen.getByTestId("list-header").textContent).toContain("5 messages");
  });

  it("folds a section with its head, on this device, and unfolds it again", () => {
    render(<Mail />);
    fireEvent.click(head("unread"));
    expect(head("unread").getAttribute("aria-expanded")).toBe("false");
    expect(rowUids()).toEqual([9, 7, 6]);
    expect(useUiStore.getState().collapsedSections).toEqual(["unread"]);
    expect(JSON.parse(localStorage.getItem("rav-ui-settings") ?? "{}").collapsedSections).toEqual(["unread"]);
    fireEvent.click(head("unread"));
    expect(rowUids()).toEqual([10, 8, 9, 7, 6]);
  });

  it("steps with j and k from the last row of one section to the first of the next, past a folded one", () => {
    useUiStore.setState({ listCursorUid: 8 });
    render(<Mail />);
    pressKey("j");
    expect(useUiStore.getState().listCursorUid).toBe(9);
    pressKey("k");
    expect(useUiStore.getState().listCursorUid).toBe(8);
    // Folded: its rows are skipped.
    act(() => useUiStore.setState({ collapsedSections: ["unread"], listCursorUid: 9 }));
    pressKey("k");
    expect(useUiStore.getState().listCursorUid).toBe(9);
  });

  it("selects a range across sections and all rows of every section unfolded", () => {
    render(<Mail />);
    fireEvent.click(screen.getByText("Subject 8"));
    expect(useUiStore.getState().selectedMessageUid).toBe(8);
    fireEvent.click(screen.getByText("Subject 7"), { shiftKey: true });
    expect(useUiStore.getState().selectedMessageUids).toEqual([8, 9, 7]);
    act(() => useUiStore.setState({ selectedMessageUids: [] }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select all" }));
    expect(useUiStore.getState().selectedMessageUids).toEqual([10, 8, 9, 7, 6]);
  });

  it("shows a message once while a section still holds it from before a change", () => {
    // 10 was read: Everything else has been fetched again, Unread not yet.
    mockUseMessages.mockImplementation((folder: string, scope: ListScope | null) => {
      if (!folder) return listQuery([]);
      if (scope?.section === "unread") return listQuery([INBOX[0], INBOX[2]]);
      return listQuery(INBOX.filter((m) => m.uid !== 8));
    });
    render(<Mail />);
    expect(rowUids()).toEqual([10, 8, 9, 7, 6]);
  });

  it("shows sections only in the inbox, and only with an inbox type other than Default", () => {
    render(<Mail />);
    expect(heads()).toHaveLength(2);
    act(() => useUiStore.setState({ inboxView: null }));
    expect(heads()).toHaveLength(0);
    expect(rowUids()).toEqual([10, 9, 8, 7, 6]);
    act(() => useUiStore.setState({ inboxView: { type: "unread", sections: [] }, activeFolder: "Archive" }));
    expect(heads()).toHaveLength(0);
  });
});

describe("Opening the inbox with sections", () => {
  it("opens the newest message of the sections, not the first section's first row", async () => {
    useUiStore.setState({ readingPane: "right", inboxView: { type: "sections", sections: [{ kind: "tag", id: "t1", name: "" }] } });
    render(<Mail />);
    expect(rowUids()).toEqual([9, 10, 8, 7, 6]);
    await vi.waitFor(() => expect(useUiStore.getState().selectedMessageUid).toBe(10));
  });

  it("puts the keyboard cursor on the newest message", () => {
    useUiStore.setState({ listCursorToFirst: true, inboxView: { type: "sections", sections: [{ kind: "tag", id: "t1", name: "" }] } });
    render(<Mail />);
    expect(useUiStore.getState().listCursorUid).toBe(10);
  });
});

describe("Sections", () => {
  it("shows a message in the first section it matches only, then everything else", () => {
    useUiStore.setState({
      inboxView: {
        type: "sections",
        sections: [
          { kind: "tag", id: "t1", name: "" },
          { kind: "search", id: "3", name: "My receipts" },
        ],
      },
    });
    render(<Mail />);
    expect(heads()).toEqual(["Projects", "My receipts", "Everything else"]);
    const scopes = mockUseMessages.mock.calls.filter(([folder]) => folder === "INBOX").map(([, scope]) => scope as ListScope);
    expect(scopes.some((s) => s.section === "search:3" && s.except?.join() === "tag:t1")).toBe(true);
    expect(scopes.some((s) => s.section === null && s.except?.join() === "tag:t1,search:3")).toBe(true);
    // The saved search's section has nothing here: its line says so.
    expect(document.querySelectorAll('[data-testid="inbox-section-empty"]')).toHaveLength(1);
    expect(rowUids()).toEqual([9, 10, 8, 7, 6]);
  });
});
