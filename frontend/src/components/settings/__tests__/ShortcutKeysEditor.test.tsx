import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { answerConfirm } from "@/test/confirm";
import { useUiStore } from "@/stores/useUiStore";
import { ShortcutKeysEditor } from "../ShortcutKeysEditor";

const updatePrefs = vi.fn();
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useUpdateDisplayPreferences: () => ({ mutate: updatePrefs }),
}));

const row = (action: string) => document.querySelector(`[data-shortcut-edit="${action}"]`) as HTMLElement;
const keysOf = (action: string) => Array.from(row(action).querySelectorAll("kbd")).map((k) => k.textContent);
const recorder = () => document.querySelector("[data-shortcut-recorder]") as HTMLElement;
const press = (key: string, init: KeyboardEventInit = {}) => fireEvent.keyDown(recorder(), { key, ...init });

function open(preset: "gmail" | "outlook" | "thunderbird" = "gmail") {
  renderWithIntl(<ShortcutKeysEditor preset={preset} paletteActions={["newTask", "goToTrash", "toggleTheme"]} />);
}

describe("Settings → Keyboard shortcuts: the keys", () => {
  beforeEach(() => {
    updatePrefs.mockClear();
    useUiStore.setState({ shortcutPreset: "gmail", shortcutOverrides: {} });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("lists every action of the set with its keys", () => {
    open();
    expect(keysOf("archive")).toEqual(["E"]);
    expect(keysOf("goInbox")).toEqual(["G", "I"]);
    expect(within(row("toggleRead")).getByText("No key")).toBeTruthy();
    expect(screen.queryByText("Changed")).toBeNull();
  });

  it("clicking a key records a new one in its place, saved for this set only", () => {
    open();
    fireEvent.click(screen.getByRole("button", { name: "Change E (Archive)" }));
    expect(document.activeElement).toBe(recorder());
    press("y", { code: "KeyY", ctrlKey: true });
    expect(updatePrefs).toHaveBeenCalledWith({ shortcut_overrides: { preset: "gmail", actions: { archive: ["Mod+y"] } } });
    expect(useUiStore.getState().shortcutOverrides).toEqual({ gmail: { archive: ["Mod+y"] } });
    expect(keysOf("archive")).toEqual(["Ctrl", "Y"]);
    expect(within(row("archive")).getByText("Changed")).toBeTruthy();
    expect(screen.getByText("1 changed")).toBeTruthy();
  });

  it("a plain key waits for a second one: two keys make a sequence, one alone is taken after a moment", () => {
    vi.useFakeTimers();
    open();
    fireEvent.click(screen.getByRole("button", { name: "Add a key for Archive" }));
    press("y", { code: "KeyY" });
    expect(updatePrefs).not.toHaveBeenCalled();
    press("x", { code: "KeyX" });
    expect(updatePrefs).toHaveBeenLastCalledWith({ shortcut_overrides: { preset: "gmail", actions: { archive: ["e", "y x"] } } });

    fireEvent.click(screen.getByRole("button", { name: "Add a key for Star / unstar" }));
    press("w", { code: "KeyW" });
    act(() => {
      vi.advanceTimersByTime(1600);
    });
    expect(updatePrefs).toHaveBeenLastCalledWith({ shortcut_overrides: { preset: "gmail", actions: { star: ["s", "w"] } } });
  });

  it("refuses keys the browser keeps, and Esc cancels", () => {
    open();
    fireEvent.click(screen.getByRole("button", { name: "Change E (Archive)" }));
    press("w", { code: "KeyW", ctrlKey: true });
    expect(screen.getByRole("alert").textContent).toBe("Ctrl+W belongs to the browser or the system. Choose another key.");
    expect(updatePrefs).not.toHaveBeenCalled();
    press("Escape");
    expect(recorder()).toBeNull();
    expect(keysOf("archive")).toEqual(["E"]);
    expect(updatePrefs).not.toHaveBeenCalled();
  });

  it("a key another action has is moved only after asking", async () => {
    open();
    fireEvent.click(screen.getByRole("button", { name: "Change E (Archive)" }));
    press("Enter", { ctrlKey: true });
    const text = await answerConfirm("Cancel");
    expect(text).toBe("Ctrl+Enter is already used for Send (while writing). Use it for Archive instead? It is taken away from there.");
    expect(updatePrefs).not.toHaveBeenCalled();
    expect(keysOf("send")).toEqual(["Ctrl", "Enter"]);

    fireEvent.click(screen.getByRole("button", { name: "Change E (Archive)" }));
    press("Enter", { ctrlKey: true });
    await answerConfirm("Use it here");
    expect(updatePrefs).toHaveBeenLastCalledWith({ shortcut_overrides: { preset: "gmail", actions: { archive: ["Mod+Enter"], send: [] } } });
    expect(within(row("send")).getByText("No key")).toBeTruthy();
  });

  it("× takes a key away; ↺ gives the action the set's keys again", () => {
    open();
    fireEvent.click(screen.getByRole("button", { name: "Remove Delete from Delete (move to Trash)" }));
    expect(updatePrefs).toHaveBeenLastCalledWith({ shortcut_overrides: { preset: "gmail", actions: { delete: ["#", "Backspace"] } } });
    expect(keysOf("delete")).toEqual(["#", "Backspace"]);
    fireEvent.click(screen.getByRole("button", { name: "Delete (move to Trash): back to the Gmail keys" }));
    expect(updatePrefs).toHaveBeenLastCalledWith({ shortcut_overrides: { preset: "gmail", actions: { delete: null } } });
    expect(keysOf("delete")).toEqual(["#", "Delete", "Backspace"]);
    expect(useUiStore.getState().shortcutOverrides).toEqual({});
  });

  it("Reset all puts the set back after asking", async () => {
    useUiStore.setState({ shortcutOverrides: { gmail: { archive: ["y"] }, outlook: { archive: ["Ctrl+e"] } } });
    open();
    fireEvent.click(screen.getByRole("button", { name: "Reset all" }));
    await answerConfirm("Reset all");
    expect(updatePrefs).toHaveBeenLastCalledWith({ shortcut_overrides: { preset: "gmail", reset: true } });
    expect(useUiStore.getState().shortcutOverrides).toEqual({ outlook: { archive: ["Ctrl+e"] } });
    expect(screen.queryByRole("button", { name: "Reset all" })).toBeNull();
  });

  it("Import puts a file's keys in place of the set's changes after asking", async () => {
    useUiStore.setState({ shortcutOverrides: { gmail: { delete: ["d"] } } });
    open();
    const text = JSON.stringify({ kind: "rave-keyboard-shortcuts", version: 1, set: "gmail", keys: { archive: ["y"] } });
    const file = new File([text], "keys.json", { type: "application/json" });
    fireEvent.change(screen.getByTestId("shortcut-import-file"), { target: { files: [file] } });
    await answerConfirm("Import");
    expect(useUiStore.getState().shortcutOverrides).toEqual({ gmail: { archive: ["y"] } });
    expect(keysOf("archive")).toEqual(["Y"]);
  });

  it("Export saves the set's keys as a file", () => {
    const createObjectURL = vi.fn(() => "blob:keys");
    const revoke = vi.fn();
    Object.assign(URL, { createObjectURL, revokeObjectURL: revoke });
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    open();
    fireEvent.click(screen.getByRole("button", { name: "Export" }));
    expect(createObjectURL).toHaveBeenCalled();
    expect(click).toHaveBeenCalled();
    click.mockRestore();
  });

  it("lists the palette's commands this account has under Commands, to give them keys (#168)", () => {
    open();
    const commands = screen.getByRole("region", { name: "Commands" });
    expect(within(commands).getByText("New task")).toBeTruthy();
    expect(within(row("newTask")).getByText("No key")).toBeTruthy();
    expect(row("newChat")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Add a key for New task" }));
    press("n", { code: "KeyN", altKey: true });
    expect(updatePrefs).toHaveBeenLastCalledWith({ shortcut_overrides: { preset: "gmail", actions: { newTask: ["Alt+n"] } } });
    expect(keysOf("newTask")).toEqual(["Alt", "N"]);
  });

  it("a command not offered here keeps its row while it has a key, so the key can be taken away", () => {
    useUiStore.setState({ shortcutOverrides: { gmail: { newChat: ["Alt+c"] } } });
    open();
    expect(keysOf("newChat")).toEqual(["Alt", "C"]);
  });

  it("a key of a set's action given to a command is moved only after asking", async () => {
    open();
    fireEvent.click(screen.getByRole("button", { name: "Add a key for Go to Trash" }));
    // E then X: a sequence that starts with Archive's E would never run.
    press("e", { code: "KeyE" });
    press("x", { code: "KeyX" });
    const text = await answerConfirm("Use it here");
    expect(text).toBe("E is already used for Archive. Use it for Go to Trash instead? It is taken away from there.");
    expect(updatePrefs).toHaveBeenLastCalledWith({ shortcut_overrides: { preset: "gmail", actions: { goToTrash: ["e x"], archive: [] } } });
  });

  it("the search finds actions and commands by name and by key", () => {
    open();
    const search = screen.getByTestId("shortcut-search");
    fireEvent.change(search, { target: { value: "task" } });
    expect(row("newTask")).toBeTruthy();
    expect(row("makeTask")).toBeTruthy();
    expect(row("archive")).toBeNull();
    fireEvent.change(search, { target: { value: "g i" } });
    expect(row("goInbox")).toBeTruthy();
    expect(row("newTask")).toBeNull();
    fireEvent.change(search, { target: { value: "ctrl enter" } });
    expect(row("send")).toBeTruthy();
    fireEvent.change(search, { target: { value: "zzzz" } });
    expect(screen.getByRole("status").textContent).toBe("Nothing matches “zzzz”.");
  });

  it("shows each set's own changes", () => {
    useUiStore.setState({ shortcutPreset: "outlook", shortcutOverrides: { gmail: { archive: ["y"] }, outlook: { archive: ["Ctrl+e"] } } });
    open("outlook");
    expect(keysOf("archive")).toEqual(["Ctrl", "E"]);
    expect(screen.getByText(/Change single keys of the Outlook set/)).toBeTruthy();
  });
});
