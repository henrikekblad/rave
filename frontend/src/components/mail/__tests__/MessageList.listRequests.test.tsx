import { act, render, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { InfiniteData } from "@tanstack/react-query";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { useUiStore } from "@/stores/useUiStore";
import type { MessagesResponse } from "@/types/message";

// Opening a folder sends its list request once (#281). The folder list seeds
// each folder's list with a short preview (20 rows), and the list's near-the-
// end check asked for the next page while the stale list was loading again:
// fetchNextPage cancelled that load and sent the same first-page request a
// second time. Real list query here (useMessages and React Query), the server
// mocked at apiGet.

const { mockApiGet, lines } = vi.hoisted(() => ({
  mockApiGet: vi.fn(),
  /** How many rows from the top the list shows (scrolling down shows more). */
  lines: { shown: 15 },
}));

vi.mock("@/lib/api", async (orig) => ({ ...(await orig<typeof import("@/lib/api")>()), apiGet: mockApiGet }));
vi.mock("@/lib/ws-context", () => ({ useWsStatus: () => ({ status: "connected", failCount: 0 }) }));

// The rows from the top to a little past the visible part, as the real one
// (whose near-the-end check loads the next page): `lines.shown` rows.
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count, estimateSize }: { count: number; estimateSize: (index: number) => number }) => {
    const items: { index: number; start: number; size: number }[] = [];
    let start = 0;
    for (let index = 0; index < count; index++) {
      const size = estimateSize(index);
      items.push({ index, start, size });
      start += size;
    }
    return {
      getVirtualItems: () => items.slice(0, lines.shown),
      getTotalSize: () => start,
      scrollToIndex: () => {},
      measureElement: () => {},
    };
  },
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
vi.mock("@/hooks/useConversationThreads", () => ({ useConversationThreads: () => new Map() }));
vi.mock("@/hooks/useFolders", () => ({
  useFolders: () => ({ data: { folders: [{ id: "INBOX-id", name: "INBOX", attributes: [] }, { id: "Large-id", name: "Large", attributes: [] }] } }),
}));

import { MessageList } from "../MessageList";

// Each folder's rows, newest first: uid TOTAL - i at row i.
const TOTAL = 500;
const row = (folder: string, i: number) => ({
  uid: TOTAL - i,
  folder_id: `${folder}-id`,
  folder_name: folder,
  subject: `Subject ${TOTAL - i}`,
  from_address: "sender@example.com",
  from_name: "Sender",
  to_addresses: '[{"name":null,"address":"receiver@example.com"}]',
  date: new Date((TOTAL - i) * 86_400_000).toISOString(),
  flags: "\\Seen",
  size: 1024,
  has_attachments: false,
  snippet: "Snippet",
  reaction: null,
  tags: [],
  thread_count: 1,
  unread_count: 0,
  fetched_from: null,
});

/** The server: a page of `/folders/<id>/messages?page=&per_page=` (all folders TOTAL rows). */
function answer(url: string) {
  const m = /^\/folders\/([^/]+)-id\/messages\?(.*)$/.exec(url);
  if (!m) return {};
  const q = new URLSearchParams(m[2]);
  const page = Number(q.get("page"));
  const perPage = Number(q.get("per_page"));
  const from = page * perPage;
  return {
    messages: Array.from({ length: Math.min(perPage, TOTAL - from) }, (_, k) => row(m[1], from + k)),
    total_count: TOTAL,
    page,
    per_page: perPage,
    syncing: false,
    folder_unread: 0,
  };
}

/** The list requests sent so far, as "folder page=N" (the per-page size is always 50). */
const listRequests = () =>
  mockApiGet.mock.calls
    .map((c) => c[0] as string)
    .filter((u) => /\/messages\?/.test(u))
    .map((u) => `${/^\/folders\/([^/]+)-id/.exec(u)![1]} ${/page=\d+/.exec(u)![0]}`);

/** The folder list's preview of a folder: its newest 20 rows, as useFolders seeds them. */
function seedPreview(queryClient: QueryClient, folder: string, updatedAt?: number) {
  queryClient.setQueryData<InfiniteData<MessagesResponse>>(
    ["messages", folder],
    {
      pages: [{ messages: Array.from({ length: 20 }, (_, i) => row(folder, i)), total_count: TOTAL, page: 0, per_page: 20, syncing: false, folder_unread: 0 } as unknown as MessagesResponse],
      pageParams: [0],
    },
    updatedAt === undefined ? undefined : { updatedAt },
  );
}

const loadedRows = (queryClient: QueryClient, folder: string) =>
  queryClient.getQueryData<InfiniteData<MessagesResponse>>(["messages", folder])?.pages.flatMap((p) => p.messages.map((m) => m.uid)) ?? [];

/** Answers wait until released, so a request can be in flight while the list renders. */
let held: (() => void)[] = [];
let holding = false;
const releaseAll = async () => {
  await act(async () => {
    while (held.length) held.shift()!();
    await Promise.resolve();
  });
};

function setup() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 60_000 } } });
  queryClient.setQueryData(["folders"], { folders: [{ id: "INBOX-id", name: "INBOX", attributes: [] }, { id: "Large-id", name: "Large", attributes: [] }] });
  const view = render(
    <QueryClientProvider client={queryClient}>
      <MessageList />
    </QueryClientProvider>,
  );
  return { queryClient, view };
}

function rerender(view: ReturnType<typeof render>, queryClient: QueryClient) {
  view.rerender(
    <QueryClientProvider client={queryClient}>
      <MessageList />
    </QueryClientProvider>,
  );
}

const openFolder = (folder: string) => act(() => useUiStore.getState().setActiveFolder(folder));

// jsdom has no layout: give the list a height.
const clientHeightDesc = Object.getOwnPropertyDescriptor(Element.prototype, "clientHeight");
beforeAll(() => {
  Object.defineProperty(Element.prototype, "clientHeight", { configurable: true, get: () => 5 * 64 });
});
afterAll(() => {
  if (clientHeightDesc) Object.defineProperty(Element.prototype, "clientHeight", clientHeightDesc);
});

describe("opening a folder sends its list request once (#281)", () => {
  beforeEach(() => {
    mockApiGet.mockReset();
    held = [];
    holding = false;
    lines.shown = 15;
    mockApiGet.mockImplementation(
      (url: string) =>
        new Promise((resolve) => {
          const done = () => resolve(answer(url));
          if (holding) held.push(done);
          else done();
        }),
    );
    useUiStore.setState({
      viewMode: "mail",
      activeFolder: "INBOX",
      activeTagId: null,
      activeYear: null,
      activeSource: null,
      listFilters: [],
      readingPane: "off",
      density: "comfortable",
      effectiveAnimationMode: "off",
      conversationView: true,
      selectedMessageUid: null,
      listCursorUid: null,
      selectedMessageUids: [],
      bulkSelectMode: false,
      searchActive: false,
    });
  });

  it("a folder whose preview is stale: one request, and the list is the full first page", async () => {
    const { queryClient } = setup();
    await waitFor(() => expect(listRequests()).toContain("INBOX page=0"));
    mockApiGet.mockClear();
    // The preview came with the folder list a while ago.
    seedPreview(queryClient, "Large", Date.now() - 120_000);
    holding = true;
    openFolder("Large");
    // The stale preview shows (20 rows, the near-the-end check is reached)
    // while its first page loads again.
    await act(async () => {});
    expect(listRequests()).toEqual(["Large page=0"]);
    holding = false;
    await releaseAll();
    await waitFor(() => expect(loadedRows(queryClient, "Large")).toHaveLength(50));
    // Rows 0-49, once each; no second first-page request.
    expect(loadedRows(queryClient, "Large")).toEqual(Array.from({ length: 50 }, (_, i) => TOTAL - i));
    expect(listRequests()).toEqual(["Large page=0"]);
  });

  it("a fresh preview: the rows after it in one request", async () => {
    const { queryClient } = setup();
    await waitFor(() => expect(listRequests()).toContain("INBOX page=0"));
    mockApiGet.mockClear();
    seedPreview(queryClient, "Large");
    openFolder("Large");
    await waitFor(() => expect(loadedRows(queryClient, "Large")).toHaveLength(50));
    expect(loadedRows(queryClient, "Large")).toEqual(Array.from({ length: 50 }, (_, i) => TOTAL - i));
    expect(listRequests()).toEqual(["Large page=0"]);
  });

  it("switching back and forth asks again only for a list gone stale", async () => {
    const { queryClient } = setup();
    await waitFor(() => expect(loadedRows(queryClient, "INBOX")).toHaveLength(50));
    openFolder("Large");
    await waitFor(() => expect(loadedRows(queryClient, "Large")).toHaveLength(50));
    expect(listRequests()).toEqual(["INBOX page=0", "Large page=0"]);
    openFolder("INBOX");
    openFolder("Large");
    openFolder("INBOX");
    await act(async () => {});
    // Both lists are fresh: shown from the cache.
    expect(listRequests()).toEqual(["INBOX page=0", "Large page=0"]);
    // The Large list goes stale; opening it loads it again, once.
    await act(() => queryClient.invalidateQueries({ queryKey: ["messages", "Large"] }));
    openFolder("Large");
    await waitFor(() => expect(listRequests()).toHaveLength(3));
    await act(async () => {});
    expect(listRequests()).toEqual(["INBOX page=0", "Large page=0", "Large page=0"]);
  });

  it("scrolling to the end loads the next page, once", async () => {
    const { queryClient, view } = setup();
    await waitFor(() => expect(loadedRows(queryClient, "INBOX")).toHaveLength(50));
    expect(listRequests()).toEqual(["INBOX page=0"]);
    lines.shown = 50;
    rerender(view, queryClient);
    await waitFor(() => expect(loadedRows(queryClient, "INBOX")).toHaveLength(100));
    rerender(view, queryClient);
    await act(async () => {});
    expect(listRequests()).toEqual(["INBOX page=0", "INBOX page=1"]);
  });

  it("a realtime refresh is not cut short by the next page, which follows it", async () => {
    const { queryClient, view } = setup();
    await waitFor(() => expect(loadedRows(queryClient, "INBOX")).toHaveLength(50));
    mockApiGet.mockClear();
    holding = true;
    // New mail (a WebSocket event), and the list scrolled to its end meanwhile.
    await act(async () => {
      void queryClient.invalidateQueries({ queryKey: ["messages", "INBOX"] });
    });
    lines.shown = 50;
    rerender(view, queryClient);
    await act(async () => {});
    expect(listRequests()).toEqual(["INBOX page=0"]);
    holding = false;
    await releaseAll();
    // The refreshed first page, then the next one.
    await waitFor(() => expect(loadedRows(queryClient, "INBOX")).toHaveLength(100));
    expect(listRequests()).toEqual(["INBOX page=0", "INBOX page=1"]);
    expect(loadedRows(queryClient, "INBOX")).toEqual(Array.from({ length: 100 }, (_, i) => TOTAL - i));
  });
});
