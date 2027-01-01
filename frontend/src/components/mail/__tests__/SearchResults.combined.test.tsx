import { fireEvent, render, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useUiStore } from "@/stores/useUiStore";
import { useAuthStore } from "@/stores/useAuthStore";
import { setMailSources } from "@/hooks/useMailSources";
import { MAILBOX_SOURCE } from "@/lib/accountColours";

// All Sent, All Drafts, All Archive (#267): a search listed with the message
// list's rows, each with the account or mailbox it is from; a draft opens in
// the composer, from its own mailbox's folder.

vi.mock("framer-motion", async () => {
  const React = await import("react");
  return {
    AnimatePresence: ({ children }: { children: React.ReactNode }) => <>{children}</>,
    motion: {
      div: ({ children, ...props }: React.HTMLAttributes<HTMLDivElement>) => <div {...props}>{children}</div>,
    },
  };
});

const hit = (uid: number, folder: string, from: string, flags = "\\Seen") => ({
  uid,
  folder_id: `${folder}-id`,
  folder_name: folder,
  score: 1,
  from_name: "",
  from_address: from,
  to_addresses: '[{"name":"Bob","address":"bob@example.com"}]',
  subject: `Subject ${uid}`,
  snippet: "",
  date: "2026-03-14T00:00:00Z",
  date_epoch: 1_773_446_400 - uid,
  flags,
  has_attachments: false,
  tags: [],
  attachment_match: null,
  highlights: { subject: [], from_name: [], from_address: [], snippet: [] },
});

const m = vi.hoisted(() => ({
  results: [] as ReturnType<typeof hit>[],
  openDraft: vi.fn(),
}));

const shared = (name: string, kind: string) => ({
  name,
  delimiter: "/",
  attributes: [],
  unread_count: 0,
  total_count: 0,
  shared: { mailbox_id: 7, mailbox_name: "Team", kind, rights: "send" },
});
const FOLDERS = [
  { name: "INBOX", delimiter: "/", attributes: [], unread_count: 0, total_count: 0 },
  { name: "Sent", delimiter: "/", attributes: ["\\Sent"], unread_count: 0, total_count: 0 },
  { name: "Sent/2019", delimiter: "/", attributes: [], unread_count: 0, total_count: 0 },
  { name: "Drafts", delimiter: "/", attributes: ["\\Drafts"], unread_count: 0, total_count: 1 },
  shared("shared/team@example.com/Sent", "sent"),
  shared("shared/team@example.com/Drafts", "drafts"),
];

vi.mock("@/hooks/useTags", () => ({ useTags: () => ({ data: { tags: [] } }) }));
vi.mock("@/hooks/useSearch", () => ({
  useSearch: () => ({
    isLoading: false,
    isError: false,
    isPlaceholderData: false,
    isFetchingNextPage: false,
    hasNextPage: false,
    fetchNextPage: vi.fn(),
    data: { pages: [{ total_count: m.results.length, results: m.results }], pageParams: [0] },
  }),
}));
vi.mock("@/hooks/useMessages", () => ({
  useMessage: () => ({ data: undefined }),
  usePrefetchMessage: () => () => {},
  useUpdateFlags: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: FOLDERS } }) }));
vi.mock("@/hooks/useRecentSearches", () => ({ useRememberSearch: () => vi.fn() }));
vi.mock("@/hooks/useShownQuickFilters", () => ({ useShownQuickFilters: () => [] }));
vi.mock("@/hooks/useSenderImage", () => ({ useSenderImage: () => undefined, setSenderImageLookupsPaused: () => {} }));
vi.mock("../BulkActionBar", () => ({ BulkActionBar: () => null }));
vi.mock("@/hooks/useOpenDraft", () => ({ useOpenDraft: () => m.openDraft }));
vi.mock("@/hooks/useCompose", () => ({ useOutboxList: () => ({ data: undefined }) }));
vi.mock("@/hooks/useSwipeActions", () => ({
  useRowSwipe: () => ({ swipe: undefined, snoozeTarget: null, closeSnooze: () => {}, pickSnooze: () => {} }),
}));

import { SearchResults } from "../SearchResults";

const chips = () => Array.from(document.querySelectorAll('[data-testid="row-folder"]')).map((el) => el.textContent);
const line = (folder: string, uid: number) => document.querySelector(`[data-search-hit="${folder}:${uid}"]`) as HTMLElement;

beforeEach(() => {
  vi.clearAllMocks();
  useUiStore.setState({
    viewMode: "mail",
    activeFolder: "INBOX",
    activeTagId: null,
    selectedMessageUid: null,
    listCursorUid: null,
    listCursorToFirst: false,
    searchActive: true,
    density: "comfortable",
    selectedMessageUids: [],
    bulkSelectMode: false,
  });
  useAuthStore.setState({
    accounts: [{ id: "a1", email: "alice@example.com", imapHost: "", smtpHost: "" }],
    activeAccountId: "a1",
  });
  setMailSources({
    shown: false,
    accounts: new Map([["Work", { label: "Work", full: "Work (alice@work.example.com)", provider: "generic" as const }]]),
    dots: {
      mailbox: { label: "alice@example.com", colour: null },
      deliverFolders: new Set(),
      byAddress: new Map([["alice@work.example.com", "Work"], ["alice@example.com", MAILBOX_SOURCE]]),
    },
  });
});

describe("combined views (#267)", () => {
  it("All Sent lists each message with the account or mailbox it was sent from", () => {
    m.results = [
      hit(3, "shared/team@example.com/Sent", "team@example.com"),
      hit(2, "Sent", "alice@work.example.com"),
      hit(1, "Sent/2019", "alice@example.com"),
    ];
    useUiStore.setState({ searchQuery: "in:all-sent" });
    render(<SearchResults />);
    expect(chips()).toEqual(["Team", "Work", "alice@example.com · 2019"]);
    // The sender is always the user: the rows say whom each message is to.
    expect(within(line("Sent/2019", 1)).getByText("To: Bob")).toBeTruthy();
    // The view is named in the filter chip, not as a folder.
    expect(document.querySelector('[data-testid="search-results-header"]')?.textContent).toContain("All Sent");
  });

  it("other views keep each message's folder", () => {
    m.results = [hit(2, "Sent", "alice@work.example.com")];
    useUiStore.setState({ searchQuery: "is:starred" });
    render(<SearchResults />);
    expect(chips()).toEqual(["Sent"]);
  });

  it("a draft in All Drafts opens in the composer from its own folder; other mail opens in the reading pane", () => {
    m.results = [hit(5, "shared/team@example.com/Drafts", "team@example.com", "\\Seen \\Draft"), hit(4, "Drafts", "alice@example.com", "\\Seen \\Draft")];
    useUiStore.setState({ searchQuery: "in:all-drafts" });
    render(<SearchResults />);
    fireEvent.click(within(line("shared/team@example.com/Drafts", 5)).getByRole("row"));
    expect(m.openDraft).toHaveBeenCalledWith("shared/team@example.com/Drafts", 5);
    fireEvent.click(within(line("Drafts", 4)).getByRole("row"));
    expect(m.openDraft).toHaveBeenLastCalledWith("Drafts", 4);
    expect(useUiStore.getState().selectedMessageUid).toBeNull();

    m.results = [hit(2, "Sent", "alice@work.example.com")];
    useUiStore.setState({ searchQuery: "in:all-sent" });
    render(<SearchResults />);
    fireEvent.click(within(line("Sent", 2)).getByRole("row"));
    expect(useUiStore.getState().activeFolder).toBe("Sent");
    expect(useUiStore.getState().selectedMessageUid).toBe(2);
  });
});
