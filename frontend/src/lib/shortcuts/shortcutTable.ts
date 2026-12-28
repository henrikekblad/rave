/**
 * The keyboard shortcut sets as one static table for the server (board card
 * #251, issue #168): the MCP tool `list_shortcuts` gives an agent the user's
 * actions with their keys, resolved as this app resolves them
 * (resolveBindings, withoutAdvanced). The sets live here in presets.ts; the
 * server reads backend/crates/mcp/shortcuts.json, which is this table written
 * out. A test (shortcutTable.test.ts) fails when the two differ; run it with
 * UPDATE_SHORTCUT_TABLE=1 to write the file again.
 */
import { EN_MESSAGES } from "@/lib/i18n/messages";
import {
  ADVANCED_ACTIONS,
  DEFAULT_SHORTCUT_PRESET,
  NOTES_ONLY,
  PALETTE_ACTIONS,
  SHORTCUT_GROUPS,
  SHORTCUT_PRESETS,
  isPaletteAction,
  presetBindings,
  type BindableAction,
  type BindableGroupId,
} from "./presets";

export interface ShortcutTable {
  comment: string;
  default_set: string;
  sets: readonly string[];
  /** Gmail's advanced keys, which the user can turn off (keyboard_advanced). */
  advanced: string[];
  /** Every action a key can be given to, in the order of Settings → Keyboard shortcuts. */
  actions: { id: BindableAction; group: BindableGroupId; name: string; notes_only?: true }[];
  /** Each set's own keys (binding syntax: engine.ts). */
  bindings: Record<string, Record<string, readonly string[]>>;
}

/** The English name of an action, as Settings → Keyboard shortcuts shows it. */
function englishName(a: BindableAction): string {
  return isPaletteAction(a) ? EN_MESSAGES.commandPalette.labels[a] : EN_MESSAGES.shortcuts.actions[a];
}

export function shortcutTable(): ShortcutTable {
  const actions: ShortcutTable["actions"] = [
    ...SHORTCUT_GROUPS.flatMap((g) =>
      g.actions.map((id) => ({ id, group: g.id, name: englishName(id), ...(NOTES_ONLY.has(id) ? { notes_only: true as const } : {}) })),
    ),
    ...PALETTE_ACTIONS.map((id) => ({ id, group: "commands" as const, name: englishName(id) })),
  ];
  const bindings: ShortcutTable["bindings"] = {};
  for (const set of SHORTCUT_PRESETS) {
    if (set === "off") continue;
    const own = presetBindings(set);
    bindings[set] = Object.fromEntries(actions.flatMap((a) => (own[a.id] ? [[a.id, own[a.id]!]] : [])));
  }
  return {
    comment: "Generated from frontend/src/lib/shortcuts/presets.ts (shortcutTable.ts); do not edit. UPDATE_SHORTCUT_TABLE=1 bunx vitest run src/lib/shortcuts writes it.",
    default_set: DEFAULT_SHORTCUT_PRESET,
    sets: SHORTCUT_PRESETS,
    advanced: [...ADVANCED_ACTIONS],
    actions,
    bindings,
  };
}

/** The table as the file holds it. */
export function renderShortcutTable(): string {
  return `${JSON.stringify(shortcutTable(), null, 2)}\n`;
}
