"use client";

import { Fragment, useMemo } from "react";
import { Dialog, DialogClose } from "@/components/ui/Dialog";
import { useUiStore } from "@/stores/useUiStore";
import { useTranslations } from "@/lib/i18n";
import { isMacPlatform } from "@/lib/shortcuts/engine";
import {
  DEFAULT_SHORTCUT_PRESET,
  PALETTE_ACTIONS,
  SHORTCUT_GROUPS,
  isPaletteAction,
  type BindableAction,
  type BindableGroupId,
} from "@/lib/shortcuts/presets";
import { useShortcutBindings } from "@/lib/shortcuts/useShortcutBindings";
import { ShortcutKeys } from "./ShortcutKeys";
import { Switch } from "@/components/ui/switch";
import { useUpdateDisplayPreferences } from "@/hooks/useDisplayPreferences";

/** Files' own keys (FilesPanel, the details' previous and next), the same in every set: shown in the Files view. */
const FILES_KEYS = [
  ["j", "next"],
  ["k", "prev"],
  ["↑ ↓", "select"],
  ["Delete", "trash"],
  ["F2", "rename"],
  ["Backspace", "up"],
] as const;

function FilesKeys() {
  const t = useTranslations("shortcuts.filesKeys");
  return (
    <section aria-labelledby="shortcut-group-filesKeys" data-testid="shortcuts-files">
      <h3 id="shortcut-group-filesKeys" className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
        {t("title")}
      </h3>
      {FILES_KEYS.map(([key, action]) => (
        <div key={action} className="flex items-center justify-between gap-3 py-1">
          <span className="max-w-[60%] shrink-0 text-sm text-foreground">{t(action)}</span>
          <kbd className="inline-flex min-w-[24px] items-center justify-center rounded-md border border-border bg-muted px-1.5 py-0.5 text-xs font-medium text-muted-foreground">
            {key}
          </kbd>
        </div>
      ))}
    </section>
  );
}

/** The open task's own keys (TaskDetail), the same in every set: shown in the Tasks view. */
const TASK_PANEL_KEYS = [
  ["e", "edit"],
  ["c", "comment"],
  ["a", "assign"],
  ["l", "labels"],
  ["m", "milestone"],
  ["d", "due"],
  ["Esc", "close"],
] as const;

function TaskPanelKeys() {
  const t = useTranslations("shortcuts.taskPanel");
  return (
    <section aria-labelledby="shortcut-group-taskPanel" data-testid="shortcuts-task-panel">
      <h3 id="shortcut-group-taskPanel" className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
        {t("title")}
      </h3>
      {TASK_PANEL_KEYS.map(([key, action]) => (
        <div key={action} className="flex items-center justify-between gap-3 py-1">
          <span className="max-w-[60%] shrink-0 text-sm text-foreground">{t(action)}</span>
          <kbd className="inline-flex min-w-[24px] items-center justify-center rounded-md border border-border bg-muted px-1.5 py-0.5 text-xs font-medium text-muted-foreground">
            {key}
          </kbd>
        </div>
      ))}
    </section>
  );
}

/** The ? dialog: the keys in use (the set with the user's own keys), grouped like Gmail's list. */
export function KeyboardShortcuts() {
  const t = useTranslations("shortcuts");
  const tp = useTranslations("commandPalette");
  const tc = useTranslations("common");
  const open = useUiStore((s) => s.shortcutsOpen);
  const setOpen = useUiStore((s) => s.setShortcutsOpen);
  const preset = useUiStore((s) => s.shortcutPreset) ?? DEFAULT_SHORTCUT_PRESET;
  const viewMode = useUiStore((s) => s.viewMode);
  const bindings = useShortcutBindings();
  const ownKeys = useUiStore((s) => Object.keys(s.shortcutOverrides[s.shortcutPreset] ?? {}).length > 0);
  const mac = useMemo(() => isMacPlatform(), []);
  // Gmail's switch for its advanced keys (. ; : _ [ ] { } and the * r/u/s/t
  // selections): at once here, saved with the account for other devices.
  const advanced = useUiStore((s) => s.shortcutAdvanced) !== false;
  const updatePrefs = useUpdateDisplayPreferences();
  const setAdvanced = (on: boolean) => {
    useUiStore.getState().setShortcutAdvanced(on);
    updatePrefs.mutate({ keyboard_advanced: on });
  };
  // The note tabs' keys only in Notes, where they work; the palette's
  // commands the user gave keys of their own last (#168).
  const all: { id: BindableGroupId; actions: BindableAction[] }[] = [...SHORTCUT_GROUPS, { id: "commands", actions: [...PALETTE_ACTIONS] }];
  const groups = all
    .filter((g) => g.id !== "notes" || viewMode === "notes")
    .map((g) => ({ ...g, actions: g.actions.filter((a) => bindings[a]?.length) }))
    .filter((g) => g.actions.length > 0);

  const changeSet = () => {
    const ui = useUiStore.getState();
    setOpen(false);
    ui.setViewMode("settings");
    ui.setSettingsTab("shortcuts");
  };

  return (
    <Dialog
      open={open}
      onClose={() => setOpen(false)}
      title={t("title")}
      description={<span className="sr-only">{t("description")}</span>}
      size="lg"
      className="md:max-w-3xl"
      testId="keyboard-shortcuts-content-transition"
      footer={
        <DialogClose asChild>
          <button type="button" className="w-full shrink-0 rounded-lg bg-accent py-2 text-sm text-accent-foreground hover:bg-accent/80">
            {tc("close")}
          </button>
        </DialogClose>
      }
    >
      <div className="mb-3 flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
        <span data-testid="shortcut-set-name">{t(ownKeys && preset !== "off" ? "activeSetOwnKeys" : "activeSet", { name: t(`presets.${preset}`) })}</span>
        <button type="button" onClick={changeSet} className="text-primary underline-offset-2 hover:underline">
          {t("changeSet")}
        </button>
        {preset === "gmail" && (
          <span className="ml-auto flex items-center gap-2" title={t("advancedHint")}>
            <span aria-hidden>{t("advanced")}</span>
            <Switch checked={advanced} onChange={setAdvanced} aria-label={t("advanced")} />
          </span>
        )}
      </div>
      {preset === "off" ? (
        <div className="space-y-2 py-4 text-sm">
          <p className="font-medium">{t("offTitle")}</p>
          <p className="text-muted-foreground">{t("offHint")}</p>
        </div>
      ) : (
        <div className="grid gap-x-8 gap-y-5 sm:grid-cols-2">
          {groups.map((g) => (
            <section key={g.id} aria-labelledby={`shortcut-group-${g.id}`}>
              <h3
                id={`shortcut-group-${g.id}`}
                className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground"
              >
                {t(`groups.${g.id}`)}
              </h3>
              {g.actions.map((action) => (
                <div key={action} data-shortcut-action={action} className="flex items-center justify-between gap-3 py-1">
                  {/* The keys wrap before the name does: with three
                      alternatives (Delete) the name was squeezed
                      onto three lines. */}
                  <span className="max-w-[60%] shrink-0 text-sm text-foreground">
                    {isPaletteAction(action) ? tp(`labels.${action}`) : t(`actions.${action}`)}
                  </span>
                  <span className="flex min-w-0 flex-wrap items-center justify-end gap-1">
                    {(bindings[action] ?? []).map((b, i) => (
                      <Fragment key={b}>
                        {i > 0 && <span className="px-0.5 text-xs text-muted-foreground">{t("or")}</span>}
                        <ShortcutKeys binding={b} mac={mac} then={t("then")} />
                      </Fragment>
                    ))}
                  </span>
                </div>
              ))}
            </section>
          ))}
          {viewMode === "tasks" && <TaskPanelKeys />}
          {viewMode === "files" && <FilesKeys />}
        </div>
      )}
    </Dialog>
  );
}
