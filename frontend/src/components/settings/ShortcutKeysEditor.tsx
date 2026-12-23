"use client";

import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { Download, Plus, RotateCcw, Search, Upload, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { confirmDialog } from "@/components/shared/ConfirmDialog";
import { ShortcutKeys } from "@/components/shared/ShortcutKeys";
import { useUpdateDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { useTranslations } from "@/lib/i18n";
import { EN_MESSAGES } from "@/lib/i18n/messages";
import { SEQUENCE_TIMEOUT_MS, bindingText, isMacPlatform } from "@/lib/shortcuts/engine";
import {
  MAX_KEYS_PER_ACTION,
  canStartSequence,
  chordFromEvent,
  exportShortcuts,
  importShortcuts,
  isReservedKey,
  planKeys,
  withKey,
  withShortcutChange,
  type ShortcutChange,
} from "@/lib/shortcuts/customize";
import {
  PALETTE_ACTIONS,
  SHORTCUT_GROUPS,
  isPaletteAction,
  presetBindings,
  resolveBindings,
  type BindableAction,
  type BindableGroupId,
  type PaletteAction,
  type ShortcutPresetId,
} from "@/lib/shortcuts/presets";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";
import { SettingsRow, inputClass } from "./SettingsUi";

/**
 * Listens for the new key while it has the focus: a key with Ctrl, ⌘ or Alt
 * is taken at once; a plain one waits a moment for a second key (a sequence
 * such as G then I). Esc, Tab or a click elsewhere cancels. Keys the browser
 * or the system keeps are refused here (lib/shortcuts/customize.ts).
 */
function KeyRecorder({
  label,
  mac,
  onKey,
  onCancel,
}: {
  label: string;
  mac: boolean;
  onKey: (binding: string) => void;
  onCancel: () => void;
}) {
  const t = useTranslations("shortcuts.custom");
  const ts = useTranslations("shortcuts");
  const ref = useRef<HTMLButtonElement>(null);
  const [first, setFirst] = useState<string | null>(null);
  const [reserved, setReserved] = useState<string | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const done = useRef(false);

  useEffect(() => {
    ref.current?.focus();
    return () => clearTimeout(timer.current);
  }, []);

  const finish = (binding: string | null) => {
    if (done.current) return;
    done.current = true;
    clearTimeout(timer.current);
    if (binding) onKey(binding);
    else onCancel();
  };

  const onKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    // Tab moves on (and so cancels, see onBlur).
    if (e.key === "Tab" && !e.ctrlKey && !e.metaKey && !e.altKey) return;
    // The page's own shortcuts and the button's Enter/Space stay out of it.
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") return finish(null);
    const chord = chordFromEvent(e.nativeEvent, mac);
    if (!chord) return;
    if (isReservedKey(chord, mac)) {
      setReserved(chord);
      return;
    }
    setReserved(null);
    if (first) return finish(`${first} ${chord}`);
    if (!canStartSequence(chord)) return finish(chord);
    setFirst(chord);
    timer.current = setTimeout(() => finish(chord), SEQUENCE_TIMEOUT_MS);
  };

  return (
    <span className="inline-flex flex-col items-start gap-1">
      <button
        ref={ref}
        type="button"
        aria-label={label}
        aria-describedby={reserved ? "shortcut-recorder-reserved" : undefined}
        data-shortcut-recorder=""
        onKeyDown={onKeyDown}
        onBlur={() => finish(null)}
        className="inline-flex min-h-7 items-center gap-1 rounded-md border border-primary bg-primary/10 px-2 py-0.5 text-xs text-primary outline-none ring-2 ring-primary/40"
      >
        {first ? (
          <>
            <ShortcutKeys binding={first} mac={mac} then={ts("then")} />
            <span>{t("waitingForSecond")}</span>
          </>
        ) : (
          t("pressKey")
        )}
      </button>
      {reserved && (
        <span id="shortcut-recorder-reserved" role="alert" className="text-xs text-destructive">
          {t("reserved", { key: bindingText(reserved, mac) })}
        </span>
      )}
    </span>
  );
}

const keyButton =
  "inline-flex items-center rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring";

/** Lower case without accents, for the search. */
const fold = (s: string) => s.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");

/**
 * Settings → Keyboard shortcuts (issues #39 and #168): every action of the
 * set in use, and every command of the command palette this account has
 * (`paletteActions`), with its keys, VS Code style: a search over the names
 * and the keys, then the list. Click a key to record a new one in its place,
 * × to take it away, + to add one, ↺ to give the action the set's keys
 * again. A key another action has is moved only after the user says so.
 * Changes are saved with the account, for this set only.
 */
export function ShortcutKeysEditor({
  preset,
  paletteActions,
}: {
  preset: Exclude<ShortcutPresetId, "off">;
  paletteActions: readonly PaletteAction[];
}) {
  const t = useTranslations("shortcuts.custom");
  const ts = useTranslations("shortcuts");
  const tp = useTranslations("commandPalette");
  const tk = useTranslations("settings.shortcuts");
  const updatePrefs = useUpdateDisplayPreferences();
  const mac = useMemo(() => isMacPlatform(), []);
  const overrides = useUiStore((s) => s.shortcutOverrides[preset]);
  const bindings = useMemo(() => resolveBindings(preset, overrides), [preset, overrides]);
  const defaults = presetBindings(preset);
  const changedCount = Object.keys(overrides ?? {}).length;
  const [query, setQuery] = useState("");
  const [recording, setRecording] = useState<{ action: BindableAction; replacing: string | null } | null>(null);
  const setName = ts(`presets.${preset}`);
  // A palette command by the name the palette gives it.
  const actionName = (a: BindableAction) => (isPaletteAction(a) ? tp(`labels.${a}`) : ts(`actions.${a}`));
  const englishName = (a: BindableAction) =>
    isPaletteAction(a) ? EN_MESSAGES.commandPalette.labels[a] : EN_MESSAGES.shortcuts.actions[a];

  // The search: every word must be in the action's name (shown or English) or its keys ("ctrl", "g i").
  const terms = fold(query).split(/\s+/).filter(Boolean);
  const matches = (a: BindableAction) => {
    if (terms.length === 0) return true;
    const keys = (bindings[a] ?? []).flatMap((b) => [bindingText(b, mac), b]);
    const text = fold([actionName(a), englishName(a), ...keys].join(" "));
    return terms.every((w) => text.includes(w));
  };
  const groups: { id: BindableGroupId; actions: BindableAction[] }[] = [
    ...SHORTCUT_GROUPS,
    // The palette's commands this account has, and any other with a key of its own (to take it away).
    { id: "commands" as const, actions: PALETTE_ACTIONS.filter((a) => paletteActions.includes(a) || (bindings[a]?.length ?? 0) > 0) },
  ]
    .map((g) => ({ ...g, actions: g.actions.filter(matches) }))
    .filter((g) => g.actions.length > 0);

  const save = (change: ShortcutChange) => {
    // At once on this device; saved with the account for the others.
    const ui = useUiStore.getState();
    ui.setShortcutOverrides(withShortcutChange(ui.shortcutOverrides, change));
    updatePrefs.mutate({ shortcut_overrides: change });
  };

  /** Gives an action these keys, asking first when that takes keys from other actions. */
  const propose = async (action: BindableAction, keys: readonly string[]) => {
    const plan = planKeys(preset, overrides, action, keys, mac);
    if (plan.conflicts.length > 0) {
      const taken = [...new Set(plan.conflicts.map((c) => c.binding))].map((b) => bindingText(b, mac)).join(", ");
      const from = [...new Set(plan.conflicts.map((c) => actionName(c.action)))].join(", ");
      const ok = await confirmDialog({
        title: t("conflictTitle"),
        message: t("conflict", { keys: taken, actions: from, action: actionName(action) }),
        confirmLabel: t("moveKey"),
      });
      if (!ok) return;
    }
    save(plan.change);
  };

  const recorded = (action: BindableAction, replacing: string | null, binding: string) => {
    setRecording(null);
    void propose(action, withKey(bindings[action], binding, replacing, mac));
  };

  // Export: the set's keys in use as a JSON file; import puts a file's keys
  // in place of the set's changes (into the set the file was made from).
  const exportKeys = () => {
    const blob = new Blob([JSON.stringify(exportShortcuts(preset, overrides), null, 2) + "\n"], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `rave-shortcuts-${preset}.json`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  };
  const fileRef = useRef<HTMLInputElement>(null);
  const importKeys = async (file: File) => {
    const change = importShortcuts(await file.text(), mac);
    if (!change) {
      toast.error(t("importFailed"));
      return;
    }
    const name = ts(`presets.${change.preset}`);
    const ok = await confirmDialog({ message: t("importConfirm", { name }), confirmLabel: t("import") });
    if (!ok) return;
    save(change);
    toast.success(t("imported", { name }));
  };

  const resetAll = async () => {
    const ok = await confirmDialog({ message: t("resetAllConfirm", { name: setName }), confirmLabel: t("resetAll") });
    if (ok) save({ preset, reset: true });
  };

  return (
    <div>
      <SettingsRow
        id="setting-shortcut-keys"
        label={t("title")}
        description={
          <>
            {t("description", { name: setName })}
            {changedCount > 0 && <span className="ml-1 font-medium text-foreground">{t("changedCount", { count: changedCount })}</span>}
          </>
        }
      >
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="ghost" size="sm" onClick={exportKeys}>
            <Download className="size-4" /> {t("export")}
          </Button>
          <Button variant="ghost" size="sm" onClick={() => fileRef.current?.click()}>
            <Upload className="size-4" /> {t("import")}
          </Button>
          <input
            ref={fileRef}
            type="file"
            accept="application/json,.json"
            className="hidden"
            data-testid="shortcut-import-file"
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              if (file) void importKeys(file);
            }}
          />
          {changedCount > 0 && (
            <Button variant="ghost" size="sm" onClick={() => void resetAll()}>
              <RotateCcw className="size-4" /> {t("resetAll")}
            </Button>
          )}
        </div>
      </SettingsRow>
      <div id="shortcut-keys-list" className="-mt-2 space-y-4 px-4 pb-4" data-testid="shortcut-keys-editor">
        <p className="text-xs text-muted-foreground">{t("howTo")}</p>
        <div className="relative">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden />
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={tk("searchPlaceholder")}
            aria-label={tk("searchPlaceholder")}
            data-testid="shortcut-search"
            className={cn(inputClass, "pl-8")}
          />
        </div>
        {groups.length === 0 && (
          <p className="py-2 text-sm text-muted-foreground" role="status">
            {tk("noMatches", { query: query.trim() })}
          </p>
        )}
        {groups.map((g) => (
          <section key={g.id} aria-labelledby={`shortcut-edit-group-${g.id}`}>
            <h4 id={`shortcut-edit-group-${g.id}`} className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
              {ts(`groups.${g.id}`)}
            </h4>
            <ul className="divide-y divide-border/60">
              {g.actions.map((action) => {
                const keys = bindings[action] ?? [];
                const changed = overrides?.[action] !== undefined;
                const name = actionName(action);
                const recordingHere = recording?.action === action;
                return (
                  <li key={action} data-shortcut-edit={action} className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 py-1.5">
                    <span className="min-w-40 flex-1 text-sm">
                      {name}
                      {changed && <span className="ml-2 text-xs text-primary">{t("changed")}</span>}
                    </span>
                    <span className="flex flex-wrap items-center justify-end gap-1">
                      {keys.length === 0 && !recordingHere && <span className="text-xs text-muted-foreground">{t("noKey")}</span>}
                      {keys.map((b) =>
                        recordingHere && recording.replacing === b ? (
                          <KeyRecorder
                            key={b}
                            mac={mac}
                            label={t("recordFor", { action: name })}
                            onKey={(nb) => recorded(action, b, nb)}
                            onCancel={() => setRecording(null)}
                          />
                        ) : (
                          <span key={b} className="inline-flex items-center rounded-md">
                            <button
                              type="button"
                              className={cn(keyButton, "px-0.5")}
                              aria-label={t("changeKey", { key: bindingText(b, mac), action: name })}
                              title={t("changeKey", { key: bindingText(b, mac), action: name })}
                              onClick={() => setRecording({ action, replacing: b })}
                            >
                              <ShortcutKeys binding={b} mac={mac} then={ts("then")} />
                            </button>
                            <button
                              type="button"
                              className={keyButton}
                              aria-label={t("removeKey", { key: bindingText(b, mac), action: name })}
                              title={t("removeKey", { key: bindingText(b, mac), action: name })}
                              onClick={() => void propose(action, keys.filter((k) => k !== b))}
                            >
                              <X className="size-3.5" />
                            </button>
                          </span>
                        ),
                      )}
                      {recordingHere && recording.replacing === null && (
                        <KeyRecorder
                          mac={mac}
                          label={t("recordFor", { action: name })}
                          onKey={(nb) => recorded(action, null, nb)}
                          onCancel={() => setRecording(null)}
                        />
                      )}
                      {keys.length < MAX_KEYS_PER_ACTION && !recordingHere && (
                        <button
                          type="button"
                          className={keyButton}
                          aria-label={t("addKey", { action: name })}
                          title={t("addKey", { action: name })}
                          onClick={() => setRecording({ action, replacing: null })}
                        >
                          <Plus className="size-4" />
                        </button>
                      )}
                      {changed && (
                        <button
                          type="button"
                          className={keyButton}
                          aria-label={t("resetAction", { action: name, name: setName })}
                          title={t("resetAction", { action: name, name: setName })}
                          onClick={() => void propose(action, defaults[action] ?? [])}
                        >
                          <RotateCcw className="size-4" />
                        </button>
                      )}
                    </span>
                  </li>
                );
              })}
            </ul>
          </section>
        ))}
      </div>
    </div>
  );
}
