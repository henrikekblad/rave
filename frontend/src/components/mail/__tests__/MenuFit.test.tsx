import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import type { ReactNode } from "react";
import { fireEvent, render, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useUiStore } from "@/stores/useUiStore";
import { MoveToFolderMenu } from "../MoveToFolderMenu";
import { BulkActionBar } from "../BulkActionBar";

// #185: a Move to menu longer than the window fits in it and scrolls inside,
// opening upwards when the button is near the bottom with more room above.

const FOLDERS = ["INBOX", "Archive", "Trash", "Spam", ...Array.from({ length: 60 }, (_, i) => `Projects/P${i}`)].map((name) => ({
  name,
  id: `id-${name}`,
  attributes: [],
  unread_count: 0,
  total_count: 0,
}));

vi.mock("@/lib/api", async (orig) => ({
  ...(await orig<typeof import("@/lib/api")>()),
  apiPost: async () => ({ failed_uids: [] }),
  apiPatch: async () => ({ failed_uids: [] }),
  apiGet: async () => ({ capabilities: [] }),
}));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: FOLDERS } }) }));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [] } }),
  useBulkAddTag: () => ({ mutate: vi.fn() }),
  useBulkRemoveTag: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/hooks/useSnooze", () => ({ useSnoozedFolder: () => "Snoozed" }));
vi.mock("@/components/mail/SnoozeMenu", () => ({ SnoozePicker: () => null, useSnoozeWithUndo: () => vi.fn(), useUnsnoozeNow: () => vi.fn() }));

function wrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  client.setQueryData(["folders"], { folders: FOLDERS });
  function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
  }
  return Wrapper;
}

/** Every element sits at `top`..`bottom` in a window `height` high. */
function place(top: number, bottom: number, height: number) {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    top, bottom, left: 0, right: 100, width: 100, height: bottom - top, x: 0, y: top, toJSON: () => ({}),
  } as DOMRect);
  vi.stubGlobal("innerHeight", height);
  Object.defineProperty(window, "visualViewport", { configurable: true, value: null });
}

beforeEach(() => {
  useUiStore.setState({
    activeFolder: "INBOX",
    activeYear: null,
    activeSource: null,
    listFilters: [],
    activeTagId: null,
    searchActive: false,
    searchQuery: "",
    conversationView: false,
    selectedMessageUids: [3],
    selectAllMatchingFor: null,
    selectedMessageUid: null,
  });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("Move to menus fit in the window (#185)", () => {
  it("the open message's menu gets a max height to the window's bottom and scrolls inside", () => {
    place(100, 132, 600);
    render(<MoveToFolderMenu currentFolder="INBOX" onMove={vi.fn()} />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Move to..." }));
    const menu = screen.getByTestId("move-to-folder-menu-transition");
    // 600 - 132 - 4 (gap) - 8 (margin)
    expect(menu.style.maxHeight).toBe("456px");
    expect(menu.className).toContain("overflow-y-auto");
    expect(menu.className).toContain("top-full");
    // Every folder is in the menu, the last one too (reached by scrolling it).
    expect(screen.getByRole("button", { name: "Projects/P59" })).toBeTruthy();
  });

  it("opens upwards when the button is near the bottom with more room above", () => {
    place(560, 592, 600);
    render(<MoveToFolderMenu currentFolder="INBOX" onMove={vi.fn()} />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Move to..." }));
    const menu = screen.getByTestId("move-to-folder-menu-transition");
    expect(menu.className).toContain("bottom-full");
    // 560 - 4 - 8
    expect(menu.style.maxHeight).toBe("548px");
  });

  it("follows the window when it is resized", () => {
    place(100, 132, 600);
    render(<MoveToFolderMenu currentFolder="INBOX" onMove={vi.fn()} />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Move to..." }));
    vi.stubGlobal("innerHeight", 900);
    fireEvent(window, new Event("resize"));
    expect(screen.getByTestId("move-to-folder-menu-transition").style.maxHeight).toBe("756px");
  });

  it("the selection bar's Move to folder menu does the same", () => {
    place(40, 64, 500);
    render(<BulkActionBar />, { wrapper: wrapper() });
    fireEvent.click(screen.getByRole("button", { name: "Move to folder" }));
    const menu = screen.getByRole("button", { name: "Projects/P59" }).parentElement!;
    // 500 - 64 - 8 (gap) - 8 (margin)
    expect(menu.style.maxHeight).toBe("420px");
    expect(menu.className).toContain("overflow-y-auto");
    expect(menu.className).toContain("overscroll-contain");
  });
});
