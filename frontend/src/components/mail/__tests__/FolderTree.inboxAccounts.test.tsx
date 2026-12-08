import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Folder, FolderId } from "@/types/folder";
import type { FolderSourcesResponse } from "@/types/generated/FolderSourcesResponse";
import { useUiStore } from "@/stores/useUiStore";
import { useAuthStore } from "@/stores/useAuthStore";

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
const FOLDERS = { folders: [folder("INBOX"), folder("Sent", ["\\Sent"]), folder("Projects")] };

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

const SOURCES: FolderSourcesResponse = {
  accounts: [
    { id: 3, name: "Gmail", username: "personal@gmail.com", auth: "google", host: "imap.gmail.com", unread: 4 },
    { id: 5, name: "", username: "me@work.example", auth: "password", host: "mail.work.example", unread: 0 },
  ],
  direct_unread: 12,
  unknown: 0,
};

let sources: FolderSourcesResponse = SOURCES;

function renderTree(prefs: Record<string, unknown> = { archive_by_year: true }) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  queryClient.setQueryData(["folders"], FOLDERS);
  queryClient.setQueryData(["display-preferences"], prefs);
  render(createElement(QueryClientProvider, { client: queryClient }, createElement(FolderTree)));
  return queryClient;
}

describe("FolderTree: per-account inbox", () => {
  beforeEach(() => {
    window.localStorage.clear();
    sources = SOURCES;
    useUiStore.getState().setActiveFolder("INBOX");
    useUiStore.setState({ searchQuery: "", searchActive: false });
    useAuthStore.setState({
      accounts: [{ id: "a1", email: "me@mailbox.example", imapHost: "", smtpHost: "" }],
      activeAccountId: "a1",
    });
    mockApiGet.mockImplementation((path: string) =>
      path === "/folders/id-INBOX/sources"
        ? Promise.resolve(sources)
        : path === "/settings/display"
          ? Promise.resolve({ archive_by_year: true })
          : new Promise(() => {}),
    );
  });
  afterEach(() => mockApiGet.mockReset());

  it("lists the mailbox's own mail and each account under the inbox, collapsed until opened", async () => {
    renderTree();
    const expand = await screen.findByRole("button", { name: "Expand folder" });
    expect(screen.queryByRole("group")).toBeNull();
    fireEvent.click(expand);

    const group = await screen.findByRole("group", { name: "Inbox by account" });
    const rows = within(group).getAllByRole("button");
    expect(rows.map((b) => b.getAttribute("data-source"))).toEqual(["3", "5", "direct"]);
    // Gmail, the other account's domain, then "Other" (the mailbox's own mail), with unread counts.
    expect(rows.map((b) => b.getAttribute("aria-label"))).toEqual([
      "Gmail, 4 unread",
      "work.example",
      "Other, 12 unread",
    ]);
    expect(rows[0].querySelector("[data-provider='google']")).not.toBeNull();
    // The mailbox's address is in the tooltip.
    expect(rows[2].textContent).toBe("Other12");
    expect(rows[2].getAttribute("title")).toBe("Mail to me@mailbox.example that did not come through a connected account");
    // Remembered on this device.
    expect(window.localStorage.getItem("rav-inbox-accounts-open")).toBe("1");
    fireEvent.click(screen.getByRole("button", { name: "Collapse folder" }));
    expect(screen.queryByRole("group")).toBeNull();
    expect(window.localStorage.getItem("rav-inbox-accounts-open")).toBe("0");
  });

  it("never shows two accounts alike: two Gmail accounts by their addresses, a given name as typed (#5)", async () => {
    window.localStorage.setItem("rav-inbox-accounts-open", "1");
    sources = {
      ...SOURCES,
      accounts: [
        { id: 3, name: "Gmail", username: "personal@gmail.com", auth: "google", host: "imap.gmail.com", unread: 0 },
        { id: 4, name: "Gmail", username: "family@gmail.com", auth: "google", host: "imap.gmail.com", unread: 0 },
        { id: 5, name: "me@work.example", username: "me@work.example", auth: "password", host: "mail.work.example", unread: 0 },
        { id: 6, name: "Club", username: "me@club.example", auth: "password", host: "mail.club.example", unread: 0 },
      ],
    };
    renderTree();
    const group = await screen.findByRole("group", { name: "Inbox by account" });
    const rows = within(group).getAllByRole("button");
    expect(rows.map((b) => b.getAttribute("aria-label"))).toEqual([
      "personal@gmail.com",
      "family@gmail.com",
      "me@work.example",
      "Club",
      "Other, 12 unread",
    ]);
    expect(rows[3].getAttribute("title")).toBe("Club (me@club.example)");
  });

  it("starts open when it was left open", async () => {
    window.localStorage.setItem("rav-inbox-accounts-open", "1");
    renderTree();
    expect(await screen.findByRole("group", { name: "Inbox by account" })).toBeDefined();
  });

  it("clicking an account opens the inbox filtered to it; the inbox row shows all of it again", async () => {
    window.localStorage.setItem("rav-inbox-accounts-open", "1");
    useUiStore.getState().toggleListFilter("unread");
    renderTree();
    fireEvent.click(await screen.findByRole("button", { name: "Gmail, 4 unread" }));
    expect(useUiStore.getState()).toMatchObject({ activeFolder: "INBOX", activeSource: "3", activeYear: null, listFilters: [] });
    expect(screen.getByRole("button", { name: "Gmail, 4 unread" }).getAttribute("aria-current")).toBe("page");
    fireEvent.click(screen.getByRole("button", { name: /^Other/ }));
    expect(useUiStore.getState().activeSource).toBe("direct");

    // The chevron folds the accounts even while one is open; the list keeps it.
    fireEvent.click(screen.getByRole("button", { name: "Collapse folder" }));
    expect(screen.queryByRole("group")).toBeNull();
    expect(useUiStore.getState().activeSource).toBe("direct");

    fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
    expect(useUiStore.getState().activeSource).toBeNull();
  });

  it("an open account (a link, Back) shows the entries without expanding by hand", async () => {
    useUiStore.getState().setActiveSource("INBOX", "5");
    renderTree();
    const group = await screen.findByRole("group", { name: "Inbox by account" });
    expect(within(group).getByRole("button", { name: "work.example" }).getAttribute("aria-current")).toBe("page");
  });

  it("shows no accounts when switched off in the settings, and leaves an open one for the whole inbox", async () => {
    useUiStore.getState().setActiveSource("INBOX", "3");
    renderTree({ archive_by_year: true, inbox_by_account: false });
    await waitFor(() => expect(useUiStore.getState().activeSource).toBeNull());
    expect(useUiStore.getState().activeFolder).toBe("INBOX");
    expect(screen.queryByRole("button", { name: "Expand folder" })).toBeNull();
    expect(screen.queryByRole("group")).toBeNull();
    expect(mockApiGet).not.toHaveBeenCalledWith("/folders/id-INBOX/sources");
  });

  it("has no expander without connected accounts delivering into the inbox", async () => {
    sources = { accounts: [], direct_unread: 3, unknown: 0 };
    renderTree();
    await waitFor(() => expect(mockApiGet).toHaveBeenCalledWith("/folders/id-INBOX/sources"));
    expect(screen.queryByRole("button", { name: "Expand folder" })).toBeNull();
  });

  it("says while older mail is still being sorted, and follows the counts", async () => {
    window.localStorage.setItem("rav-inbox-accounts-open", "1");
    sources = { ...SOURCES, unknown: 2500 };
    const queryClient = renderTree();
    expect((await screen.findByRole("status")).textContent).toBe("Sorting older mail by account: 2,500 left");
    sources = { ...SOURCES, accounts: [{ ...SOURCES.accounts[0], unread: 5 }, SOURCES.accounts[1]], unknown: 0 };
    await act(() => queryClient.invalidateQueries({ queryKey: ["messages", "INBOX"] }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Gmail, 5 unread" })).toBeDefined());
    expect(screen.queryByRole("status")).toBeNull();
  });
});
