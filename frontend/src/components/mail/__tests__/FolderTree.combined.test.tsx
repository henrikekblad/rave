import { fireEvent, render, screen, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { Folder, FolderId } from "@/types/folder";
import type { SharedFolder } from "@/types/generated/SharedFolder";
import { useUiStore } from "@/stores/useUiStore";
import { useAuthStore } from "@/stores/useAuthStore";

vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  apiGet: () => new Promise(() => {}),
}));

const folder = (name: string, shared?: SharedFolder): Folder => ({
  id: `id-${name}` as FolderId,
  name,
  delimiter: "/",
  attributes: [],
  is_subscribed: true,
  total_count: 0,
  unread_count: 0,
  recent_messages: [],
  ...(shared ? { shared } : {}),
});
const team = (kind?: string): SharedFolder => ({ mailbox_id: 3, mailbox_name: "Team", rights: "send", ...(kind ? { kind } : {}) });
const family = (kind?: string): SharedFolder => ({ mailbox_id: 4, mailbox_name: "Family", rights: "read", ...(kind ? { kind } : {}) });
const FOLDERS = {
  folders: [
    folder("INBOX"),
    { ...folder("Sent"), attributes: ["\\Sent"], unread_count: 1 },
    { ...folder("Drafts"), attributes: ["\\Drafts"], total_count: 2 },
    { ...folder("Archive"), attributes: ["\\Archive"] },
    folder("Projects"),
    folder("shared/team@example.com", team("inbox")),
    { ...folder("shared/team@example.com/Sent", team("sent")), unread_count: 2 },
    { ...folder("shared/team@example.com/Drafts", team("drafts")), total_count: 1 },
    folder("shared/team@example.com/Customers", team()),
    folder("shared/family@example.com", family("inbox")),
    folder("shared/family@example.com/Trips", family()),
  ],
};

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

function renderTree() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  queryClient.setQueryData(["folders"], FOLDERS);
  queryClient.setQueryData(["display-preferences"], {});
  render(createElement(QueryClientProvider, { client: queryClient }, createElement(FolderTree)));
}

describe("FolderTree: All Sent, All Drafts, All Archive (#267)", () => {
  beforeEach(() => {
    window.localStorage.clear();
    useUiStore.getState().setActiveFolder("INBOX");
    useUiStore.setState({ searchQuery: "", searchActive: false });
    useAuthStore.setState({
      accounts: [{ id: "a1", email: "bob@example.com", imapHost: "", smtpHost: "" }],
      activeAccountId: "a1",
    });
  });

  it("lists a combined entry under the inbox only for a kind more than one mailbox has, with its count", () => {
    renderTree();
    const group = screen.getByRole("group", { name: "Across mailboxes" });
    const entries = within(group).getAllByRole("button");
    expect(entries.map((b) => b.dataset.combined)).toEqual(["sent", "drafts"]);
    // Right after the inbox, before the user's own Sent.
    const all = screen.getAllByRole("button").map((b) => b.dataset.combined ?? b.textContent);
    expect(all.indexOf("sent")).toBeGreaterThan(all.findIndex((t) => t?.startsWith("Inbox")));
    expect(all.indexOf("sent")).toBeLessThan(all.findIndex((t) => t?.startsWith("Sent")));
    expect(entries[0].getAttribute("aria-label")).toBe("All Sent, 3 unread");
    expect(entries[1].getAttribute("aria-label")).toBe("All Drafts, 3 drafts");
    expect(entries[0].getAttribute("title")).toBe("From Sent, Team / Sent");
    // The user's own archive only: no All Archive.
    expect(within(group).queryByText("All Archive")).toBeNull();
  });

  it("opens the combined view as a search listed like a folder, and shows it open", () => {
    renderTree();
    fireEvent.click(screen.getByRole("button", { name: /^All Sent/ }));
    const ui = useUiStore.getState();
    expect([ui.searchQuery, ui.searchActive, ui.listCursorToFirst]).toEqual(["in:all-sent", true, true]);
    expect(screen.getByRole("button", { name: /^All Sent/ }).getAttribute("aria-current")).toBe("page");
  });
});
