/**
 * The command palette's commands as keyboard actions (issue #168). Every
 * command of the palette with a fixed name (not the mail folders or the
 * Settings sections, which come and go) can have a key: the ones a set has
 * an action for share that action's keys (New mail is Compose), the others
 * are actions of their own (PALETTE_ACTIONS). The palette shows the key of
 * each, Settings → Keyboard shortcuts lists them all, and the keydown
 * handler runs them through the palette's own code (runPaletteAction).
 */
import type { EN_MESSAGES } from "@/lib/i18n/messages";
import type { BindableAction, PaletteAction } from "./presets";

/** A command of the palette with its own label in commandPalette.labels. */
export type CommandKey = keyof (typeof EN_MESSAGES)["commandPalette"]["labels"];

/**
 * The action whose keys each palette command has. A Record over every
 * command, so a command added to the palette cannot be left without one.
 */
export const COMMAND_ACTIONS: Record<CommandKey, BindableAction> = {
  newMail: "compose",
  newEvent: "newEvent",
  newTask: "newTask",
  newContact: "newContact",
  newChat: "newChat",
  newDocument: "newDocument",
  newSpreadsheet: "newSpreadsheet",
  newPresentation: "newPresentation",
  uploadFiles: "uploadFiles",
  newNote: "newNote",
  todaysNote: "todaysNote",
  searchMail: "search",
  searchEverything: "globalSearch",
  markAllMailRead: "markAllMailRead",
  toggleTheme: "toggleTheme",
  keyboardShortcuts: "help",
  shortcutSettings: "shortcutSettings",
  goToMail: "goMail",
  goToInbox: "goInbox",
  goToSent: "goSent",
  goToDrafts: "goDrafts",
  goToTrash: "goToTrash",
  goToChat: "goToChat",
  goToFiles: "goToFiles",
  goToNotes: "goToNotes",
  jumpToNote: "noteJump",
  goToCalendar: "goCalendar",
  goToContacts: "goContacts",
  goToTasks: "goTasks",
  goToSettings: "goToSettings",
};

// ----- Running a palette command from its key -----

/** What the mounted palette can run now (commands this account has), by action. */
let runners: Map<PaletteAction, () => void> | null = null;
/** A key pressed before the palette's code had loaded: run once it has (if that is soon). */
let pending: { action: PaletteAction; at: number } | null = null;
/** A key kept longer than this is dropped: a command should not run long after its key. */
const PENDING_MS = 5000;

/**
 * The palette's commands available now, from the mounted palette (which is
 * mounted, closed, while any palette command has a key). Runs a key pressed
 * while it was still loading.
 */
export function setPaletteRunners(commands: { id: string; run: () => void }[]): void {
  const next = new Map<PaletteAction, () => void>();
  for (const c of commands) {
    const action = (COMMAND_ACTIONS as Record<string, BindableAction | undefined>)[c.id];
    if (action === c.id) next.set(action as PaletteAction, c.run);
  }
  runners = next;
  if (pending) {
    const run = Date.now() - pending.at <= PENDING_MS ? next.get(pending.action) : undefined;
    pending = null;
    run?.();
  }
}

/** The palette is gone (unmounted): its commands no longer run. */
export function clearPaletteRunners(): void {
  runners = null;
}

/**
 * Run a palette command from its key. False when this account does not have
 * it (no chat, Files off, the demo): the key then does nothing. Before the
 * palette's code has loaded, the key is kept and run once it has.
 */
export function runPaletteAction(action: PaletteAction): boolean {
  if (!runners) {
    pending = { action, at: Date.now() };
    return true;
  }
  const run = runners.get(action);
  if (!run) return false;
  run();
  return true;
}
