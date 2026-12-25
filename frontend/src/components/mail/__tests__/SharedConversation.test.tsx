import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement, type ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { Folder, FolderId } from "@/types/folder";
import type { SharedFolder } from "@/types/generated/SharedFolder";
import { useAuthStore } from "@/stores/useAuthStore";
import { useUiStore } from "@/stores/useUiStore";
import { sharedKeys } from "@/lib/sharedConversations";

const apiGet = vi.fn();
const apiPost = vi.fn();
vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  apiGet: (...a: unknown[]) => apiGet(...a),
  apiPost: (...a: unknown[]) => apiPost(...a),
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
const SUPPORT = "shared/support@example.com";
const FOLDERS = {
  folders: [
    folder("INBOX"),
    folder(SUPPORT, { mailbox_id: 7, mailbox_name: "Support", rights: "send", kind: "inbox" }),
    folder("shared/family@example.com", { mailbox_id: 8, mailbox_name: "Family", rights: "read", kind: "inbox" }),
  ],
};
vi.mock("@/hooks/useFolders", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useFolders")>()),
  useFolders: () => ({ data: FOLDERS, isLoading: false, isError: false, refetch: vi.fn() }),
}));

import { AssignPickerHost, AssignedFilterChips, SharedConversationBar, SharedRowChips, SharedRowsProvider, openAssignPicker } from "../SharedConversation";
import { applySharedMailboxEvent } from "@/hooks/useSharedConversations";

let queryClient: QueryClient;
function wrap(ui: ReactNode) {
  return render(createElement(QueryClientProvider, { client: queryClient }, ui));
}

const CONVERSATIONS = {
  conversations: [
    { thread: "<a@example.com>", assigned: { assignee: "alice@example.com", assigned_by: "bob@example.com", assigned_at: 1 }, answers: [] },
    {
      thread: "<b@example.com>",
      answers: [
        { thread_id: "<b@example.com>", in_reply_to: "<b@example.com>", member: "carol@example.com", answered_at: 3 },
        { thread_id: "<b@example.com>", in_reply_to: "<b2@example.com>", member: "bob@example.com", answered_at: 2 },
      ],
    },
  ],
  rows: [{ uid: 5, thread: "<a@example.com>" }],
};

describe("shared mailbox conversations", () => {
  beforeEach(() => {
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    queryClient.setQueryData(["folders"], FOLDERS);
    apiGet.mockReset();
    apiPost.mockReset();
    apiGet.mockImplementation((path: string) => {
      if (path.endsWith("/presence")) return Promise.resolve({ people: [{ login: "bob@example.com", thread: "<a@example.com>", state: "replying" }, { login: "alice@example.com", thread: "<a@example.com>", state: "viewing" }], heartbeat_secs: 15 });
      if (path.endsWith("/members")) return Promise.resolve({ members: [{ login: "alice@example.com", role: "send" }, { login: "bob@example.com", role: "send" }, { login: "carol@example.com", role: "read" }] });
      return Promise.reject(new Error(path));
    });
    apiPost.mockImplementation((path: string, body: Record<string, unknown>) => {
      if (path.endsWith("/conversations")) return Promise.resolve(CONVERSATIONS);
      if (path.endsWith("/presence")) return Promise.resolve({ people: [], heartbeat_secs: 15 });
      if (path.endsWith("/presence/leave")) return Promise.resolve({ people: [], heartbeat_secs: 15 });
      if (path === "/shared-mailboxes/assign") return Promise.resolve({ mailbox_id: 7, threads: ["<a@example.com>"], assignee: body.assignee });
      return Promise.reject(new Error(path));
    });
    useAuthStore.setState({ accounts: [{ id: "a1", email: "alice@example.com", imapHost: "", smtpHost: "" }], activeAccountId: "a1" });
    useUiStore.getState().setActiveFolder(SUPPORT);
    useAssignReset();
  });

  function useAssignReset() {
    act(() => {
      useUiStore.getState().setListAssigned(null);
    });
  }

  it("shows on rows who it is assigned to, who answered and who else is in it", async () => {
    const rows = [{ thread_key: "<a@example.com>" }, { thread_key: "<b@example.com>" }, { thread_key: "<c@example.com>" }];
    wrap(
      <SharedRowsProvider folder={SUPPORT} rows={rows}>
        <div data-testid="a"><SharedRowChips threadKey="<a@example.com>" /></div>
        <div data-testid="b"><SharedRowChips threadKey="<b@example.com>" /></div>
        <div data-testid="c"><SharedRowChips threadKey="<c@example.com>" /></div>
      </SharedRowsProvider>,
    );
    // One request for the page's conversations, by thread key.
    await waitFor(() => expect(screen.getByTestId("a").textContent).toContain("Me"));
    expect(apiPost).toHaveBeenCalledWith("/shared-mailboxes/7/conversations", { threads: ["<a@example.com>", "<b@example.com>", "<c@example.com>"] });
    // Bob writes a reply (the user herself is left out).
    const mark = screen.getByTestId("a").querySelector("[data-testid=presence-mark]")!;
    expect(mark.getAttribute("data-state")).toBe("replying");
    expect(mark.getAttribute("title")).toBe("bob is writing a reply");
    // Answered by the latest first, with the count of the others.
    expect(screen.getByTestId("b").querySelector("[data-testid=answered-chip]")!.textContent).toBe("carol +1");
    expect(screen.getByTestId("c").textContent).toBe("");
  });

  it("draws nothing for the user's own folders", () => {
    wrap(
      <SharedRowsProvider folder="INBOX" rows={[{ thread_key: "<a@example.com>" }]}>
        <div data-testid="a"><SharedRowChips threadKey="<a@example.com>" /></div>
        <AssignedFilterChips folder="INBOX" />
      </SharedRowsProvider>,
    );
    expect(screen.getByTestId("a").textContent).toBe("");
    expect(screen.queryByTestId("assigned-filter")).toBeNull();
    expect(apiPost).not.toHaveBeenCalled();
  });

  it("the reading pane shows the open conversation, counts as reading it, and assigns it", async () => {
    wrap(
      <>
        <SharedConversationBar folder={SUPPORT} uid={5} />
        <AssignPickerHost />
      </>,
    );
    await waitFor(() => expect(screen.getByTestId("assigned-to").textContent).toBe("Assigned to you"));
    expect(apiPost).toHaveBeenCalledWith("/shared-mailboxes/7/conversations", { folder_id: `id-${SUPPORT}`, uids: [5] });
    // This window says it has the conversation open.
    await waitFor(() =>
      expect(apiPost).toHaveBeenCalledWith("/shared-mailboxes/7/presence", expect.objectContaining({ thread: "<a@example.com>", state: "viewing" })),
    );
    fireEvent.click(screen.getByRole("button", { name: "Assign" }));
    const picker = await screen.findByTestId("assign-picker");
    // Members who can edit, the user first as "Assign to me"; Carol only reads.
    await waitFor(() => expect(picker.textContent).toContain("bob@example.com"));
    expect(picker.textContent).not.toContain("carol@example.com");
    fireEvent.click(screen.getByRole("menuitem", { name: /^bob/ }));
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith("/shared-mailboxes/assign", { folder_id: `id-${SUPPORT}`, uids: [5], assignee: "bob@example.com" }));
    await waitFor(() => expect(screen.queryByTestId("assign-picker")).toBeNull());
  });

  it("is only offered where the user can edit", () => {
    expect(openAssignPicker("shared/family@example.com", [1], false)).toBe(false);
    expect(openAssignPicker(SUPPORT, [], true)).toBe(false);
    expect(openAssignPicker(SUPPORT, [1, 2], true)).toBe(true);
  });

  it("filters the list by Assigned to me and Unassigned", () => {
    wrap(<AssignedFilterChips folder={SUPPORT} />);
    fireEvent.click(screen.getByRole("button", { name: /Assigned to me/ }));
    expect(useUiStore.getState().listAssigned).toBe("me");
    fireEvent.click(screen.getByRole("button", { name: /Unassigned/ }));
    expect(useUiStore.getState().listAssigned).toBe("none");
    fireEvent.click(screen.getByRole("button", { name: /Unassigned/ }));
    expect(useUiStore.getState().listAssigned).toBeNull();
    // Another folder: all of it again.
    useUiStore.getState().setListAssigned("me");
    useUiStore.getState().setActiveFolder("INBOX");
    expect(useUiStore.getState().listAssigned).toBeNull();
  });

  it("follows the WebSocket: presence replaced, assignments loaded again", () => {
    queryClient.setQueryData(sharedKeys.presence(7), { people: [], heartbeat_secs: 20 });
    applySharedMailboxEvent(queryClient, { type: "SharedPresence", data: { mailbox_id: 7, people: [{ login: "bob@example.com", thread: "<a@example.com>", state: "viewing" }] } });
    expect(queryClient.getQueryData(sharedKeys.presence(7))).toEqual({ people: [{ login: "bob@example.com", thread: "<a@example.com>", state: "viewing" }], heartbeat_secs: 20 });
    queryClient.setQueryData([...sharedKeys.conversations(7), "k"], new Map());
    queryClient.setQueryData(["messages", SUPPORT, "view", "||assigned:me"], { pages: [] });
    queryClient.setQueryData(["messages", SUPPORT], { pages: [] });
    applySharedMailboxEvent(queryClient, { type: "SharedConversations", data: { mailbox_id: 7, threads: ["<a@example.com>"] } });
    expect(queryClient.getQueryState([...sharedKeys.conversations(7), "k"])?.isInvalidated).toBe(true);
    expect(queryClient.getQueryState(["messages", SUPPORT, "view", "||assigned:me"])?.isInvalidated).toBe(true);
    // The whole folder's list is not refetched for an assignment.
    expect(queryClient.getQueryState(["messages", SUPPORT])?.isInvalidated).toBe(false);
  });
});
