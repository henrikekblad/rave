"use client";

import { useMemo } from "react";
import { useUiStore } from "@/stores/useUiStore";
import { bindingText, chordMatches, hasCommandModifier, isMacPlatform, parseBinding } from "./engine";
import {
  DEFAULT_SHORTCUT_PRESET,
  PALETTE_ACTIONS,
  presetBindings,
  resolveBindings,
  withoutAdvanced,
  type BindableAction,
  type ShortcutBindings,
} from "./presets";

/**
 * The keys in use now: the chosen set with the user's own keys on top (and
 * without Gmail's advanced ones when they are turned off in the ? list). Read
 * when a key is pressed (outside React); everything that handles or shows a
 * shortcut goes through this or the hook below, so they always agree.
 */
export function currentShortcutBindings(): ShortcutBindings {
  const { shortcutPreset, shortcutOverrides, shortcutAdvanced } = useUiStore.getState();
  const all = resolveBindings(shortcutPreset, shortcutOverrides[shortcutPreset]);
  return shortcutAdvanced !== false || shortcutPreset !== "gmail" ? all : withoutAdvanced(all);
}

/** The keys in use now (see currentShortcutBindings), following changes. */
export function useShortcutBindings(): ShortcutBindings {
  const preset = useUiStore((s) => s.shortcutPreset);
  const overrides = useUiStore((s) => s.shortcutOverrides[s.shortcutPreset]);
  const advanced = useUiStore((s) => s.shortcutAdvanced);
  return useMemo(() => {
    const all = resolveBindings(preset, overrides);
    return advanced !== false || preset !== "gmail" ? all : withoutAdvanced(all);
  }, [preset, overrides, advanced]);
}

/**
 * Whether any of the palette's own commands has a key now (the user's own,
 * issue #168): the palette is then mounted (closed) from the start, so its
 * commands can run from their keys.
 */
export function usePaletteKeysInUse(): boolean {
  return useUiStore((s) => {
    if (s.shortcutPreset === "off") return false;
    // Before the preferences have loaded the overrides may not be there yet.
    const own = s.shortcutOverrides?.[s.shortcutPreset];
    return PALETTE_ACTIONS.some((a) => (own?.[a]?.length ?? 0) > 0);
  });
}

/** The first key of an action as plain text for a tooltip ("B", "Ctrl+Enter"), or null when it has none. */
export function shortcutHint(bindings: ShortcutBindings, action: BindableAction, mac = isMacPlatform()): string | null {
  const first = bindings[action]?.[0];
  if (!first) return null;
  return bindingText(first, mac);
}

/**
 * Whether a keydown in the command palette or the global search is one of an
 * action's Ctrl/⌘/Alt keys: there they close the dialog or switch to the
 * other one. Keys that type text (`/` for the global search in the Outlook
 * set) are left to the field. When the set in use gives the action no such
 * key (the Off set, or the user's own keys), the default set's count, so
 * Ctrl/⌘+P still closes the palette instead of printing the page.
 */
export function isDialogKey(bindings: ShortcutBindings, action: BindableAction, e: KeyboardEvent): boolean {
  const commandKeys = (list: readonly string[] | undefined) =>
    (list ?? []).map(parseBinding).filter((chords) => chords.length === 1 && hasCommandModifier(chords[0]));
  let keys = commandKeys(bindings[action]);
  if (keys.length === 0) keys = commandKeys(presetBindings(DEFAULT_SHORTCUT_PRESET)[action]);
  return keys.some(([chord]) => chordMatches(chord, e));
}
