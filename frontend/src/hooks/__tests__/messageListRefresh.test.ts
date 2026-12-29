import { act, renderHook, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createElement, type ReactNode } from "react";

const { mockApiGet } = vi.hoisted(() => ({ mockApiGet: vi.fn() }));

vi.mock("@/lib/api", () => ({ apiGet: mockApiGet }));
vi.mock("@/lib/ws-context", () => ({
  useWsStatus: () => ({ status: "connected", failCount: 0 }),
}));

import { useMessages } from "../useMessages";
import { useFolders } from "../useFolders";
import { useUiStore } from "@/stores/useUiStore";

// Each answer mints a new folder token per row, as the server does.
let minted = 0;
let newMail = false;
const row = (uid: number) => ({ uid, folder_id: `token-${++minted}`, folder_name: "INBOX", subject: `S${uid}`, thread_count: 1, unread_count: 0, flags: "" });

function serverList() {
  const uids = newMail ? [4, 3, 2, 1] : [3, 2, 1];
  return { messages: uids.map(row), total_count: uids.length, page: 0, per_page: 50, syncing: false, folder_unread: 0 };
}

const FOLDERS = {
  folders: [{ id: "inbox-id", name: "INBOX", delimiter: "/", attributes: [], is_subscribed: true, total_count: 3, unread_count: 0, recent_messages: [] }],
};

describe("message list refresh", () => {
  beforeEach(() => {
    useUiStore.setState({ conversationView: true });
    newMail = false;
    mockApiGet.mockImplementation(async (url: string) => (url.startsWith("/folders?") || url === "/folders" ? FOLDERS : serverList()));
  });
  afterEach(() => {
    mockApiGet.mockReset();
  });

  it("keeps the rows that did not change as the same objects, whatever their new tokens", async () => {
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 60_000 } } });
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client: queryClient }, children);
    const { result } = renderHook(() => ({ folders: useFolders(), list: useMessages("INBOX") }), { wrapper });
    await waitFor(() => expect(result.current.list.data?.pages[0].messages).toHaveLength(3));
    const before = result.current.list.data!;

    // Nothing new: the very same list.
    await act(() => result.current.list.refetch());
    expect(result.current.list.data).toBe(before);

    // New mail: one new row, the others as they were.
    newMail = true;
    await act(() => result.current.list.refetch());
    await waitFor(() => expect(result.current.list.data!.pages[0].messages.map((m) => m.uid)).toEqual([4, 3, 2, 1]));
    const rows = result.current.list.data!.pages[0].messages;
    rows.slice(1).forEach((m, i) => expect(m).toBe(before.pages[0].messages[i]));
  });
});
