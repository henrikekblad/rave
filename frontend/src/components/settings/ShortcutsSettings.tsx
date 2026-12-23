"use client";

import { Keyboard } from "lucide-react";
import { Button } from "@/components/ui/button";
import { usePaletteCommands } from "@/components/shared/paletteCommands";
import { useDisplayPreferences, useUpdateDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { useTranslations } from "@/lib/i18n";
import {
  DEFAULT_SHORTCUT_PRESET,
  PALETTE_ACTIONS,
  SHORTCUT_PRESETS,
  isPaletteAction,
  isShortcutPreset,
  type PaletteAction,
  type ShortcutPresetId,
} from "@/lib/shortcuts/presets";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";
import { ResetButton, SettingsLoading, SettingsPage, SettingsRow, SettingsSection } from "./SettingsUi";
import { ShortcutKeysEditor } from "./ShortcutKeysEditor";

const noop = () => {};

/**
 * The palette's own commands (no set has a key for them) that this account
 * has, in the palette's order: from the palette's own list, so the two
 * cannot drift apart (chat, Files and Notes only where they are on).
 */
function usePaletteActions(): PaletteAction[] {
  const { commands } = usePaletteCommands({ toggleTheme: noop, dark: false });
  const ids = new Set(commands.flatMap((c) => (c.shortcut && isPaletteAction(c.shortcut) ? [c.shortcut] : [])));
  // Mark all as read is in the palette only while there is unread mail: listed here always.
  ids.add("markAllMailRead");
  return PALETTE_ACTIONS.filter((a) => ids.has(a));
}

/**
 * Settings → Keyboard shortcuts (issue #168): the shortcut set, picked by
 * the mail program whose keys the user knows, then every action and every
 * command of the command palette with its keys, to search, change, clear
 * and reset (ShortcutKeysEditor). Settings → Reading links here.
 */
export function ShortcutsSettings() {
  const { data: prefs, isLoading } = useDisplayPreferences();
  const updatePrefs = useUpdateDisplayPreferences();
  const t = useTranslations("settings.shortcuts");
  const tr = useTranslations("settings.reading");
  const ts = useTranslations("shortcuts");
  const tc = useTranslations("common");
  const paletteActions = usePaletteActions();

  const setShortcutPreset = (preset: ShortcutPresetId) => {
    // At once on this device; saved with the account for the others.
    useUiStore.getState().setShortcutPreset(preset);
    updatePrefs.mutate({ keyboard_shortcuts: preset });
  };

  if (isLoading) return <SettingsLoading label={tr("loading")} />;
  if (!prefs) return null;

  const shortcutPreset = isShortcutPreset(prefs.keyboard_shortcuts) ? prefs.keyboard_shortcuts : DEFAULT_SHORTCUT_PRESET;
  // The set only: the user's own keys stay (Reset all in the list takes those).
  const reset = () => {
    if (shortcutPreset !== DEFAULT_SHORTCUT_PRESET) setShortcutPreset(DEFAULT_SHORTCUT_PRESET);
  };

  return (
    <SettingsPage title={t("title")} description={t("description")}>
      <SettingsSection title={tr("shortcutSet")}>
        <div>
          <SettingsRow id="setting-shortcut-set" label={tr("shortcutSet")} description={t("setDescription")} />
          <div role="radiogroup" aria-label={tr("shortcutSet")} className="-mt-2 grid gap-2 px-4 pb-4 sm:grid-cols-2">
            {SHORTCUT_PRESETS.map((p) => (
              <label
                key={p}
                data-shortcut-preset={p}
                className={cn(
                  "flex cursor-pointer items-start gap-3 rounded-lg border p-3 text-sm transition-colors",
                  p === shortcutPreset ? "border-primary bg-primary/5" : "border-border hover:bg-accent/50",
                )}
              >
                <input
                  type="radio"
                  name="shortcut-set"
                  value={p}
                  checked={p === shortcutPreset}
                  onChange={() => setShortcutPreset(p)}
                  className="mt-0.5 size-4 shrink-0 cursor-pointer accent-primary"
                />
                <span>
                  <span className="block font-medium">{ts(`presets.${p}`)}</span>
                  <span className="block text-xs text-muted-foreground">{t(`hints.${p}`)}</span>
                </span>
              </label>
            ))}
          </div>
        </div>
        <SettingsRow id="setting-shortcuts" label={tr("shortcuts")} description={tr("shortcutsDescription")}>
          <Button variant="outline" size="sm" onClick={() => useUiStore.getState().setShortcutsOpen(true)}>
            <Keyboard className="size-4" /> {tc("show")}
          </Button>
        </SettingsRow>
      </SettingsSection>

      <SettingsSection title={t("keys")}>
        {shortcutPreset === "off" ? (
          <p id="setting-shortcut-keys" data-testid="shortcut-keys-off" className="p-4 text-sm text-muted-foreground">
            {t("offNote")}
          </p>
        ) : (
          <ShortcutKeysEditor preset={shortcutPreset} paletteActions={paletteActions} />
        )}
      </SettingsSection>

      <ResetButton onClick={reset} />
    </SettingsPage>
  );
}
