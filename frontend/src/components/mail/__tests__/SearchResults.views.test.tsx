import { act, fireEvent, render, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useUiStore } from "@/stores/useUiStore";
import { PHONE_QUERY } from "@/lib/breakpoints";
import { refreshLayout } from "@/lib/layout";
import { isViewQuery } from "@/lib/search-parser";

// Gmail's views reached by a jump (g s Starred, g a All mail) are searches in
// Rave, but they only filter the mail: they are listed with the message list's
// own rows, the cursor on the first one; a search for words keeps the hits'
// rows with their matches (#156).

vi.mock("framer-motion", async () => {
  const React = await import("react");
  return {
    AnimatePresence: ({ children }: { children: React.ReactNode }) => <>{children}</>,
    motion: {
      div: ({ children, ...props }: React.HTMLAttributes<HTMLDivElement>) => <div {...props}>{children}</div>,
    },
  };
});

const hit = (uid: number, folder: string, flags: string) => ({
  uid,
  folder_id: `${folder}-id`,
  folder_name: folder,
  score: 1,
  from_name: `Sender ${uid}`,
  from_address: `s${uid}@example.com`,
  to_addresses: "",
  subject: `Subject ${uid}`,
  snippet: `Snippet ${uid}`,
  date: "2026-03-14T00:00:00Z",
  date_epoch: 1_773_446_400 - uid,
  flags,
  has_attachments: false,
  tags: [],
  attachment_match: null,
  highlights: { subject: [], from_name: [], from_address: [], snippet: [] },
});

const { data, updateFlags } = vi.hoisted(() => ({
  data: { results: [] as ReturnType<typeof hit>[] },
  updateFlags: vi.fn(),
}));

vi.mock("@/hooks/useTags", () => ({ useTags: () => ({ data: { tags: [] } }) }));
vi.mock("@/hooks/useSearch", () => ({
  useSearch: () => ({
    isLoading: false,
    isError: false,
    isPlaceholderData: false,
    isFetchingNextPage: false,
    hasNextPage: false,
    fetchNextPage: vi.fn(),
    data: { pages: [{ total_count: data.results.length, results: data.results }], pageParams: [0] },
  }),
}));
vi.mock("@/hooks/useMessages", () => ({
  useMessage: () => ({ data: undefined }),
  usePrefetchMessage: () => () => {},
  useUpdateFlags: () => ({ mutate: updateFlags }),
}));
vi.mock("@/hooks/useFolders", () => ({
  useFolders: () => ({ data: { folders: [{ name: "INBOX", attributes: [] }, { name: "Work", attributes: [] }] } }),
}));
vi.mock("@/hooks/useRecentSearches", () => ({ useRememberSearch: () => vi.fn() }));
vi.mock("@/hooks/useShownQuickFilters", () => ({ useShownQuickFilters: () => [] }));
vi.mock("@/hooks/useSenderImage", () => ({ useSenderImage: () => undefined, setSenderImageLookupsPaused: () => {} }));
vi.mock("../BulkActionBar", () => ({ BulkActionBar: () => null }));

import { SearchResults } from "../SearchResults";

// The views' drafts, row menus and swipes (not what these tests are about).
vi.mock("@/hooks/useOpenDraft", () => ({ useOpenDraft: () => () => {} }));
vi.mock("@/hooks/useCompose", () => ({ useOutboxList: () => ({ data: undefined }) }));
vi.mock("@/hooks/useSwipeActions", () => ({
  useRowSwipe: () => ({ swipe: undefined, snoozeTarget: null, closeSnooze: () => {}, pickSnooze: () => {} }),
}));

function screenWidth(phone: boolean) {
  vi.stubGlobal("matchMedia", (q: string) => ({
    matches: phone && q === PHONE_QUERY,
    media: q,
    addEventListener() {},
    removeEventListener() {},
  }));
  refreshLayout();
}

const line = (folder: string, uid: number) =>
  document.querySelector(`[data-search-hit="${folder}:${uid}"]`) as HTMLElement;
const listRows = () => document.querySelectorAll('[data-testid="search-results-item-transition"] [role="row"]');
const searchRows = () => document.querySelectorAll("[data-search-result-uid]");

beforeEach(() => {
  vi.clearAllMocks();
  data.results = [hit(3, "INBOX", "\\Flagged"), hit(2, "Work", "\\Seen,\\Flagged"), hit(1, "INBOX", "\\Seen,\\Flagged")];
  useUiStore.setState({
    viewMode: "mail",
    shortcutPreset: "gmail",
    activeFolder: "INBOX",
    activeTagId: null,
    selectedMessageUid: null,
    listCursorUid: null,
    listCursorToFirst: false,
    searchQuery: "is:starred",
    searchActive: true,
    density: "comfortable",
    listAvatarsPhone: true,
    listAvatarsWide: false,
    selectedMessageUids: [],
    bulkSelectMode: false,
  });
  screenWidth(false);
});

afterEach(() => vi.unstubAllGlobals());

describe("views reached by a jump", () => {
  it("tells views (folder, tag, flag only) from searches for words", () => {
    for (const q of ["is:starred", "in:all", "label:work", "tag:work is:unread", "-is:read"]) expect(isViewQuery(q), q).toBe(true);
    for (const q of ["invoice", "is:starred invoice", "from:alice@example.com", "has:attachment", ""]) expect(isViewQuery(q), q).toBe(false);
  });

  it("g s (is:starred) and g a (in:all) list the message list's rows, with each message's folder", () => {
    for (const query of ["is:starred", "in:all"]) {
      useUiStore.setState({ searchQuery: query });
      const { unmount } = render(<SearchResults />);
      expect(listRows(), query).toHaveLength(3);
      expect(searchRows(), query).toHaveLength(0);
      expect(document.querySelector('[data-testid="search-snippet"]')).toBeNull();
      // The folder before the tags, as a label.
      expect(Array.from(document.querySelectorAll('[data-testid="row-folder"]')).map((el) => el.textContent)).toEqual([
        "Inbox",
        "Work",
        "Inbox",
      ]);
      unmount();
    }
  });

  it("compact rows when the list is compact", () => {
    useUiStore.setState({ density: "compact" });
    render(<SearchResults />);
    for (const row of Array.from(listRows())) expect((row as HTMLElement).style.height).toBe("36px");
  });

  it("a search for words keeps the results' own rows", () => {
    useUiStore.setState({ searchQuery: "invoice" });
    render(<SearchResults />);
    expect(searchRows()).toHaveLength(3);
    expect(listRows()).toHaveLength(0);
  });

  it("a row opens its message in its folder, its star and box work as in the list", () => {
    render(<SearchResults />);
    const work = line("Work", 2);
    fireEvent.click(within(work).getByRole("button", { name: "Unstar" }));
    expect(updateFlags).toHaveBeenCalledWith(
      expect.objectContaining({ folder: "Work", uid: 2, flags: ["\\Flagged"], add: false }),
    );
    fireEvent.click(within(work).getByTestId("row-checkbox"));
    expect(useUiStore.getState().selectedMessageUids).toEqual(["2:Work"]);
    fireEvent.click(within(line("INBOX", 1)).getByRole("row"));
    expect(useUiStore.getState().activeFolder).toBe("INBOX");
    expect(useUiStore.getState().selectedMessageUid).toBe(1);
  });

  it("the cursor starts on the first row after the jump, drawn over it", () => {
    useUiStore.setState({ listCursorToFirst: true, activeFolder: "Work", listCursorUid: 7 });
    render(<SearchResults />);
    // The folder's cursor (on a row not shown) moves to the first result.
    expect(useUiStore.getState().listCursorUid).toBe(3);
    expect(useUiStore.getState().activeFolder).toBe("INBOX");
    expect(useUiStore.getState().listCursorToFirst).toBe(false);
    const cursor = document.querySelectorAll(".list-cursor");
    expect(cursor).toHaveLength(1);
    expect(cursor[0].textContent).toContain("Subject 3");
    expect(cursor[0].getAttribute("data-row-cursor")).toBe("true");
  });

  it("the cursor is drawn over the search results' own rows too", () => {
    useUiStore.setState({ searchQuery: "invoice", listCursorUid: 2, activeFolder: "Work" });
    render(<SearchResults />);
    const cursor = document.querySelectorAll(".list-cursor");
    expect(cursor).toHaveLength(1);
    expect(cursor[0].querySelector('[data-search-result-uid="2"]')).toBeTruthy();
    expect(cursor[0].className).not.toContain("ring-");
  });

  it("no cursor on a phone, nor with a message open", () => {
    screenWidth(true);
    useUiStore.setState({ listCursorToFirst: true });
    const { unmount } = render(<SearchResults />);
    expect(useUiStore.getState().listCursorUid).toBeNull();
    unmount();
    screenWidth(false);
    act(() => useUiStore.setState({ listCursorToFirst: true, selectedMessageUid: 9 }));
    render(<SearchResults />);
    expect(useUiStore.getState().listCursorUid).toBeNull();
  });
});
