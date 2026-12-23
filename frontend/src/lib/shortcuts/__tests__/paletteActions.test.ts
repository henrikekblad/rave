import { afterEach, describe, expect, it, vi } from "vitest";
import { EN_MESSAGES } from "@/lib/i18n/messages";
import { COMMAND_ACTIONS, clearPaletteRunners, runPaletteAction, setPaletteRunners } from "../paletteActions";
import { PALETTE_ACTIONS, SHORTCUT_ACTIONS, isBindableAction, parseShortcutOverrides, resolveBindings } from "../presets";

describe("palette commands as keyboard actions (#168)", () => {
  afterEach(() => {
    clearPaletteRunners();
    vi.useRealTimers();
  });

  it("every palette command has an action, and each palette-only action is one command", () => {
    expect(Object.keys(COMMAND_ACTIONS).sort()).toEqual(Object.keys(EN_MESSAGES.commandPalette.labels).sort());
    for (const action of Object.values(COMMAND_ACTIONS)) expect(isBindableAction(action), action).toBe(true);
    const own = Object.entries(COMMAND_ACTIONS).filter(([, a]) => (PALETTE_ACTIONS as readonly string[]).includes(a));
    // A palette-only action is named as its command, and every one is used.
    for (const [key, action] of own) expect(action).toBe(key);
    expect(own.map(([, a]) => a).sort()).toEqual([...PALETTE_ACTIONS].sort());
    // The two kinds never share a name, and the server takes the names (ASCII letters and digits).
    for (const a of PALETTE_ACTIONS) {
      expect((SHORTCUT_ACTIONS as readonly string[]).includes(a), a).toBe(false);
      expect(a).toMatch(/^[A-Za-z0-9]{1,40}$/);
    }
  });

  it("palette commands' own keys are kept and used like a set's actions", () => {
    const overrides = parseShortcutOverrides({ gmail: { newTask: ["Alt+n"], bogus: ["x"] } });
    expect(overrides).toEqual({ gmail: { newTask: ["Alt+n"] } });
    expect(resolveBindings("gmail", overrides.gmail).newTask).toEqual(["Alt+n"]);
    expect(resolveBindings("off", overrides.gmail).newTask).toBeUndefined();
  });

  it("runs a command the palette has, not one it lacks; a key before the palette loaded runs once it has, if soon", () => {
    vi.useFakeTimers();
    const newTask = vi.fn();
    expect(runPaletteAction("newTask")).toBe(true);
    setPaletteRunners([{ id: "newTask", run: newTask }]);
    expect(newTask).toHaveBeenCalledTimes(1);
    expect(runPaletteAction("newChat")).toBe(false);
    expect(runPaletteAction("newTask")).toBe(true);
    expect(newTask).toHaveBeenCalledTimes(2);

    clearPaletteRunners();
    runPaletteAction("newTask");
    vi.advanceTimersByTime(6000);
    setPaletteRunners([{ id: "newTask", run: newTask }]);
    expect(newTask).toHaveBeenCalledTimes(2);
  });
});
