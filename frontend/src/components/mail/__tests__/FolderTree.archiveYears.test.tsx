import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Folder, FolderId } from "@/types/folder";
import { useUiStore } from "@/stores/useUiStore";

const { mockApiGet } = vi.hoisted(() => ({ mockApiGet: vi.fn() }));
vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  apiGet: mockApiGet,
}));

const folder = (name: string, attributes: string[] = []): Folder => ({
  id: `id-${name}` as FolderId,
  name,
  delimiter: "/",
  attributes,
  is_subscribed: true,
  total_count: 0,
  unread_count: 0,
  recent_messages: [],
});
// The archive is the one the server names (role), as for the archive swipe.
const FOLDERS = { folders: [folder("INBOX"), { ...folder("Saved", ["\\Archive"]), role: "archive" as const }, folder("Projects")] };

vi.mock("@/hooks/useFolders", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useFolders")>()),
  useFolders: () => ({ data: FOLDERS, isLoading: false, isError: false, refetch: vi.fn() }),
}));
vi.mock("@/hooks/useQuota", () => ({ useQuota: () => ({ data: undefined }) }));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: () => false }));
vi.mock("@/hooks/useMessages", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useMessages")>()),
  useMoveMessage: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/components/accounts/AccountSwitcher", () => ({ AccountSwitcher: () => null }));
vi.mock("@/components/mail/TagSection", () => ({ TagSection: () => null }));
vi.mock("@/components/mail/SavedSearchSection", () => ({ SavedSearchSection: () => null }));
vi.mock("@/components/shared/OutboxFolderRow", () => ({ OutboxFolderRow: () => null }));

import { FolderTree } from "../FolderTree";

const YEARS = {
  years: [
    { year: 2026, count: 812, unread: 3 },
    { year: 2025, count: 3104, unread: 0 },
  ],
  cached_count: 3916,
  total_count: 3916,
  complete: true,
};

let prefs = { archive_by_year: true };

function renderTree(archiveByYear = true) {
  prefs = { archive_by_year: archiveByYear };
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  queryClient.setQueryData(["folders"], FOLDERS);
  queryClient.setQueryData(["display-preferences"], { archive_by_year: archiveByYear });
  render(createElement(QueryClientProvider, { client: queryClient }, createElement(FolderTree)));
  return queryClient;
}

describe("FolderTree: archive by year", () => {
  beforeEach(() => {
    window.localStorage.clear();
    useUiStore.setState({ activeFolder: "INBOX", activeYear: null, searchQuery: "", searchActive: false });
    mockApiGet.mockImplementation((path: string) =>
      path.startsWith("/folders/id-Saved/years")
        ? Promise.resolve(YEARS)
        : path === "/settings/display"
          ? Promise.resolve(prefs)
          : new Promise(() => {}),
    );
  });
  afterEach(() => mockApiGet.mockReset());

  it("lists the archive's years under it, collapsed until opened, and only there", async () => {
    renderTree();
    // Collapsed: no years asked for or shown.
    expect(screen.queryByRole("group")).toBeNull();
    const yearCalls = () => mockApiGet.mock.calls.filter(([path]) => String(path).includes("/years"));
    expect(yearCalls()).toHaveLength(0);

    // Only the archive can be expanded (no other folder has children).
    const expand = screen.getAllByRole("button", { name: "Expand folder" });
    expect(expand).toHaveLength(1);
    fireEvent.click(expand[0]);

    const group = await screen.findByRole("group", { name: "Years in Saved" });
    const years = within(group).getAllByRole("button");
    expect(years.map((b) => b.getAttribute("data-year"))).toEqual(["2026", "2025"]);
    expect(years[0].getAttribute("aria-label")).toBe("2026, 812 messages, 3 unread");
    expect(years[1].getAttribute("aria-label")).toBe("2025, 3,104 messages");
    expect(screen.getAllByRole("group")).toHaveLength(1);
    // Right below the archive row, before the next folder.
    const order = screen.getAllByRole("button").map((b) => b.textContent ?? "");
    const archiveAt = order.findIndex((t) => t.startsWith("Saved"));
    expect(order[archiveAt + 2]).toContain("2026");
    expect(yearCalls()[0][0]).toMatch(/^\/folders\/id-Saved\/years\?tz_offset=-?\d+$/);
  });

  it("clicking a year opens that year of the archive", async () => {
    renderTree();
    fireEvent.click(screen.getByRole("button", { name: "Expand folder" }));
    fireEvent.click(await screen.findByRole("button", { name: /^2025,/ }));
    const s = useUiStore.getState();
    expect(s.activeFolder).toBe("Saved");
    expect(s.activeYear).toBe(2025);
    expect(screen.getByRole("button", { name: /^2025,/ }).getAttribute("aria-current")).toBe("page");

    // The archive row itself shows the whole folder again.
    fireEvent.click(screen.getByRole("button", { name: /^Saved/ }));
    expect(useUiStore.getState().activeYear).toBeNull();
  });

  it("an open year (a link, Back) shows the years without expanding by hand", async () => {
    useUiStore.setState({ activeFolder: "Saved", activeYear: 2026 });
    renderTree();
    expect(await screen.findByRole("group", { name: "Years in Saved" })).toBeDefined();
  });

  it("is hidden when the setting is off", () => {
    useUiStore.setState({ activeFolder: "Saved", activeYear: 2025 });
    renderTree(false);
    expect(screen.queryByRole("button", { name: "Expand folder" })).toBeNull();
    expect(screen.queryByRole("group")).toBeNull();
    // Switched off while a year was open: the whole folder.
    expect(useUiStore.getState().activeYear).toBeNull();
    expect(useUiStore.getState().activeFolder).toBe("Saved");
  });

  it("says when the counts are not complete yet", async () => {
    const incomplete = { ...YEARS, cached_count: 3916, total_count: 40000, complete: false };
    mockApiGet.mockImplementation((path: string) => path.endsWith("/sources") ? new Promise(() => {}) : Promise.resolve(path.includes("/years") ? incomplete : prefs));
    renderTree();
    fireEvent.click(screen.getByRole("button", { name: "Expand folder" }));
    expect((await screen.findByRole("status")).textContent).toBe("Still syncing: 3,916 of 40,000 messages counted");
  });

  it("refreshes the counts when the archive's lists are invalidated (a move, a WebSocket event)", async () => {
    const queryClient = renderTree();
    fireEvent.click(screen.getByRole("button", { name: "Expand folder" }));
    await screen.findByRole("group");
    const after = { ...YEARS, years: [{ year: 2026, count: 813, unread: 4 }, YEARS.years[1]] };
    mockApiGet.mockImplementation((path: string) => path.endsWith("/sources") ? new Promise(() => {}) : Promise.resolve(path.includes("/years") ? after : prefs));
    await act(() => queryClient.invalidateQueries({ queryKey: ["messages", "Saved"] }));
    await waitFor(() => expect(screen.getByRole("button", { name: /^2026,/ }).getAttribute("aria-label")).toBe("2026, 813 messages, 4 unread"));
  });
});
