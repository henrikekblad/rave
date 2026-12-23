import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { expectFocusTrapped, expectModalDialog, expectNoAxeViolations } from "@/test/dialog";

const { mockUiState } = vi.hoisted(() => ({
  mockUiState: {
    shortcutsOpen: true,
    effectiveAnimationMode: "off" as const,
    shortcutPreset: "gmail" as "gmail" | "outlook" | "thunderbird" | "off",
    shortcutOverrides: {} as Record<string, Record<string, string[]>>,
    shortcutAdvanced: true,
    setShortcutAdvanced: vi.fn(),
    viewMode: "mail" as "mail" | "tasks" | "notes" | "files",
    setShortcutsOpen: vi.fn(),
    setViewMode: vi.fn(),
    setSettingsTab: vi.fn(),
  },
}));

vi.mock("@/stores/useUiStore", () => {
  const useUiStore = (selector: (state: typeof mockUiState) => unknown) => selector(mockUiState);
  useUiStore.getState = () => mockUiState;
  return { useUiStore };
});

const { updatePrefs } = vi.hoisted(() => ({ updatePrefs: vi.fn() }));
vi.mock("@/hooks/useDisplayPreferences", () => ({ useUpdateDisplayPreferences: () => ({ mutate: updatePrefs }) }));

import { KeyboardShortcuts } from "../KeyboardShortcuts";

const row = (action: string) => document.querySelector(`[data-shortcut-action="${action}"]`) as HTMLElement | null;
const keysOf = (action: string) => Array.from(row(action)?.querySelectorAll("kbd") ?? []).map((k) => k.textContent);

describe("KeyboardShortcuts dialog", () => {
  beforeEach(() => {
    mockUiState.shortcutPreset = "gmail";
    mockUiState.viewMode = "mail";
    mockUiState.setShortcutsOpen.mockClear();
  });

  it("is a modal dialog: named, focus trapped, Escape asks to close", async () => {
    render(<KeyboardShortcuts />);
    const dialog = await screen.findByRole("dialog", { name: "Keyboard Shortcuts" });
    expectModalDialog(dialog, { name: "Keyboard Shortcuts" });
    expectFocusTrapped(dialog);
    await expectNoAxeViolations(dialog);
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(mockUiState.setShortcutsOpen).toHaveBeenCalledWith(false);
  });

  it("shows the Gmail set's keys, grouped", () => {
    render(<KeyboardShortcuts />);
    expect(screen.getByTestId("shortcut-set-name").textContent).toBe("Shortcut set: Gmail");
    for (const group of ["Compose", "Navigation", "Actions", "Selection", "Jumping"]) {
      expect(screen.getByRole("heading", { name: group })).toBeTruthy();
    }
    expect(keysOf("backToList")).toEqual(["U", "Esc"]);
    expect(keysOf("markRead")).toEqual(["Shift", "I"]);
    expect(keysOf("goInbox")).toEqual(["G", "I"]);
    expect(within(row("goInbox")!).getByText("then")).toBeTruthy();
    expect(keysOf("send")).toEqual(["Ctrl", "Enter"]);
    // Ctrl+K opens the global search; / is the view's own search field, as Gmail's search box.
    expect(keysOf("globalSearch")).toEqual(["Ctrl", "K"]);
    expect(keysOf("search")).toEqual(["/"]);
    // Gmail's jumps: g a All mail, g Shift+A Archive, g k Tasks; the Calendar has no key.
    expect(keysOf("goAllMail")).toEqual(["G", "A"]);
    expect(keysOf("goArchive")).toEqual(["G", "Shift", "A"]);
    expect(keysOf("goTasks")).toEqual(["G", "K"]);
    expect(row("goCalendar")).toBeNull();
    // Thunderbird's toggle-read key is not in Gmail's set.
    expect(row("toggleRead")).toBeNull();
  });

  it("lists the open task's keys in the Tasks view only", () => {
    mockUiState.viewMode = "tasks";
    const { unmount } = render(<KeyboardShortcuts />);
    const section = screen.getByTestId("shortcuts-task-panel");
    expect(within(section).getByRole("heading", { name: "Open task (tasks view)" })).toBeTruthy();
    expect(Array.from(section.querySelectorAll("kbd")).map((k) => k.textContent)).toEqual(["e", "c", "a", "l", "m", "d", "Esc"]);
    expect(within(section).getByText("Edit the notes")).toBeTruthy();
    unmount();
    mockUiState.viewMode = "mail";
    render(<KeyboardShortcuts />);
    expect(screen.queryByTestId("shortcuts-task-panel")).toBeNull();
  });

  it("lists Files' keys in the Files view only", () => {
    mockUiState.viewMode = "files";
    const { unmount } = render(<KeyboardShortcuts />);
    const section = screen.getByTestId("shortcuts-files");
    expect(within(section).getByRole("heading", { name: "Files" })).toBeTruthy();
    expect(Array.from(section.querySelectorAll("kbd")).map((k) => k.textContent)).toEqual(["j", "k", "↑ ↓", "Delete", "F2", "Backspace"]);
    expect(within(section).getByText("Details: next file")).toBeTruthy();
    unmount();
    mockUiState.viewMode = "mail";
    render(<KeyboardShortcuts />);
    expect(screen.queryByTestId("shortcuts-files")).toBeNull();
  });

  it("lists the note tab keys in the Notes view only", () => {
    mockUiState.viewMode = "notes";
    const { unmount } = render(<KeyboardShortcuts />);
    expect(screen.getByRole("heading", { name: "Notes" })).toBeTruthy();
    expect(keysOf("noteTabClose")).toEqual(["Alt", "W"]);
    expect(keysOf("noteTabNext")).toEqual(["Alt", "→"]);
    expect(keysOf("noteTabPrev")).toEqual(["Alt", "←"]);
    expect(keysOf("noteTabReopen")).toEqual(["Alt", "Shift", "T"]);
    unmount();
    mockUiState.viewMode = "mail";
    render(<KeyboardShortcuts />);
    expect(row("noteTabClose")).toBeNull();
  });

  it("follows the set in use", () => {
    mockUiState.shortcutPreset = "outlook";
    render(<KeyboardShortcuts />);
    expect(screen.getByTestId("shortcut-set-name").textContent).toBe("Shortcut set: Outlook");
    expect(keysOf("compose")).toEqual(["N"]);
    expect(keysOf("markRead")).toEqual(["Q", "Ctrl", "Q"]);
    expect(row("select")).toBeNull();
    expect(screen.queryByRole("heading", { name: "Selection" })).toBeTruthy();
  });

  it("Gmail's advanced keys can be turned off, for this account", () => {
    render(<KeyboardShortcuts />);
    expect(keysOf("expandAll")).toEqual([";"]);
    const toggle = screen.getByRole("switch", { name: "Advanced shortcuts" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle);
    expect(mockUiState.setShortcutAdvanced).toHaveBeenCalledWith(false);
    expect(updatePrefs).toHaveBeenLastCalledWith({ keyboard_advanced: false });
  });

  it("with the advanced keys off they are not listed", () => {
    mockUiState.shortcutAdvanced = false;
    try {
      render(<KeyboardShortcuts />);
      expect(row("expandAll")).toBeNull();
      expect(row("archivePrev")).toBeNull();
      expect(keysOf("archive")).toEqual(["E"]);
      expect(screen.getByRole("switch", { name: "Advanced shortcuts" }).getAttribute("aria-checked")).toBe("false");
    } finally {
      mockUiState.shortcutAdvanced = true;
    }
  });

  it("shows the user's own keys in place of the set's", () => {
    mockUiState.shortcutOverrides = { gmail: { archive: ["y"], spam: [] } };
    try {
      render(<KeyboardShortcuts />);
      expect(screen.getByTestId("shortcut-set-name").textContent).toBe("Shortcut set: Gmail, with your own keys");
      expect(keysOf("archive")).toEqual(["Y"]);
      // An action whose keys were all taken away is not listed.
      expect(row("spam")).toBeNull();
      expect(keysOf("reply")).toEqual(["R"]);
    } finally {
      mockUiState.shortcutOverrides = {};
    }
  });

  it("says when shortcuts are off and how to turn them on", () => {
    mockUiState.shortcutPreset = "off";
    render(<KeyboardShortcuts />);
    expect(screen.getByText("Keyboard shortcuts are off.")).toBeTruthy();
    expect(screen.getByText(/Turn them on in Settings/)).toBeTruthy();
    expect(document.querySelector("[data-shortcut-action]")).toBeNull();
  });

  it("lists the palette's commands that have keys of the user's own, under Commands (#168)", () => {
    mockUiState.shortcutOverrides = { gmail: { newTask: ["Alt+n"] } };
    try {
      render(<KeyboardShortcuts />);
      const group = screen.getByRole("region", { name: "Commands" });
      expect(within(group).getByText("New task")).toBeTruthy();
      expect(keysOf("newTask")).toEqual(["Alt", "N"]);
      expect(row("goToTrash")).toBeNull();
    } finally {
      mockUiState.shortcutOverrides = {};
    }
  });

  it("Change opens Settings → Keyboard shortcuts", () => {
    render(<KeyboardShortcuts />);
    fireEvent.click(screen.getByRole("button", { name: "Change" }));
    expect(mockUiState.setShortcutsOpen).toHaveBeenCalledWith(false);
    expect(mockUiState.setViewMode).toHaveBeenCalledWith("settings");
    expect(mockUiState.setSettingsTab).toHaveBeenCalledWith("shortcuts");
  });
});
