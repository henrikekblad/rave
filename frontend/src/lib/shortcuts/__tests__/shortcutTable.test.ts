import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { BINDABLE_ACTIONS, resolveBindings, withoutAdvanced } from "../presets";
import { renderShortcutTable, shortcutTable } from "../shortcutTable";

// The server's copy of the shortcut sets (backend/crates/mcp/shortcuts.json,
// read by the MCP tool list_shortcuts) is this app's table written out: one
// source, and this test fails when they drift (#251).
const here = dirname(fileURLToPath(import.meta.url));
const FILE = join(here, "../../../../../backend/crates/mcp/shortcuts.json");

describe("the shortcut table for the server", () => {
  it("is what backend/crates/mcp/shortcuts.json holds (UPDATE_SHORTCUT_TABLE=1 writes it)", () => {
    if (process.env.UPDATE_SHORTCUT_TABLE === "1") writeFileSync(FILE, renderShortcutTable());
    expect(readFileSync(FILE, "utf8")).toBe(renderShortcutTable());
  });

  it("lists every action once, with a name", () => {
    const ids = shortcutTable().actions.map((a) => a.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect([...ids].sort()).toEqual([...BINDABLE_ACTIONS].sort());
    expect(shortcutTable().actions.every((a) => a.name.trim() !== "")).toBe(true);
  });

  it("resolves as the app does: a set's keys, the user's on top, Gmail's advanced keys off", () => {
    // The server's resolution (mcp/tools/shortcuts.rs) is tested on the same cases.
    const t = shortcutTable();
    expect(t.bindings.gmail.archive).toEqual(resolveBindings("gmail").archive);
    expect(resolveBindings("gmail", { archive: ["y"], spam: [] }).archive).toEqual(["y"]);
    expect(withoutAdvanced(resolveBindings("gmail")).archivePrev).toBeUndefined();
    expect(t.advanced).toContain("archivePrev");
    expect(t.bindings.off).toBeUndefined();
  });
});
