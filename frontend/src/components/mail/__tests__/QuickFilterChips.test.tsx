import { fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { mockApiGet, setting } = vi.hoisted(() => ({ mockApiGet: vi.fn(), setting: { value: null as string | null } }));
vi.mock("@/lib/api", () => ({ apiGet: mockApiGet, apiPost: vi.fn(), apiPatch: vi.fn(), apiDelete: vi.fn() }));
vi.mock("@/lib/ws-context", () => ({ useWsStatus: () => ({ status: "connected", failCount: 0 }) }));
// The chips chosen in Settings → Reading (`quick_filters`): null = all.
vi.mock("@/hooks/useShownQuickFilters", async () => {
  const { parseQuickFilterSetting } = await import("@/lib/quickFilters");
  return { useShownQuickFilters: () => parseQuickFilterSetting(setting.value) };
});

import { QuickFilterChips, SearchQuickFilterChips } from "../QuickFilterChips";
import { useMessages } from "@/hooks/useMessages";
import { useListScope } from "@/hooks/useFolderSources";
import { useUiStore } from "@/stores/useUiStore";
import { viewToHash, DEFAULT_VIEW } from "@/lib/urlState";
import { renderWithIntl } from "@/test/intl";

const FOLDERS = { folders: [{ id: "id-INBOX", name: "INBOX", delimiter: "/", attributes: [], is_subscribed: true, total_count: 0, unread_count: 0, recent_messages: [] }] };

const chip = (name: string) => screen.getByRole("button", { name });
const chipNames = () => screen.queryAllByRole("button").filter((b) => b.dataset.filter).map((b) => b.dataset.filter);

describe("quick filter chips, as chosen in the settings", () => {
  beforeEach(() => useUiStore.getState().setActiveFolder("INBOX"));
  afterEach(() => {
    setting.value = null;
  });

  it("no row at all when switched off (no chips chosen)", () => {
    setting.value = "";
    const { container } = render(createElement(QuickFilterChips));
    expect(container.innerHTML).toBe("");
    expect(screen.queryByRole("toolbar")).toBeNull();
  });

  it("ends with what the list puts there (Empty trash), kept when no chips are chosen", () => {
    setting.value = "flagged";
    const { unmount } = render(<QuickFilterChips trailing={<button>Empty trash</button>} />);
    const row = screen.getByRole("toolbar");
    expect(row.lastElementChild?.textContent).toBe("Empty trash");
    expect(chipNames()).toEqual(["flagged"]);
    unmount();
    setting.value = "";
    render(<QuickFilterChips trailing={<button>Empty trash</button>} />);
    expect(chipNames()).toEqual([]);
    expect(screen.getByRole("button", { name: "Empty trash" })).toBeDefined();
  });

  it("only the chosen chips", () => {
    setting.value = "flagged,attachments";
    render(createElement(QuickFilterChips));
    expect(chipNames()).toEqual(["flagged", "attachments"]);
  });

  it("a filter that is on keeps its chip, so it can be cleared, even when hidden", () => {
    setting.value = "";
    useUiStore.getState().setListFilters(["unread"]); // e.g. from the URL's filter=unread
    render(createElement(QuickFilterChips));
    expect(chipNames()).toEqual(["unread"]);
    expect(chip("Unread").getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(chip("Unread"));
    expect(useUiStore.getState().listFilters).toEqual([]);
    expect(screen.queryByRole("toolbar")).toBeNull();
  });

  it("each chip's hint names its search operator, set as code", () => {
    render(createElement(QuickFilterChips));
    const description = (name: string) => document.getElementById(chip(name).getAttribute("aria-describedby") ?? "")?.textContent;
    expect(description("Starred")).toBe("Same as is:starred in search");
    expect(description("Unread")).toBe("Same as is:unread in search");
    expect(screen.queryByTestId("quick-filter-hint")).toBeNull();
    fireEvent.mouseEnter(chip("Attachments"));
    const hint = screen.getByTestId("quick-filter-hint");
    expect(hint.textContent).toBe("Same as has:attachment in search");
    expect(hint.querySelector("code")?.textContent).toBe("has:attachment");
    fireEvent.mouseLeave(chip("Attachments"));
    expect(screen.queryByTestId("quick-filter-hint")).toBeNull();
  });

  it("the hint in another language", () => {
    renderWithIntl(createElement(QuickFilterChips), { locale: "sv" });
    fireEvent.mouseEnter(screen.getByRole("button", { name: "Stjärnmärkta" }));
    const hint = screen.getByTestId("quick-filter-hint");
    expect(hint.textContent).toBe("Samma som is:starred i sökningen");
    expect(hint.querySelector("code")?.textContent).toBe("is:starred");
  });
});

describe("quick filter chips over search results", () => {
  beforeEach(() => {
    useUiStore.getState().setSearchQuery("invoice is:starred");
    useUiStore.getState().setSearchActive(true);
  });
  afterEach(() => {
    setting.value = null;
    useUiStore.getState().clearSearch();
  });

  it("follow the query's operators, and toggling writes them into the query", () => {
    render(createElement(SearchQuickFilterChips));
    expect(["Unread", "Starred", "Attachments"].map((n) => chip(n).getAttribute("aria-pressed"))).toEqual(["false", "true", "false"]);

    fireEvent.click(chip("Attachments"));
    expect(useUiStore.getState().searchQuery).toBe("invoice is:starred has:attachment");
    expect(chip("Attachments").getAttribute("aria-pressed")).toBe("true");

    fireEvent.click(chip("Starred"));
    expect(useUiStore.getState().searchQuery).toBe("invoice has:attachment");
    fireEvent.click(chip("Unread"));
    expect(useUiStore.getState().searchQuery).toBe("invoice has:attachment is:unread");

    fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(useUiStore.getState().searchQuery).toBe("invoice");
    expect(useUiStore.getState().searchActive).toBe(true);
  });

  it("is:flagged, typed by hand, is the Starred chip", () => {
    useUiStore.getState().setSearchQuery("is:flagged from:ann");
    render(createElement(SearchQuickFilterChips));
    expect(chip("Starred").getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(chip("Starred"));
    expect(useUiStore.getState().searchQuery).toBe("from:ann");
  });

  it("taking the last operator out of a query of only operators ends the search", () => {
    useUiStore.getState().setSearchQuery("is:unread");
    render(createElement(SearchQuickFilterChips));
    fireEvent.click(chip("Unread"));
    expect(useUiStore.getState().searchQuery).toBe("");
    expect(useUiStore.getState().searchActive).toBe(false);
  });

  it("show the chosen chips, plus one whose operator is in the query", () => {
    setting.value = "unread";
    render(createElement(SearchQuickFilterChips));
    expect(chipNames()).toEqual(["unread", "flagged"]);
  });

  it("no row when switched off and no operator in the query", () => {
    setting.value = "";
    useUiStore.getState().setSearchQuery("invoice");
    render(createElement(SearchQuickFilterChips));
    expect(screen.queryByRole("toolbar")).toBeNull();
  });
});

describe("quick filter chips", () => {
  beforeEach(() => useUiStore.getState().setActiveFolder("INBOX"));
  afterEach(() => mockApiGet.mockReset());

  it("toggle the filters on and off, and one button clears them", () => {
    render(createElement(QuickFilterChips));
    const chip = (name: string) => screen.getByRole("button", { name });
    expect(screen.getByRole("toolbar", { name: "Quick filters" })).toBeDefined();
    expect(["Unread", "Starred", "Attachments"].map((n) => chip(n).getAttribute("aria-pressed"))).toEqual(["false", "false", "false"]);
    expect(screen.queryByRole("button", { name: "Clear filters" })).toBeNull();

    fireEvent.click(chip("Attachments"));
    fireEvent.click(chip("Unread"));
    expect(useUiStore.getState().listFilters).toEqual(["unread", "attachments"]);
    expect(chip("Unread").getAttribute("aria-pressed")).toBe("true");
    expect(chip("Starred").getAttribute("aria-pressed")).toBe("false");

    fireEvent.click(chip("Unread"));
    expect(useUiStore.getState().listFilters).toEqual(["attachments"]);
    fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(useUiStore.getState().listFilters).toEqual([]);
  });

  it("are kept in the URL with the account shown", () => {
    const s = useUiStore.getState();
    s.setActiveSource("INBOX", "3");
    useUiStore.getState().toggleListFilter("flagged");
    const st = useUiStore.getState();
    expect(viewToHash({ ...DEFAULT_VIEW, folder: st.activeFolder, source: st.activeSource, filters: st.listFilters })).toBe(
      "#/mail/INBOX?source=3&filter=flagged",
    );
  });

  it("filter the list on the server, a new list per combination", async () => {
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    queryClient.setQueryData(["folders"], FOLDERS);
    mockApiGet.mockImplementation((path: string) =>
      Promise.resolve(path === "/folders" ? FOLDERS : { messages: [], total_count: 0, page: 0, per_page: 50, syncing: false }),
    );
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client: queryClient }, children);
    useUiStore.getState().setActiveSource("INBOX", "direct");
    const { rerender } = renderHook(() => useMessages("INBOX", useListScope()), { wrapper });
    await waitFor(() => expect(mockApiGet).toHaveBeenCalledWith("/folders/id-INBOX/messages?page=0&per_page=50&source=direct"));

    useUiStore.getState().toggleListFilter("unread");
    rerender();
    await waitFor(() =>
      expect(mockApiGet).toHaveBeenCalledWith("/folders/id-INBOX/messages?page=0&per_page=50&source=direct&unread=1"),
    );
    expect(queryClient.getQueryData(["messages", "INBOX", "view", "|direct|unread"])).toBeDefined();
  });
});
