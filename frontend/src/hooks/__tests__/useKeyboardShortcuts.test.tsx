import { renderHook, act } from "@testing-library/react";
import { beforeEach, afterEach, describe, expect, it, vi } from "vitest";

const { mockUiState, mockSearchData, mockMessages, mockFolders, updateFlags, removeTag } = vi.hoisted(() => ({
  mockUiState: {
    activeFolder: "INBOX",
    activeTagId: null as string | null,
    selectedMessageUid: null as number | null,
    listCursorUid: null as number | null,
    searchActive: false,
    searchQuery: "",
    searchSortOrder: "date_desc" as const,
    selectMessage: vi.fn(),
    closeMessage: vi.fn(),
    setActiveFolder: vi.fn(),
    setSearchActive: vi.fn(),
    clearSearch: vi.fn(),
    setShortcutsOpen: vi.fn(),
    setCommandPaletteOpen: vi.fn(),
    setKeyboardNav: vi.fn(),
    readingPane: "right" as "right" | "bottom" | "off",
    viewMode: "mail" as "mail" | "settings" | "notes",
    setSettingsTab: vi.fn(),
    shortcutPreset: "gmail" as "gmail" | "outlook" | "thunderbird" | "off",
    shortcutOverrides: {} as Record<string, Record<string, string[]>>,
    shortcutAdvanced: true,
    selectedMessageUids: [] as number[],
    shortcutsOpen: false,
    commandPaletteOpen: false,
    globalSearchOpen: false,
    setGlobalSearchOpen: vi.fn(),
    setViewMode: vi.fn(),
    toggleBulkSelect: vi.fn(),
    selectAllMessages: vi.fn(),
    clearBulkSelection: vi.fn(),
    setMoveMenuOpen: vi.fn(),
    setTagMenuOpen: vi.fn(),
    setSnoozeMenuOpen: vi.fn(),
    setListCursor: vi.fn(),
    setListCursorToFirst: vi.fn(),
    setSearchSeed: vi.fn(),
    setSearchQuery: vi.fn(),
    setActiveTag: vi.fn(),
    setMobileSearchOpen: vi.fn(),
    setMobilePanelView: vi.fn(),
  },
  mockMessages: [] as { uid: number; folder_name: string; flags: string }[],
  mockFolders: [] as { name: string; attributes: string[]; role?: "archive" | "trash" | "spam" }[],
  updateFlags: vi.fn(),
  removeTag: vi.fn(),
  mockSearchData: {
    results: [],
  } as { results: never[]; data?: { pages: { results: { uid: number; folder_name: string; flags: string }[] }[] } },
}));

vi.mock("@/hooks/useTags", () => ({
  useTagMessages: (tagId: string | null) => ({ data: tagId ? { messages: mockMessages } : undefined }),
  useRemoveTagFromMessage: () => ({ mutate: removeTag }),
}));

vi.mock("@/stores/useUiStore", () => {
  const useUiStore = (selector: (state: typeof mockUiState) => unknown) => selector(mockUiState);
  useUiStore.getState = () => mockUiState;
  return { useUiStore };
});

vi.mock("@/hooks/useMessages", () => ({
  useMessage: vi.fn().mockReturnValue({ data: null }),
  useUpdateFlags: () => ({ mutate: updateFlags }),
  useMoveMessage: () => ({ mutate: vi.fn() }),
  useDeleteMessage: () => ({ mutate: vi.fn() }),
  useMessages: () => ({ data: { pages: [{ messages: mockMessages }] } }),
}));

vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: mockFolders } }) }));

vi.mock("@/hooks/useSearch", () => ({
  useSearch: () => mockSearchData,
}));

vi.mock("@/hooks/useIdentities", () => ({
  useIdentities: () => ({ data: [] }),
}));

vi.mock("@/hooks/useMyAddresses", () => ({ useMyAddresses: () => new Set(["me@example.com"]) }));
vi.mock("@/hooks/useReplyIdentity", () => ({
  useReplyIdentity: () => () => null,
}));

import { useKeyboardShortcuts } from "../useKeyboardShortcuts";
import { useConversationRowsStore } from "@/stores/useConversationRowsStore";
import { isSingleMessageSelection, takeImplicitSelection, useShortcutHandlers } from "@/lib/shortcuts/handlers";
import { clearPaletteRunners, setPaletteRunners } from "@/lib/shortcuts/paletteActions";

const press = (key: string, init: KeyboardEventInit = {}) =>
  act(() => {
    document.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init }));
  });

describe("useKeyboardShortcuts", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    mockUiState.setSearchActive.mockClear();
  });

  afterEach(() => {
    vi.runOnlyPendingTimers();
    vi.useRealTimers();
  });

  it("Ctrl/⌘+K opens the global search in every set, / too in Outlook and Thunderbird; the mail search field stays as it is", () => {
    const searchInput = document.createElement("input");
    searchInput.setAttribute("data-search-input", "");
    document.body.appendChild(searchInput);
    try {
      for (const preset of ["gmail", "outlook", "thunderbird"] as const) {
        mockUiState.shortcutPreset = preset;
        mockUiState.setGlobalSearchOpen.mockClear();
        const { unmount } = renderHook(() => useKeyboardShortcuts());
        press("k", { metaKey: true });
        press("k", { ctrlKey: true });
        if (preset !== "gmail") press("/");
        act(() => {
          vi.runAllTimers();
        });
        expect(mockUiState.setGlobalSearchOpen.mock.calls, preset).toEqual(preset === "gmail" ? [[true], [true]] : [[true], [true], [true]]);
        expect(document.activeElement).not.toBe(searchInput);
        unmount();
      }
      expect(mockUiState.setSearchActive).not.toHaveBeenCalled();
    } finally {
      mockUiState.shortcutPreset = "gmail";
      searchInput.remove();
    }
  });

  it("Ctrl/⌘+P and Ctrl/⌘+Shift+P open the command palette in every set, from a text field too, and do not print", () => {
    const field = document.createElement("input");
    document.body.appendChild(field);
    try {
      for (const preset of ["gmail", "outlook", "thunderbird"] as const) {
        mockUiState.shortcutPreset = preset;
        mockUiState.setCommandPaletteOpen.mockClear();
        const { unmount } = renderHook(() => useKeyboardShortcuts());
        const events = [
          { key: "p", ctrlKey: true },
          { key: "p", metaKey: true },
          { key: "P", ctrlKey: true, shiftKey: true },
          { key: "P", metaKey: true, shiftKey: true },
        ].map((init) => new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
        field.focus();
        for (const e of events) act(() => void field.dispatchEvent(e));
        expect(mockUiState.setCommandPaletteOpen.mock.calls, preset).toEqual([[true], [true], [true], [true]]);
        expect(events.every((e) => e.defaultPrevented), preset).toBe(true);
        unmount();
      }
    } finally {
      mockUiState.shortcutPreset = "gmail";
      field.remove();
    }
  });

  it("Gmail's / focuses the mail search in Mail (as Gmail's search box), the settings search in Settings, elsewhere the global search", () => {
    const mailSearch = document.createElement("input");
    mailSearch.setAttribute("data-search-input", "");
    const settingsSearch = document.createElement("input");
    settingsSearch.setAttribute("data-settings-search", "");
    Object.defineProperty(settingsSearch, "offsetParent", { get: () => document.body });
    document.body.append(mailSearch, settingsSearch);
    mockUiState.setGlobalSearchOpen.mockClear();
    try {
      const { unmount } = renderHook(() => useKeyboardShortcuts());
      press("/");
      act(() => {
        vi.runAllTimers();
      });
      expect(document.activeElement).toBe(mailSearch);
      expect(mockUiState.setGlobalSearchOpen).not.toHaveBeenCalled();
      expect(mockUiState.setSearchActive).not.toHaveBeenCalled();
      unmount();
      mailSearch.blur();

      mockUiState.viewMode = "settings";
      const second = renderHook(() => useKeyboardShortcuts());
      press("/");
      expect(document.activeElement).toBe(settingsSearch);
      second.unmount();
      settingsSearch.blur();

      mockUiState.viewMode = "contacts" as typeof mockUiState.viewMode;
      renderHook(() => useKeyboardShortcuts());
      press("/");
      expect(mockUiState.setGlobalSearchOpen).toHaveBeenCalledWith(true);
    } finally {
      mockUiState.viewMode = "mail";
      mailSearch.remove();
      settingsSearch.remove();
    }
  });

  it("the note tab keys (Alt+W, Alt+←/→, Alt+Shift+T) work in Notes, also while writing, and leave Ctrl+W to the browser", () => {
    const calls: string[] = [];
    const editor = document.createElement("div");
    editor.contentEditable = "true";
    document.body.appendChild(editor);
    mockUiState.viewMode = "notes";
    try {
      renderHook(() => {
        useKeyboardShortcuts();
        useShortcutHandlers("notes", {
          noteTabClose: () => void calls.push("close"),
          noteTabNext: () => void calls.push("next"),
          noteTabPrev: () => false,
          noteTabReopen: () => void calls.push("reopen"),
        });
      });
      editor.focus();
      const events: KeyboardEvent[] = [];
      const send = (key: string, init: KeyboardEventInit) =>
        act(() => {
          const e = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
          events.push(e);
          editor.dispatchEvent(e);
        });
      send("w", { altKey: true, code: "KeyW" });
      send("ArrowRight", { altKey: true });
      send("T", { altKey: true, shiftKey: true, code: "KeyT" });
      send("w", { ctrlKey: true, code: "KeyW" });
      send("ArrowLeft", { altKey: true });
      expect(calls).toEqual(["close", "next", "reopen"]);
      expect(events.map((e) => e.defaultPrevented)).toEqual([true, true, true, false, false]);
      // Outside Notes the keys are not taken.
      mockUiState.viewMode = "mail";
      send("w", { altKey: true, code: "KeyW" });
      expect(calls).toHaveLength(3);
      expect(events[5].defaultPrevented).toBe(false);
    } finally {
      mockUiState.viewMode = "mail";
      editor.remove();
    }
  });

  it("Ctrl+K opens the global search from a text field; / is typed there", () => {
    const input = document.createElement("input");
    document.body.appendChild(input);
    input.focus();
    mockUiState.setGlobalSearchOpen.mockClear();
    renderHook(() => useKeyboardShortcuts());
    press("/");
    expect(document.activeElement).toBe(input);
    expect(mockUiState.setGlobalSearchOpen).not.toHaveBeenCalled();
    press("k", { ctrlKey: true });
    expect(mockUiState.setGlobalSearchOpen).toHaveBeenCalledWith(true);
    input.remove();
  });

  it("leaves the keys to the global search while it is open", () => {
    mockUiState.globalSearchOpen = true;
    mockUiState.setGlobalSearchOpen.mockClear();
    try {
      renderHook(() => useKeyboardShortcuts());
      press("k", { ctrlKey: true });
      press("?");
      expect(mockUiState.setGlobalSearchOpen).not.toHaveBeenCalled();
      expect(mockUiState.setShortcutsOpen).not.toHaveBeenCalled();
    } finally {
      mockUiState.globalSearchOpen = false;
    }
  });

  it("Outlook's Alt+Q and Thunderbird's Ctrl+Shift+K still focus the search of the view (in Settings the settings search)", () => {
    const mailSearch = document.createElement("input");
    mailSearch.setAttribute("data-search-input", "");
    const settingsSearch = document.createElement("input");
    settingsSearch.setAttribute("data-settings-search", "");
    // jsdom does no layout: make the field count as shown.
    Object.defineProperty(settingsSearch, "offsetParent", { get: () => document.body });
    document.body.append(mailSearch, settingsSearch);
    try {
      mockUiState.shortcutPreset = "outlook";
      const { unmount } = renderHook(() => useKeyboardShortcuts());
      act(() => {
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "q", altKey: true }));
        vi.runAllTimers();
      });
      expect(document.activeElement).toBe(mailSearch);
      expect(mockUiState.setSearchActive).not.toHaveBeenCalled();
      unmount();

      mailSearch.blur();
      mockUiState.shortcutPreset = "thunderbird";
      mockUiState.viewMode = "settings";
      renderHook(() => useKeyboardShortcuts());
      act(() => {
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "K", ctrlKey: true, shiftKey: true }));
        vi.runAllTimers();
      });
      expect(document.activeElement).toBe(settingsSearch);
      expect(mockUiState.setSettingsTab).not.toHaveBeenCalled();
    } finally {
      mockUiState.viewMode = "mail";
      mockUiState.shortcutPreset = "gmail";
    }
  });

  it("arrow keys blur search input and navigate, j/k allow typing", () => {
    const searchInput = document.createElement("input");
    searchInput.setAttribute("data-search-input", "");
    document.body.appendChild(searchInput);
    searchInput.focus();

    expect(document.activeElement).toBe(searchInput);

    mockUiState.searchActive = true;
    mockUiState.searchQuery = "world";

    renderHook(() => useKeyboardShortcuts());

    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "j" }));
    });

    expect(document.activeElement).toBe(searchInput);

    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "k" }));
    });

    expect(document.activeElement).toBe(searchInput);

    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown" }));
    });

    expect(document.activeElement).not.toBe(searchInput);

    mockUiState.searchActive = false;
    mockUiState.searchQuery = "";
    document.body.removeChild(searchInput);
  });

  it("leaves the keys alone while an attachment preview is open (also an attached message's)", () => {
    mockMessages.splice(0, mockMessages.length, { uid: 1, folder_name: "INBOX", flags: "" }, { uid: 2, folder_name: "INBOX", flags: "" });
    mockUiState.selectedMessageUid = 1;
    renderHook(() => useKeyboardShortcuts());
    const down = () => {
      const e = new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true });
      act(() => {
        document.dispatchEvent(e);
      });
      return e.defaultPrevented;
    };
    expect(down()).toBe(true);
    const preview = document.createElement("div");
    preview.setAttribute("data-attachment-preview", "");
    document.body.appendChild(preview);
    expect(down()).toBe(false);
    preview.remove();
    mockMessages.splice(0);
    mockUiState.selectedMessageUid = null;
  });

  it("Escape without a reading pane goes back from the open message to the search results", () => {
    mockUiState.readingPane = "off";
    mockUiState.selectedMessageUid = 7;
    mockUiState.searchActive = true;
    mockUiState.searchQuery = "world";
    mockUiState.closeMessage.mockClear();
    mockUiState.clearSearch.mockClear();

    renderHook(() => useKeyboardShortcuts());
    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    });

    expect(mockUiState.closeMessage).toHaveBeenCalled();
    expect(mockUiState.clearSearch).not.toHaveBeenCalled();

    mockUiState.readingPane = "right";
    mockUiState.selectedMessageUid = null;
    mockUiState.searchActive = false;
    mockUiState.searchQuery = "";
  });

  it("Escape with a reading pane still clears the search first", () => {
    mockUiState.readingPane = "right";
    mockUiState.selectedMessageUid = 7;
    mockUiState.searchActive = true;
    mockUiState.searchQuery = "world";
    mockUiState.selectMessage.mockClear();
    mockUiState.closeMessage.mockClear();
    mockUiState.clearSearch.mockClear();

    renderHook(() => useKeyboardShortcuts());
    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    });

    expect(mockUiState.clearSearch).toHaveBeenCalled();
    expect(mockUiState.selectMessage).not.toHaveBeenCalled();
    expect(mockUiState.closeMessage).not.toHaveBeenCalled();

    mockUiState.selectedMessageUid = null;
    mockUiState.searchActive = false;
    mockUiState.searchQuery = "";
  });

  it("Escape ends a selection before it clears the search or closes the message beside the list (#166)", () => {
    mockUiState.readingPane = "right";
    mockUiState.selectedMessageUid = 7;
    mockUiState.selectedMessageUids = [3, 4];
    mockUiState.searchActive = true;
    mockUiState.searchQuery = "world";
    mockUiState.closeMessage.mockClear();
    mockUiState.clearSearch.mockClear();
    mockUiState.clearBulkSelection.mockClear();

    renderHook(() => useKeyboardShortcuts());
    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    });

    expect(mockUiState.clearBulkSelection).toHaveBeenCalled();
    expect(mockUiState.clearSearch).not.toHaveBeenCalled();
    expect(mockUiState.closeMessage).not.toHaveBeenCalled();

    // Without a reading pane the open message covers the list: it closes first.
    mockUiState.readingPane = "off";
    mockUiState.clearBulkSelection.mockClear();
    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    });
    expect(mockUiState.closeMessage).toHaveBeenCalled();
    expect(mockUiState.clearBulkSelection).not.toHaveBeenCalled();

    mockUiState.readingPane = "right";
    mockUiState.selectedMessageUid = null;
    mockUiState.selectedMessageUids = [];
    mockUiState.searchActive = false;
    mockUiState.searchQuery = "";
  });

  describe("Gmail set", () => {
    beforeEach(() => {
      mockUiState.shortcutPreset = "gmail";
      mockUiState.selectedMessageUid = 7;
      mockUiState.selectedMessageUids = [];
      mockMessages.splice(0, mockMessages.length, { uid: 7, folder_name: "INBOX", flags: "\\Seen" }, { uid: 8, folder_name: "INBOX", flags: "" }, { uid: 9, folder_name: "INBOX", flags: "\\Flagged" });
      for (const fn of Object.values(mockUiState)) if (typeof fn === "function" && "mockClear" in fn) fn.mockClear();
      updateFlags.mockClear();
    });
    afterEach(() => {
      mockUiState.selectedMessageUid = null;
      mockUiState.selectedMessageUids = [];
      mockMessages.splice(0);
    });

    // Conversation view: the list publishes its lines, an expanded
    // conversation's messages (5 and 4, no rows of their own) among them.
    it("j / k step through an expanded conversation's messages", () => {
      act(() => useConversationRowsStore.getState().setOrder([
        { folder: "INBOX", uid: 7 },
        { folder: "INBOX", uid: 5 },
        { folder: "INBOX", uid: 4 },
        { folder: "INBOX", uid: 8 },
      ], 0));
      try {
        const { rerender } = renderHook(() => useKeyboardShortcuts());
        press("j");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(5, undefined, "step");
        mockUiState.selectedMessageUid = 5;
        rerender();
        press("j");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(4, undefined, "step");
        mockUiState.selectedMessageUid = 4;
        rerender();
        press("j");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(8, undefined, "step");
        press("k");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(5, undefined, "step");
        // A message shown by its collapsed conversation's row (at 1): from there.
        mockUiState.selectedMessageUid = 3;
        rerender();
        act(() => useConversationRowsStore.getState().setOrder([{ folder: "INBOX", uid: 7 }, { folder: "INBOX", uid: 9 }, { folder: "INBOX", uid: 8 }], 1));
        press("j");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(8, undefined, "step");
      } finally {
        act(() => useConversationRowsStore.getState().setOrder(null));
      }
    });

    // Search results: the hit 7 in INBOX expanded into its conversation (no
    // hit itself: 6 in Sent and 5), opened 6 from the thread view.
    it("j / k in search results step through the conversation listed under a hit", () => {
      mockUiState.searchActive = true;
      mockUiState.searchQuery = "Invoice";
      mockSearchData.data = { pages: [{ results: [
        { uid: 9, folder_name: "INBOX", flags: "" },
        { uid: 7, folder_name: "INBOX", flags: "" },
        { uid: 2, folder_name: "Work", flags: "" },
      ] }] };
      mockUiState.activeFolder = "Sent";
      mockUiState.selectedMessageUid = 6;
      mockUiState.setActiveFolder.mockClear();
      act(() => useConversationRowsStore.getState().setSearchOrder([
        { folder: "INBOX", uid: 9 },
        { folder: "Sent", uid: 6 },
        { folder: "INBOX", uid: 7 },
        { folder: "INBOX", uid: 5 },
        { folder: "Work", uid: 2 },
      ], 1));
      try {
        const { rerender } = renderHook(() => useKeyboardShortcuts());
        // To the line under it (not the first or last hit, as before).
        press("j");
        expect(mockUiState.setActiveFolder).toHaveBeenLastCalledWith("INBOX");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(7, undefined, "step");
        press("k");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(9, undefined, "step");
        // Onto a message that is no hit, in its own folder.
        mockUiState.activeFolder = "INBOX";
        mockUiState.selectedMessageUid = 7;
        rerender();
        press("j");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(5, undefined, "step");
      } finally {
        act(() => useConversationRowsStore.getState().setSearchOrder(null));
        mockUiState.searchActive = false;
        mockUiState.searchQuery = "";
        mockUiState.activeFolder = "INBOX";
        mockUiState.selectedMessageUid = null;
        delete mockSearchData.data;
      }
    });

    // Settings → Reading → "On open": a message opened with Enter is marked
    // read at once, one stepped to with j / k waits a moment (ReadingPane).
    it("Enter opens a message, j / k step to one", () => {
      mockUiState.selectedMessageUid = null;
      const { rerender } = renderHook(() => useKeyboardShortcuts());
      press("Enter");
      expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(7, undefined, "open");
      mockUiState.selectedMessageUid = 7;
      rerender();
      press("j");
      expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(8, undefined, "step");
      mockUiState.selectedMessageUid = 8;
      rerender();
      press("ArrowUp");
      expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(7, undefined, "step");
    });

    it("u goes back to the list (it no longer toggles read)", () => {
      renderHook(() => useKeyboardShortcuts());
      mockUiState.closeMessage.mockClear();
      press("u");
      expect(mockUiState.closeMessage).toHaveBeenCalled();
      expect(updateFlags).not.toHaveBeenCalled();
    });

    it("Shift+I and Shift+U mark the open message read and unread", () => {
      renderHook(() => useKeyboardShortcuts());
      press("I", { shiftKey: true });
      expect(updateFlags).toHaveBeenLastCalledWith({ folder: "INBOX", uid: 7, flags: ["\\Seen"], add: true });
      press("U", { shiftKey: true });
      expect(updateFlags).toHaveBeenLastCalledWith({ folder: "INBOX", uid: 7, flags: ["\\Seen"], add: false });
    });

    it("Shift+T makes a task of the open message through the action bar, in every set", () => {
      const makeTask = vi.fn();
      renderHook(() => useShortcutHandlers("reader", { makeTask }));
      for (const preset of ["gmail", "outlook", "thunderbird"] as const) {
        mockUiState.shortcutPreset = preset;
        const { unmount } = renderHook(() => useKeyboardShortcuts());
        press("T", { shiftKey: true });
        unmount();
      }
      mockUiState.shortcutPreset = "gmail";
      expect(makeTask).toHaveBeenCalledTimes(3);
      // A plain t is something else (or nothing).
      renderHook(() => useKeyboardShortcuts());
      press("t");
      expect(makeTask).toHaveBeenCalledTimes(3);
    });

    it("# deletes and a replies to all through the action bar", () => {
      const del = vi.fn();
      const replyAll = vi.fn();
      renderHook(() => useShortcutHandlers("reader", { delete: del, replyAll }));
      renderHook(() => useKeyboardShortcuts());
      press("#", { shiftKey: true });
      expect(del).toHaveBeenCalledTimes(1);
      press("a");
      expect(replyAll).toHaveBeenCalledTimes(1);
      // Delete and Backspace too.
      press("Delete");
      expect(del).toHaveBeenCalledTimes(2);
    });

    it("with messages selected, e archives the selection", () => {
      const bulkArchive = vi.fn();
      const readerArchive = vi.fn();
      renderHook(() => useShortcutHandlers("bulk", { archive: bulkArchive }));
      renderHook(() => useShortcutHandlers("reader", { archive: readerArchive }));
      mockUiState.selectedMessageUids = [8, 9];
      renderHook(() => useKeyboardShortcuts());
      press("e");
      expect(bulkArchive).toHaveBeenCalled();
      expect(readerArchive).not.toHaveBeenCalled();
    });

    it("g then i goes to the Inbox; g alone does nothing yet", () => {
      renderHook(() => useKeyboardShortcuts());
      press("g");
      expect(mockUiState.setActiveFolder).not.toHaveBeenCalled();
      press("i");
      expect(mockUiState.setViewMode).toHaveBeenCalledWith("mail");
      expect(mockUiState.setActiveFolder).toHaveBeenCalledWith("INBOX");
    });

    // Gmail as the mail server (issue #55): no folder is called Trash, Sent or Drafts.
    it("knows Gmail's trash, Sent Mail and Drafts by their flags: no snoozing in the trash, g t and g d open them", () => {
      const f = (name: string, ...attributes: string[]) => ({ name, attributes });
      // role: what the server says the archive, trash and spam folder are.
      mockFolders.splice(0, mockFolders.length,
        f("INBOX"), { ...f("[Gmail]/All Mail", "\\All"), role: "archive" }, f("[Gmail]/Drafts", "\\Drafts"), f("[Gmail]/Sent Mail", "\\Sent"),
        { ...f("[Gmail]/Spam", "\\Junk"), role: "spam" }, { ...f("[Gmail]/Trash", "\\Trash"), role: "trash" });
      try {
        const { rerender } = renderHook(() => useKeyboardShortcuts());
        press("b");
        expect(mockUiState.setSnoozeMenuOpen).toHaveBeenCalledWith(true);
        mockUiState.setSnoozeMenuOpen.mockClear();
        mockUiState.activeFolder = "[Gmail]/Trash";
        rerender();
        press("b");
        expect(mockUiState.setSnoozeMenuOpen).not.toHaveBeenCalled();
        press("g");
        press("t");
        expect(mockUiState.setActiveFolder).toHaveBeenLastCalledWith("[Gmail]/Sent Mail");
        press("g");
        press("d");
        expect(mockUiState.setActiveFolder).toHaveBeenLastCalledWith("[Gmail]/Drafts");
      } finally {
        mockFolders.splice(0);
        mockUiState.activeFolder = "INBOX";
      }
    });

    it("x selects the open message; * a selects all, * u the unread", () => {
      renderHook(() => useKeyboardShortcuts());
      press("x");
      expect(mockUiState.toggleBulkSelect).toHaveBeenCalledWith(7);
      press("*", { shiftKey: true });
      press("a");
      expect(mockUiState.selectAllMessages).toHaveBeenLastCalledWith([7, 8, 9]);
      press("*", { shiftKey: true });
      press("u");
      expect(mockUiState.selectAllMessages).toHaveBeenLastCalledWith([8, 9]);
      expect(mockUiState.selectMessage).not.toHaveBeenCalled();
    });

    it("in search results, x and * select hits by their folder", () => {
      mockUiState.searchActive = true;
      mockUiState.searchQuery = "from:noreply@example.com";
      mockUiState.activeFolder = "Work";
      mockSearchData.data = { pages: [{ results: [
        { uid: 7, folder_name: "Work", flags: "\\Seen" },
        { uid: 7, folder_name: "INBOX", flags: "" },
        { uid: 3, folder_name: "Work", flags: "\\Seen \\Flagged" },
      ] }] };
      try {
        renderHook(() => useKeyboardShortcuts());
        press("x");
        expect(mockUiState.toggleBulkSelect).toHaveBeenCalledWith("7:Work");
        press("*", { shiftKey: true });
        press("a");
        expect(mockUiState.selectAllMessages).toHaveBeenLastCalledWith(["7:Work", "7:INBOX", "3:Work"]);
        press("*", { shiftKey: true });
        press("u");
        expect(mockUiState.selectAllMessages).toHaveBeenLastCalledWith(["7:INBOX"]);
        press("*", { shiftKey: true });
        press("s");
        expect(mockUiState.selectAllMessages).toHaveBeenLastCalledWith(["3:Work"]);
      } finally {
        mockUiState.searchActive = false;
        mockUiState.searchQuery = "";
        mockUiState.activeFolder = "INBOX";
        delete mockSearchData.data;
      }
    });

    it("v and l open the move and tag menus", () => {
      renderHook(() => useKeyboardShortcuts());
      press("v");
      expect(mockUiState.setMoveMenuOpen).toHaveBeenCalledWith(true);
      press("l");
      expect(mockUiState.setTagMenuOpen).toHaveBeenCalledWith(true);
    });

    it("keys typed in a text field are left alone", () => {
      const input = document.createElement("input");
      document.body.appendChild(input);
      input.focus();
      renderHook(() => useKeyboardShortcuts());
      press("u");
      press("x");
      expect(mockUiState.selectMessage).not.toHaveBeenCalled();
      expect(mockUiState.toggleBulkSelect).not.toHaveBeenCalled();
      input.remove();
    });

    it("{ and } archive and open the older and newer message", () => {
      const archive = vi.fn();
      renderHook(() => useShortcutHandlers("reader", { archive }));
      mockUiState.selectedMessageUid = 8;
      renderHook(() => useKeyboardShortcuts());
      press("{", { shiftKey: true });
      expect(archive).toHaveBeenCalledTimes(1);
      expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(9, undefined, "step");
      press("}", { shiftKey: true });
      expect(archive).toHaveBeenCalledTimes(2);
      expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(7, undefined, "step");
    });

    it("[ and ] archive outside a tag's list, like { and }", () => {
      const archive = vi.fn();
      renderHook(() => useShortcutHandlers("reader", { archive }));
      renderHook(() => useKeyboardShortcuts());
      press("[");
      expect(archive).toHaveBeenCalledTimes(1);
      expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(8, undefined, "step");
      expect(removeTag).not.toHaveBeenCalled();
    });

    it("[ and ] take the tag off in a tag's list and leave the message where it is", () => {
      const archive = vi.fn();
      renderHook(() => useShortcutHandlers("reader", { archive }));
      mockUiState.activeTagId = "t1";
      mockUiState.selectedMessageUid = 8;
      removeTag.mockClear();
      try {
        renderHook(() => useKeyboardShortcuts());
        press("]");
        expect(removeTag).toHaveBeenLastCalledWith({ tagId: "t1", messageUid: 8, messageFolder: "INBOX" });
        expect(archive).not.toHaveBeenCalled();
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(7, "INBOX", "step");
      } finally {
        mockUiState.activeTagId = null;
      }
    });

    it(". opens the more actions menu of the open message, or of the selection", () => {
      const more = vi.fn();
      const bulkMore = vi.fn();
      renderHook(() => useShortcutHandlers("more", { moreActions: more }));
      renderHook(() => useShortcutHandlers("bulk", { moreActions: bulkMore }));
      renderHook(() => useKeyboardShortcuts());
      press(".");
      expect(more).toHaveBeenCalledTimes(1);
      mockUiState.selectedMessageUids = [8, 9];
      press(".");
      expect(bulkMore).toHaveBeenCalledTimes(1);
      expect(more).toHaveBeenCalledTimes(1);
    });

    it("; and : expand and collapse the conversation, _ marks unread from here", () => {
      const thread = { expandAll: vi.fn(), collapseAll: vi.fn(), markUnreadFrom: vi.fn() };
      const { unmount } = renderHook(() => useShortcutHandlers("thread", thread));
      renderHook(() => useKeyboardShortcuts());
      press(";");
      expect(thread.expandAll).toHaveBeenCalledTimes(1);
      press(":", { shiftKey: true });
      expect(thread.collapseAll).toHaveBeenCalledTimes(1);
      press("_", { shiftKey: true });
      expect(thread.markUnreadFrom).toHaveBeenCalledTimes(1);
      expect(updateFlags).not.toHaveBeenCalled();
      // A message on its own: just it, and back to the list.
      unmount();
      press("_", { shiftKey: true });
      expect(updateFlags).toHaveBeenLastCalledWith({ folder: "INBOX", uid: 7, flags: ["\\Seen"], add: false });
      expect(mockUiState.closeMessage).toHaveBeenCalled();
    });

    it("with advanced shortcuts off, Gmail's advanced keys do nothing", () => {
      const thread = { expandAll: vi.fn() };
      renderHook(() => useShortcutHandlers("thread", thread));
      mockUiState.shortcutAdvanced = false;
      try {
        renderHook(() => useKeyboardShortcuts());
        press(";");
        expect(thread.expandAll).not.toHaveBeenCalled();
      } finally {
        mockUiState.shortcutAdvanced = true;
      }
    });
  });

  // Gmail's list: with no message open, j/k move a cursor over the rows and
  // the keys act on its row; with one open they go on to the next one.
  describe("the list's cursor", () => {
    beforeEach(() => {
      mockUiState.shortcutPreset = "gmail";
      mockUiState.selectedMessageUid = null;
      mockUiState.listCursorUid = null;
      mockUiState.selectedMessageUids = [];
      mockMessages.splice(0, mockMessages.length, { uid: 7, folder_name: "INBOX", flags: "\\Seen" }, { uid: 8, folder_name: "INBOX", flags: "" }, { uid: 9, folder_name: "INBOX", flags: "\\Flagged" });
      for (const fn of Object.values(mockUiState)) if (typeof fn === "function" && "mockClear" in fn) fn.mockClear();
      updateFlags.mockClear();
      takeImplicitSelection();
    });
    afterEach(() => {
      mockUiState.listCursorUid = null;
      mockUiState.selectedMessageUids = [];
      mockMessages.splice(0);
    });

    it("j / k move the cursor without opening; o and Enter open its row", () => {
      const { rerender } = renderHook(() => useKeyboardShortcuts());
      press("j");
      expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(7, undefined);
      mockUiState.listCursorUid = 7;
      rerender();
      press("j");
      expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(8, undefined);
      mockUiState.listCursorUid = 8;
      rerender();
      press("ArrowDown");
      expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(9, undefined);
      press("k");
      expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(7, undefined);
      expect(mockUiState.selectMessage).not.toHaveBeenCalled();
      expect(mockUiState.setKeyboardNav).toHaveBeenCalledWith(true);
      press("o");
      expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(8, undefined, "open");
      press("Enter");
      expect(mockUiState.selectMessage).toHaveBeenCalledTimes(2);
    });

    it("the cursor is the same in every set (Outlook's and Thunderbird's arrows too)", () => {
      for (const preset of ["outlook", "thunderbird"] as const) {
        mockUiState.shortcutPreset = preset;
        mockUiState.setListCursor.mockClear();
        const { unmount } = renderHook(() => useKeyboardShortcuts());
        press("ArrowDown");
        expect(mockUiState.setListCursor, preset).toHaveBeenLastCalledWith(7, undefined);
        unmount();
      }
      expect(mockUiState.selectMessage).not.toHaveBeenCalled();
    });

    it("the cursor walks the lines of expanded conversations", () => {
      mockUiState.listCursorUid = 7;
      act(() => useConversationRowsStore.getState().setOrder([
        { folder: "INBOX", uid: 7 },
        { folder: "INBOX", uid: 5 },
        { folder: "INBOX", uid: 8 },
      ], 0));
      try {
        renderHook(() => useKeyboardShortcuts());
        press("j");
        expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(5, undefined);
      } finally {
        act(() => useConversationRowsStore.getState().setOrder(null));
      }
    });

    it("in search results the cursor follows the hits into their folders", () => {
      mockUiState.searchActive = true;
      mockUiState.searchQuery = "invoice";
      mockSearchData.data = { pages: [{ results: [
        { uid: 4, folder_name: "Work", flags: "" },
        { uid: 2, folder_name: "INBOX", flags: "" },
      ] }] };
      try {
        const { rerender } = renderHook(() => useKeyboardShortcuts());
        press("j");
        expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(4, "Work");
        mockUiState.activeFolder = "Work";
        mockUiState.listCursorUid = 4;
        rerender();
        press("j");
        expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(2, "INBOX");
        press("x");
        expect(mockUiState.toggleBulkSelect).toHaveBeenLastCalledWith("4:Work");
        expect(mockUiState.selectMessage).not.toHaveBeenCalled();
      } finally {
        mockUiState.searchActive = false;
        mockUiState.searchQuery = "";
        mockUiState.activeFolder = "INBOX";
        delete mockSearchData.data;
      }
    });

    it("x selects the cursor's row, s stars or unstars it", () => {
      mockUiState.listCursorUid = 9;
      renderHook(() => useKeyboardShortcuts());
      press("x");
      expect(mockUiState.toggleBulkSelect).toHaveBeenCalledWith(9);
      press("s");
      expect(updateFlags).toHaveBeenLastCalledWith({ folder: "INBOX", uid: 9, flags: ["\\Flagged"], add: false });
      mockUiState.listCursorUid = 8;
      renderHook(() => useKeyboardShortcuts());
      press("s");
      expect(updateFlags).toHaveBeenLastCalledWith({ folder: "INBOX", uid: 8, flags: ["\\Flagged"], add: true });
    });

    it("e, #, !, Shift+I, Shift+U and m act on the cursor's row through the selection bar", () => {
      const bulk = { archive: vi.fn(), delete: vi.fn(), spam: vi.fn(), markRead: vi.fn(), markUnread: vi.fn(), mute: vi.fn() };
      renderHook(() => useShortcutHandlers("bulk", bulk));
      mockUiState.listCursorUid = 8;
      renderHook(() => useKeyboardShortcuts());
      press("e");
      expect(mockUiState.selectAllMessages).toHaveBeenLastCalledWith([8]);
      expect(bulk.archive).toHaveBeenCalledTimes(1);
      // The row leaves the list: the cursor goes on to the next (older) one.
      expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(9, undefined);
      press("#", { shiftKey: true });
      press("!", { shiftKey: true });
      press("I", { shiftKey: true });
      press("U", { shiftKey: true });
      press("m");
      for (const fn of Object.values(bulk)) expect(fn).toHaveBeenCalledTimes(1);
      // Nothing is taken for a row selected only for a key without a menu.
      expect(takeImplicitSelection()).toBeNull();
      expect(updateFlags).not.toHaveBeenCalled();
    });

    it("an action waits for the selection bar to come on screen", () => {
      mockUiState.listCursorUid = 8;
      renderHook(() => useKeyboardShortcuts());
      press("e");
      const archive = vi.fn();
      renderHook(() => useShortcutHandlers("bulk", { archive }));
      expect(archive).toHaveBeenCalledTimes(1);
    });

    it("v, l and b open the selection bar's menus for the cursor's row, which is let go when the menu closes without a pick", () => {
      const bulk = { moveTo: vi.fn(), label: vi.fn(), snooze: vi.fn() };
      renderHook(() => useShortcutHandlers("bulk", bulk));
      mockUiState.listCursorUid = 8;
      renderHook(() => useKeyboardShortcuts());
      for (const key of ["v", "l", "b"]) {
        press(key);
        expect(takeImplicitSelection(), key).toBe(8);
      }
      for (const fn of Object.values(bulk)) expect(fn).toHaveBeenCalledTimes(1);
      expect(mockUiState.setMoveMenuOpen).not.toHaveBeenCalled();
      expect(mockUiState.setListCursor).not.toHaveBeenCalled();
    });

    // The cursor stays on the folder's row while a search shows other mail
    // (it comes back there when the search closes): no key takes that row.
    it("a cursor on a row not on screen takes no key (a search showing other mail)", () => {
      const bulk = { archive: vi.fn(), delete: vi.fn(), spam: vi.fn(), markRead: vi.fn(), moveTo: vi.fn() };
      renderHook(() => useShortcutHandlers("bulk", bulk));
      mockUiState.listCursorUid = 8;
      mockUiState.searchActive = true;
      mockUiState.searchQuery = "is:starred";
      mockSearchData.data = { pages: [{ results: [{ uid: 9, folder_name: "INBOX", flags: "\\Flagged" }] }] };
      try {
        renderHook(() => useKeyboardShortcuts());
        for (const [key, shiftKey] of [["#", true], ["e", false], ["!", true], ["I", true], ["v", false], ["x", false], ["s", false]] as const) {
          press(key, { shiftKey });
        }
        for (const fn of Object.values(bulk)) expect(fn).not.toHaveBeenCalled();
        expect(mockUiState.selectAllMessages).not.toHaveBeenCalled();
        expect(mockUiState.toggleBulkSelect).not.toHaveBeenCalled();
        expect(updateFlags).not.toHaveBeenCalled();
        expect(mockUiState.setListCursor).not.toHaveBeenCalled();
      } finally {
        mockUiState.searchActive = false;
        mockUiState.searchQuery = "";
        delete mockSearchData.data;
      }
    });

    it("when the cursor's row leaves the list (Shift+I under the Unread filter), the cursor goes on to the next row", () => {
      const markRead = vi.fn();
      renderHook(() => useShortcutHandlers("bulk", { markRead, delete: vi.fn() }));
      mockMessages.splice(0, mockMessages.length, { uid: 7, folder_name: "INBOX", flags: "" }, { uid: 8, folder_name: "INBOX", flags: "" }, { uid: 9, folder_name: "INBOX", flags: "" });
      mockUiState.listCursorUid = 8;
      const { rerender } = renderHook(() => useKeyboardShortcuts());
      press("I", { shiftKey: true });
      expect(markRead).toHaveBeenCalledTimes(1);
      // Read now, the Unread filter leaves it out.
      mockMessages.splice(1, 1);
      rerender();
      expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(9, undefined);
      // The last row leaving: the newer one before it.
      mockUiState.listCursorUid = 9;
      rerender();
      mockMessages.splice(1, 1);
      rerender();
      expect(mockUiState.setListCursor).toHaveBeenLastCalledWith(7, undefined);
      // Still on a row gone (the store not updated here): # takes nothing.
      mockUiState.selectAllMessages.mockClear();
      press("#", { shiftKey: true });
      expect(mockUiState.selectAllMessages).not.toHaveBeenCalled();
    });

    // An expanded conversation (row 11: 11, 5 and 4 under it) and a collapsed
    // one (row 8): a key on a line under a row takes that message alone, one
    // on a conversation's row the whole conversation.
    it("on a line of an expanded conversation a key takes that message alone, on a conversation's row the whole conversation", () => {
      const bulk = { delete: vi.fn(), archive: vi.fn() };
      renderHook(() => useShortcutHandlers("bulk", bulk));
      mockMessages.splice(0, mockMessages.length, { uid: 11, folder_name: "INBOX", flags: "" }, { uid: 8, folder_name: "INBOX", flags: "" });
      act(() => useConversationRowsStore.getState().setOrder([
        { folder: "INBOX", uid: 11, sub: true },
        { folder: "INBOX", uid: 5, sub: true },
        { folder: "INBOX", uid: 4, sub: true },
        { folder: "INBOX", uid: 8 },
      ]));
      try {
        mockUiState.listCursorUid = 5;
        const { rerender } = renderHook(() => useKeyboardShortcuts());
        press("#", { shiftKey: true });
        expect(bulk.delete).toHaveBeenCalledTimes(1);
        const single = mockUiState.selectAllMessages.mock.lastCall![0];
        expect(single).toEqual([5]);
        expect(isSingleMessageSelection(single)).toBe(true);
        // Another selection of the same message is a row's again.
        expect(isSingleMessageSelection([5])).toBe(false);

        mockUiState.listCursorUid = 8;
        rerender();
        press("e");
        expect(bulk.archive).toHaveBeenCalledTimes(1);
        const row = mockUiState.selectAllMessages.mock.lastCall![0];
        expect(row).toEqual([8]);
        expect(isSingleMessageSelection(row)).toBe(false);
      } finally {
        act(() => useConversationRowsStore.getState().setOrder(null));
      }
    });

    // # # quickly: the first #'s row is still selected (its move under way)
    // and the cursor on the next row: the second # takes that row, once the
    // selection bar has it.
    it("a key pressed again while the previous one still acts on its row takes the cursor's new row", () => {
      const del = vi.fn();
      const handlers = renderHook(() => useShortcutHandlers("bulk", { delete: del }));
      mockUiState.listCursorUid = 8;
      const keys = renderHook(() => useKeyboardShortcuts());
      press("#", { shiftKey: true });
      expect(del).toHaveBeenCalledTimes(1);
      const first = mockUiState.selectAllMessages.mock.lastCall![0];
      expect(first).toEqual([8]);
      try {
        mockUiState.selectedMessageUids = first;
        mockUiState.listCursorUid = 9;
        keys.rerender();
        press("#", { shiftKey: true });
        expect(mockUiState.selectAllMessages).toHaveBeenLastCalledWith([9]);
        // Not with the bar's handler for row 8: after it renders with row 9.
        expect(del).toHaveBeenCalledTimes(1);
        handlers.rerender();
        expect(del).toHaveBeenCalledTimes(2);

        // A selection the user made takes the key at once.
        mockUiState.selectAllMessages.mockClear();
        mockUiState.selectedMessageUids = [9];
        keys.rerender();
        press("#", { shiftKey: true });
        expect(del).toHaveBeenCalledTimes(3);
        expect(mockUiState.selectAllMessages).not.toHaveBeenCalled();
      } finally {
        mockUiState.selectedMessageUids = [];
      }
    });

    it("with rows selected the keys take the selection, not the cursor's row", () => {
      const spam = vi.fn();
      renderHook(() => useShortcutHandlers("bulk", { spam }));
      mockUiState.listCursorUid = 8;
      mockUiState.selectedMessageUids = [7, 9];
      renderHook(() => useKeyboardShortcuts());
      press("!", { shiftKey: true });
      expect(spam).toHaveBeenCalledTimes(1);
      expect(mockUiState.selectAllMessages).not.toHaveBeenCalled();
    });

    it("with a message open, j / k open the next and previous one (Gmail's conversation view)", () => {
      mockUiState.selectedMessageUid = 8;
      try {
        renderHook(() => useKeyboardShortcuts());
        press("j");
        expect(mockUiState.selectMessage).toHaveBeenLastCalledWith(9, undefined, "step");
        expect(mockUiState.setListCursor).not.toHaveBeenCalled();
      } finally {
        mockUiState.selectedMessageUid = null;
      }
    });
  });

  describe("Gmail's jumps", () => {
    beforeEach(() => {
      mockUiState.shortcutPreset = "gmail";
      for (const fn of Object.values(mockUiState)) if (typeof fn === "function" && "mockClear" in fn) fn.mockClear();
    });

    it("g s and g a show starred and all mail as a search, without the focus in the search field", () => {
      const searchInput = document.createElement("input");
      searchInput.setAttribute("data-search-input", "");
      document.body.appendChild(searchInput);
      try {
        renderHook(() => useKeyboardShortcuts());
        press("g");
        press("s");
        expect(mockUiState.setSearchQuery).toHaveBeenLastCalledWith("is:starred");
        expect(mockUiState.setSearchActive).toHaveBeenLastCalledWith(true);
        // The results' first row takes the cursor (useFirstRowCursor), as in Gmail.
        expect(mockUiState.setListCursorToFirst).toHaveBeenCalledTimes(1);
        expect(mockUiState.setListCursorToFirst).toHaveBeenLastCalledWith(true);
        press("g");
        press("a");
        expect(mockUiState.setSearchQuery).toHaveBeenLastCalledWith("in:all");
        expect(mockUiState.setListCursorToFirst).toHaveBeenCalledTimes(2);
        act(() => {
          vi.runAllTimers();
        });
        expect(document.activeElement).not.toBe(searchInput);
        expect(mockUiState.setActiveFolder).not.toHaveBeenCalled();
      } finally {
        searchInput.remove();
      }
    });

    it("g Shift+A goes to the Archive folder, g t / d / b to Sent, Drafts and Snoozed (out of a search)", () => {
      mockUiState.searchActive = true;
      try {
        renderHook(() => useKeyboardShortcuts());
        press("g");
        press("A", { shiftKey: true });
        expect(mockUiState.setActiveFolder).toHaveBeenLastCalledWith("Archive");
        expect(mockUiState.clearSearch).toHaveBeenCalled();
        press("g");
        press("t");
        expect(mockUiState.setActiveFolder).toHaveBeenLastCalledWith("Sent");
        press("g");
        press("d");
        expect(mockUiState.setActiveFolder).toHaveBeenLastCalledWith("Drafts");
        press("g");
        press("b");
        expect(mockUiState.setActiveFolder).toHaveBeenCalledTimes(4);
      } finally {
        mockUiState.searchActive = false;
      }
    });

    it("g k goes to Tasks, g l to the mail search with label: typed in", () => {
      const searchInput = document.createElement("input");
      searchInput.setAttribute("data-search-input", "");
      document.body.appendChild(searchInput);
      try {
        renderHook(() => useKeyboardShortcuts());
        press("g");
        press("k");
        expect(mockUiState.setViewMode).toHaveBeenLastCalledWith("tasks");
        press("g");
        press("l");
        expect(mockUiState.setSearchSeed).toHaveBeenCalledWith({ view: "mail", query: "label:" });
        // g l goes to the field: no cursor in the list.
        expect(mockUiState.setListCursorToFirst).not.toHaveBeenCalled();
        act(() => {
          vi.runAllTimers();
        });
        expect(document.activeElement).toBe(searchInput);
      } finally {
        searchInput.remove();
      }
    });
  });

  describe("other sets", () => {
    beforeEach(() => {
      mockUiState.selectedMessageUid = 7;
      mockMessages.splice(0, mockMessages.length, { uid: 7, folder_name: "INBOX", flags: "" });
      updateFlags.mockClear();
      mockUiState.selectMessage.mockClear();
    });
    afterEach(() => {
      mockUiState.shortcutPreset = "gmail";
      mockUiState.selectedMessageUid = null;
      mockMessages.splice(0);
    });

    it("Outlook: q marks read, u unread", () => {
      mockUiState.shortcutPreset = "outlook";
      renderHook(() => useKeyboardShortcuts());
      press("q");
      expect(updateFlags).toHaveBeenLastCalledWith({ folder: "INBOX", uid: 7, flags: ["\\Seen"], add: true });
      press("u");
      expect(updateFlags).toHaveBeenLastCalledWith({ folder: "INBOX", uid: 7, flags: ["\\Seen"], add: false });
      expect(mockUiState.selectMessage).not.toHaveBeenCalled();
    });

    it("Outlook: Ctrl+A in search results selects the hits, in the search field its text", () => {
      mockUiState.shortcutPreset = "outlook";
      mockUiState.searchActive = true;
      mockUiState.searchQuery = "from:noreply@example.com";
      mockSearchData.data = { pages: [{ results: [{ uid: 7, folder_name: "Work", flags: "" }, { uid: 2, folder_name: "INBOX", flags: "" }] }] };
      const searchInput = document.createElement("input");
      searchInput.setAttribute("data-search-input", "");
      document.body.appendChild(searchInput);
      mockUiState.selectAllMessages.mockClear();
      try {
        renderHook(() => useKeyboardShortcuts());
        press("a", { ctrlKey: true });
        expect(mockUiState.selectAllMessages).toHaveBeenLastCalledWith(["7:Work", "2:INBOX"]);
        searchInput.focus();
        mockUiState.selectAllMessages.mockClear();
        press("a", { ctrlKey: true });
        expect(mockUiState.selectAllMessages).not.toHaveBeenCalled();
        expect(document.activeElement).toBe(searchInput);
      } finally {
        mockUiState.searchActive = false;
        mockUiState.searchQuery = "";
        delete mockSearchData.data;
        searchInput.remove();
      }
    });

    it("Thunderbird: m toggles read", () => {
      mockUiState.shortcutPreset = "thunderbird";
      renderHook(() => useKeyboardShortcuts());
      press("m");
      expect(updateFlags).toHaveBeenLastCalledWith({ folder: "INBOX", uid: 7, flags: ["\\Seen"], add: true });
    });

    it("the user's own key replaces the set's: y archives, e no longer does, and y in a draft is just a letter", () => {
      const archive = vi.fn();
      renderHook(() => useShortcutHandlers("reader", { archive }));
      mockUiState.shortcutOverrides = { gmail: { archive: ["y"] } };
      try {
        renderHook(() => useKeyboardShortcuts());
        press("y");
        expect(archive).toHaveBeenCalledTimes(1);
        press("e");
        expect(archive).toHaveBeenCalledTimes(1);
        const draft = document.createElement("textarea");
        document.body.appendChild(draft);
        draft.focus();
        press("y");
        expect(archive).toHaveBeenCalledTimes(1);
        draft.remove();
      } finally {
        mockUiState.shortcutOverrides = {};
      }
    });

    it("own keys belong to their set: in another set its own keys work", () => {
      const archive = vi.fn();
      renderHook(() => useShortcutHandlers("reader", { archive }));
      mockUiState.shortcutOverrides = { gmail: { archive: ["y"] } };
      mockUiState.shortcutPreset = "thunderbird";
      try {
        renderHook(() => useKeyboardShortcuts());
        press("y");
        expect(archive).not.toHaveBeenCalled();
        press("a");
        expect(archive).toHaveBeenCalledTimes(1);
      } finally {
        mockUiState.shortcutOverrides = {};
      }
    });

    it("a palette command with a key of its own runs as the palette runs it, but not while typing (#168)", () => {
      const newTask = vi.fn();
      const goToTrash = vi.fn();
      mockUiState.shortcutOverrides = { gmail: { newTask: ["Alt+n"], goToTrash: ["g x"], newChat: ["Alt+c"] } };
      try {
        // A key pressed before the palette's code is there runs once it is.
        renderHook(() => useKeyboardShortcuts());
        press("n", { code: "KeyN", altKey: true });
        expect(newTask).not.toHaveBeenCalled();
        act(() => setPaletteRunners([{ id: "newTask", run: newTask }, { id: "goToTrash", run: goToTrash }, { id: "newMail", run: vi.fn() }]));
        expect(newTask).toHaveBeenCalledTimes(1);

        press("n", { code: "KeyN", altKey: true });
        expect(newTask).toHaveBeenCalledTimes(2);
        press("g");
        press("x");
        expect(goToTrash).toHaveBeenCalledTimes(1);
        // A command this account does not have (no chat): its key does nothing.
        const chat = new KeyboardEvent("keydown", { key: "c", code: "KeyC", altKey: true, bubbles: true, cancelable: true });
        act(() => {
          document.dispatchEvent(chat);
        });
        expect(chat.defaultPrevented).toBe(false);

        const field = document.createElement("input");
        document.body.appendChild(field);
        field.focus();
        press("n", { code: "KeyN", altKey: true });
        expect(newTask).toHaveBeenCalledTimes(2);
        field.remove();
      } finally {
        clearPaletteRunners();
        mockUiState.shortcutOverrides = {};
      }
    });

    it("Off: no keys at all", () => {
      mockUiState.shortcutPreset = "off";
      renderHook(() => useKeyboardShortcuts());
      press("Escape");
      press("?");
      press("I", { shiftKey: true });
      expect(mockUiState.selectMessage).not.toHaveBeenCalled();
      expect(mockUiState.setShortcutsOpen).not.toHaveBeenCalled();
      expect(updateFlags).not.toHaveBeenCalled();
    });
  });
});
