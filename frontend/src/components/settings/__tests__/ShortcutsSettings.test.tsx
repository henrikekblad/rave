import { fireEvent, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { useUiStore } from "@/stores/useUiStore";
import { ShortcutsSettings } from "../ShortcutsSettings";

const updatePrefs = vi.fn();
const { prefs } = vi.hoisted(() => ({ prefs: { keyboard_shortcuts: "gmail" as string } }));
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useDisplayPreferences: () => ({ data: prefs, isLoading: false }),
  useUpdateDisplayPreferences: () => ({ mutate: updatePrefs }),
}));
// The palette's commands on this account: no chat, so no New chat.
vi.mock("@/components/shared/paletteCommands", () => ({
  usePaletteCommands: () => ({
    commands: [
      { id: "newMail", shortcut: "compose" },
      { id: "newTask", shortcut: "newTask" },
      { id: "goToTrash", shortcut: "goToTrash" },
      { id: "settings-reading" },
    ],
  }),
}));

const row = (action: string) => document.querySelector(`[data-shortcut-edit="${action}"]`);

describe("Settings → Keyboard shortcuts (#168)", () => {
  beforeEach(() => {
    updatePrefs.mockClear();
    prefs.keyboard_shortcuts = "gmail";
    useUiStore.setState({ shortcutPreset: "gmail", shortcutOverrides: {} });
  });

  it("the set is picked by the mail program whose keys you know, and saved with the account", () => {
    renderWithIntl(<ShortcutsSettings />);
    const radios = screen.getAllByRole("radio") as HTMLInputElement[];
    expect(radios.map((r) => r.value)).toEqual(["gmail", "outlook", "thunderbird", "off"]);
    expect(radios[0].checked).toBe(true);
    expect(screen.getByText("N writes, Ctrl+R replies, Q marks as read.")).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: /Thunderbird/ }));
    expect(updatePrefs).toHaveBeenCalledWith({ keyboard_shortcuts: "thunderbird" });
    expect(useUiStore.getState().shortcutPreset).toBe("thunderbird");
  });

  it("lists the set's actions and the palette's commands this account has, Mark all as read always", () => {
    renderWithIntl(<ShortcutsSettings />);
    expect(row("archive")).toBeTruthy();
    expect(row("newTask")).toBeTruthy();
    expect(row("goToTrash")).toBeTruthy();
    expect(row("markAllMailRead")).toBeTruthy();
    expect(row("newChat")).toBeNull();
    // New mail is Compose: listed once, as the set's action.
    expect(row("newMail")).toBeNull();
  });

  it("with shortcuts off there is nothing to change, and the ? list is still offered", () => {
    prefs.keyboard_shortcuts = "off";
    renderWithIntl(<ShortcutsSettings />);
    expect(screen.getByTestId("shortcut-keys-off")).toBeTruthy();
    expect(row("archive")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show" }));
    expect(useUiStore.getState().shortcutsOpen).toBe(true);
    useUiStore.getState().setShortcutsOpen(false);
  });
});
