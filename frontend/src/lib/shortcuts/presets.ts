/**
 * Keyboard shortcut sets ("presets"): what each action is and which keys do it
 * in the Gmail, Outlook and Thunderbird sets. The keydown handler
 * (hooks/useKeyboardShortcuts) and the ? dialog both read these, so the dialog
 * always shows the keys that work. Binding syntax: lib/shortcuts/engine.ts.
 *
 * An action Rave has no feature for is left out of every set (importance,
 * chat). A set without a key for an action simply has none.
 */
import type { BindingMap } from "./engine";

export const SHORTCUT_ACTIONS = [
  // Compose
  "compose",
  "reply",
  "replyAll",
  "forward",
  "send",
  // Navigation
  "next",
  "prev",
  "nextInThread",
  "prevInThread",
  "open",
  "backToList",
  "globalSearch",
  "search",
  "commandPalette",
  "help",
  // Actions
  "archive",
  "archivePrev",
  "archiveNext",
  "removePrev",
  "removeNext",
  "delete",
  "spam",
  "undo",
  "star",
  "markRead",
  "markUnread",
  "toggleRead",
  "markUnreadFrom",
  "moveTo",
  "label",
  "snooze",
  "mute",
  "assign",
  "makeTask",
  "moreActions",
  "expandAll",
  "collapseAll",
  // Selection
  "select",
  "selectAll",
  "selectNone",
  "selectRead",
  "selectUnread",
  "selectStarred",
  "selectUnstarred",
  // Jumping
  "goInbox",
  "goStarred",
  "goSnoozed",
  "goSent",
  "goDrafts",
  "goArchive",
  "goAllMail",
  "goLabel",
  "goTasks",
  "goContacts",
  "goCalendar",
  "goMail",
  // Notes
  "noteTabClose",
  "noteTabNext",
  "noteTabPrev",
  "noteTabReopen",
  "noteJump",
] as const;

export type ShortcutAction = (typeof SHORTCUT_ACTIONS)[number];

/**
 * The command palette's commands that no set has a key for (issue #168): the
 * user can give them keys of their own (Settings → Keyboard shortcuts), as
 * any action above. Their ids are the palette's own (paletteCommands);
 * lib/shortcuts/paletteActions maps every palette command to the action its
 * key belongs to, so the palette and the keys cannot drift apart. They never
 * run while typing in a text field.
 */
export const PALETTE_ACTIONS = [
  "newEvent",
  "newTask",
  "newContact",
  "newChat",
  "newDocument",
  "newSpreadsheet",
  "newPresentation",
  "uploadFiles",
  "newNote",
  "todaysNote",
  "markAllMailRead",
  "toggleTheme",
  "shortcutSettings",
  "goToTrash",
  "goToChat",
  "goToFiles",
  "goToNotes",
  "goToSettings",
] as const;

export type PaletteAction = (typeof PALETTE_ACTIONS)[number];

/** Everything a key can be given to: the sets' actions and the palette's other commands. */
export type BindableAction = ShortcutAction | PaletteAction;

export const BINDABLE_ACTIONS: readonly BindableAction[] = [...SHORTCUT_ACTIONS, ...PALETTE_ACTIONS];

export function isPaletteAction(v: unknown): v is PaletteAction {
  return typeof v === "string" && (PALETTE_ACTIONS as readonly string[]).includes(v);
}

export const SHORTCUT_PRESETS = ["gmail", "outlook", "thunderbird", "off"] as const;
export type ShortcutPresetId = (typeof SHORTCUT_PRESETS)[number];
export const DEFAULT_SHORTCUT_PRESET: ShortcutPresetId = "gmail";

export function isShortcutPreset(v: unknown): v is ShortcutPresetId {
  return typeof v === "string" && (SHORTCUT_PRESETS as readonly string[]).includes(v);
}

export type ShortcutBindings = BindingMap<BindableAction>;

/**
 * The Notes view's keys, the same in every set. The tabs of open notes: Ctrl+W,
 * Ctrl+Tab and Ctrl+Shift+T belong to the browser (a page cannot take them,
 * or should not), so Alt it is, as in Trilium's web version's spirit:
 * Alt+W closes, Alt+←/→ switch (on a Mac not while typing, where ⌥+arrow
 * moves by word), Alt+Shift+T reopens the last closed tab. Ctrl/⌘+J opens
 * the jump box, as in Trilium (the browser's Downloads key gives way to it
 * in Notes only; no set uses it elsewhere).
 */
const NOTE_TAB_KEYS: ShortcutBindings = {
  noteTabClose: ["Alt+w"],
  noteTabNext: ["Alt+ArrowRight"],
  noteTabPrev: ["Alt+ArrowLeft"],
  noteTabReopen: ["Alt+Shift+T"],
  noteJump: ["Mod+j"],
};

/**
 * Gmail (support.google.com/mail/answer/6594), as far as Rave has the
 * feature. / searches the view (the mail search in Mail, as Gmail's own
 * search box; the settings in Settings; elsewhere it opens the global
 * search), Ctrl/⌘+K searches everything and Ctrl/⌘+P is the command palette
 * (Rave's own, as are the arrow keys).
 */
const GMAIL: ShortcutBindings = {
  compose: ["c"],
  reply: ["r"],
  replyAll: ["a"],
  forward: ["f"],
  send: ["Mod+Enter"],
  next: ["j", "ArrowDown"],
  prev: ["k", "ArrowUp"],
  nextInThread: ["n"],
  prevInThread: ["p"],
  open: ["o", "Enter"],
  backToList: ["u", "Escape"],
  globalSearch: ["Mod+k"],
  search: ["/"],
  commandPalette: ["Mod+p", "Mod+Shift+P"],
  help: ["?"],
  archive: ["e"],
  // Gmail: } and { archive and go to the newer (previous) and the older
  // (next) conversation; ] and [ take it out of the view shown (in a tag's
  // list the tag comes off, elsewhere it is archived) and go on the same way.
  archivePrev: ["}"],
  archiveNext: ["{"],
  removePrev: ["]"],
  removeNext: ["["],
  delete: ["#", "Delete", "Backspace"],
  spam: ["!"],
  undo: ["z"],
  star: ["s"],
  markRead: ["Shift+I"],
  markUnread: ["Shift+U"],
  markUnreadFrom: ["_"],
  moveTo: ["v"],
  label: ["l"],
  snooze: ["b"],
  mute: ["m"],
  // A shared mailbox's conversation to a member (Rave's own; Gmail has none).
  assign: ["Shift+A"],
  // Gmail: Shift+T adds the conversation to Tasks.
  makeTask: ["Shift+T"],
  moreActions: ["."],
  expandAll: [";"],
  collapseAll: [":"],
  select: ["x"],
  selectAll: ["* a"],
  selectNone: ["* n"],
  selectRead: ["* r"],
  selectUnread: ["* u"],
  selectStarred: ["* s"],
  selectUnstarred: ["* t"],
  goInbox: ["g i"],
  goStarred: ["g s"],
  goSnoozed: ["g b"],
  goSent: ["g t"],
  goDrafts: ["g d"],
  // Gmail's g a is All Mail; Rave's Archive folder moves to g Shift+A.
  goAllMail: ["g a"],
  goArchive: ["g Shift+A"],
  goLabel: ["g l"],
  // Gmail's g k opens its tasks; the Calendar has no key of its own in Gmail.
  goTasks: ["g k"],
  goContacts: ["g c"],
  ...NOTE_TAB_KEYS,
};

/**
 * Outlook on the web / new Outlook (support.microsoft.com, "Keyboard shortcuts
 * for Outlook", the Outlook set). Ctrl+N cannot be taken from the browser (it
 * opens a window), so New message is N only. Ctrl+R stays: Outlook on the web
 * uses it in the browser too.
 */
const OUTLOOK: ShortcutBindings = {
  compose: ["n"],
  reply: ["r", "Ctrl+r"],
  replyAll: ["Shift+R", "Ctrl+Shift+R"],
  forward: ["Shift+F", "Ctrl+Shift+F"],
  send: ["Mod+Enter"],
  next: ["ArrowDown", "Ctrl+."],
  prev: ["ArrowUp", "Ctrl+,"],
  open: ["Enter"],
  backToList: ["Escape"],
  globalSearch: ["Mod+k", "/"],
  search: ["Alt+q"],
  commandPalette: ["Mod+p", "Mod+Shift+P"],
  help: ["?"],
  archive: ["e"],
  delete: ["Delete", "Backspace"],
  undo: ["Ctrl+z"],
  star: ["Insert"],
  markRead: ["q", "Ctrl+q"],
  markUnread: ["u", "Ctrl+u"],
  moveTo: ["Ctrl+Shift+V"],
  // Outlook's Assign has no key on the web; Shift+A is free in this set.
  assign: ["Shift+A"],
  // Outlook's own key for a new task (Ctrl+Shift+K) opens the browser's
  // console in Firefox; Shift+T is free in this set and the same as Gmail's.
  makeTask: ["Shift+T"],
  selectAll: ["Ctrl+a"],
  goMail: ["Ctrl+Alt+1"],
  goCalendar: ["Ctrl+Alt+2"],
  goContacts: ["Ctrl+Alt+4"],
  ...NOTE_TAB_KEYS,
};

/**
 * Thunderbird (support.mozilla.org, "Keyboard shortcuts"). Ctrl+N cannot be
 * taken from the browser, so Write is Ctrl+M (Thunderbird's other key for it).
 * Ctrl+Shift+C (calendar) opens the browser's inspector and is left out.
 */
const THUNDERBIRD: ShortcutBindings = {
  compose: ["Ctrl+m"],
  reply: ["Ctrl+r"],
  replyAll: ["Ctrl+Shift+R"],
  forward: ["Ctrl+l"],
  send: ["Mod+Enter"],
  next: ["f", "ArrowDown"],
  prev: ["b", "ArrowUp"],
  open: ["Enter"],
  backToList: ["Escape"],
  globalSearch: ["Mod+k", "/"],
  search: ["Ctrl+Shift+K"],
  commandPalette: ["Mod+p", "Mod+Shift+P"],
  help: ["?"],
  archive: ["a"],
  delete: ["Delete", "Backspace"],
  spam: ["j"],
  undo: ["Ctrl+z"],
  star: ["s"],
  toggleRead: ["m"],
  // Thunderbird's Ignore Thread (K): new replies in it are not shown as new.
  mute: ["k"],
  // Thunderbird has no Assign; Shift+A as in the other sets.
  assign: ["Shift+A"],
  // Thunderbird has no default key for a task from a message (its new-task
  // key, Ctrl+D, bookmarks the page in a browser); Shift+T as in Gmail.
  makeTask: ["Shift+T"],
  selectAll: ["Ctrl+a"],
  goContacts: ["Ctrl+Shift+B"],
  ...NOTE_TAB_KEYS,
};

const PRESETS: Record<ShortcutPresetId, ShortcutBindings> = {
  gmail: GMAIL,
  outlook: OUTLOOK,
  thunderbird: THUNDERBIRD,
  off: {},
};

/** The user's own keys for some actions of a set ([] = the action has no key). */
export type ShortcutOverrides = Partial<Record<BindableAction, readonly string[]>>;
/** The user's own keys, per set (saved with the account; "off" has none). */
export type ShortcutOverridesBySet = Partial<Record<ShortcutPresetId, ShortcutOverrides>>;

export function isShortcutAction(v: unknown): v is ShortcutAction {
  return typeof v === "string" && (SHORTCUT_ACTIONS as readonly string[]).includes(v);
}

/** A set's action or a palette command (what a key can be given to). */
export function isBindableAction(v: unknown): v is BindableAction {
  return isShortcutAction(v) || isPaletteAction(v);
}

/** A set's own keys, without the user's changes. */
export function presetBindings(preset: ShortcutPresetId): ShortcutBindings {
  return PRESETS[preset] ?? PRESETS[DEFAULT_SHORTCUT_PRESET];
}

/**
 * The overrides as the server gave them, kept to what this app knows: sets
 * that can be changed, actions it has, lists of key text. Anything else (an
 * action of a newer version, a value written by hand) is left out.
 */
export function parseShortcutOverrides(raw: unknown): ShortcutOverridesBySet {
  const out: ShortcutOverridesBySet = {};
  if (!raw || typeof raw !== "object") return out;
  for (const [preset, actions] of Object.entries(raw as Record<string, unknown>)) {
    if (!isShortcutPreset(preset) || preset === "off" || !actions || typeof actions !== "object") continue;
    const set: Partial<Record<BindableAction, readonly string[]>> = {};
    for (const [action, keys] of Object.entries(actions as Record<string, unknown>)) {
      if (!isBindableAction(action) || !Array.isArray(keys)) continue;
      set[action] = keys.filter((k): k is string => typeof k === "string" && k.trim() !== "");
    }
    if (Object.keys(set).length > 0) out[preset] = set;
  }
  return out;
}

/**
 * Gmail's "advanced" keys, which the ? list can turn off (as Gmail's own can):
 * the ones easy to press by mistake and seldom wanted. Off, they do nothing
 * and are shown as off; the user's own keys for them are kept.
 */
export const ADVANCED_ACTIONS: ReadonlySet<ShortcutAction> = new Set<ShortcutAction>([
  "archivePrev",
  "archiveNext",
  "removePrev",
  "removeNext",
  "markUnreadFrom",
  "moreActions",
  "expandAll",
  "collapseAll",
  "selectRead",
  "selectUnread",
  "selectStarred",
  "selectUnstarred",
]);

/** The keys in use with the advanced ones turned off (ADVANCED_ACTIONS). */
export function withoutAdvanced(bindings: ShortcutBindings): ShortcutBindings {
  const out: ShortcutBindings = { ...bindings };
  for (const action of ADVANCED_ACTIONS) delete out[action];
  return out;
}

/** The keys of a set, with the user's own changes on top. */
export function resolveBindings(preset: ShortcutPresetId, overrides?: ShortcutOverrides): ShortcutBindings {
  if (preset === "off") return {};
  const base = presetBindings(preset);
  const out: ShortcutBindings = { ...base };
  for (const [action, keys] of Object.entries(overrides ?? {}) as [BindableAction, readonly string[] | undefined][]) {
    if (isBindableAction(action) && keys) out[action] = keys;
  }
  return out;
}

/** Actions that may run from a text field (with Ctrl/⌘/Alt): the searches, the command palette and the Notes keys (writing in a note). */
export const ALLOWED_WHILE_TYPING: ReadonlySet<BindableAction> = new Set<BindableAction>([
  "globalSearch",
  "search",
  "commandPalette",
  "noteTabClose",
  "noteTabNext",
  "noteTabPrev",
  "noteTabReopen",
  "noteJump",
]);

/** Actions of the Notes view only (and its group in the ? dialog, shown there). */
export const NOTES_ONLY: ReadonlySet<ShortcutAction> = new Set<ShortcutAction>(["noteTabClose", "noteTabNext", "noteTabPrev", "noteTabReopen", "noteJump"]);

export type ShortcutGroupId = "compose" | "navigation" | "actions" | "selection" | "jumping" | "notes";
/** The groups of Settings → Keyboard shortcuts: the sets' groups, then the palette's other commands. */
export type BindableGroupId = ShortcutGroupId | "commands";

/** How the ? dialog groups the actions (like Gmail's own list). */
export const SHORTCUT_GROUPS: { id: ShortcutGroupId; actions: ShortcutAction[] }[] = [
  { id: "compose", actions: ["compose", "reply", "replyAll", "forward", "send"] },
  {
    id: "navigation",
    actions: ["next", "prev", "nextInThread", "prevInThread", "open", "backToList", "globalSearch", "search", "commandPalette", "help"],
  },
  {
    id: "actions",
    actions: [
      "archive",
      "archivePrev",
      "archiveNext",
      "removePrev",
      "removeNext",
      "delete",
      "spam",
      "undo",
      "star",
      "markRead",
      "markUnread",
      "toggleRead",
      "markUnreadFrom",
      "moveTo",
      "label",
      "snooze",
      "mute",
      "assign",
      "makeTask",
      "moreActions",
      "expandAll",
      "collapseAll",
    ],
  },
  {
    id: "selection",
    actions: ["select", "selectAll", "selectNone", "selectRead", "selectUnread", "selectStarred", "selectUnstarred"],
  },
  {
    id: "jumping",
    actions: [
      "goInbox",
      "goStarred",
      "goSnoozed",
      "goSent",
      "goDrafts",
      "goAllMail",
      "goArchive",
      "goLabel",
      "goMail",
      "goContacts",
      "goCalendar",
      "goTasks",
    ],
  },
  { id: "notes", actions: ["noteJump", "noteTabClose", "noteTabNext", "noteTabPrev", "noteTabReopen"] },
];
