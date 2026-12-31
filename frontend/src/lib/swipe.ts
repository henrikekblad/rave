/**
 * Swipe actions on message rows (phone layout): the settings values, the
 * gesture as a pure state machine, and which action a swipe really does in a
 * given folder. Kept free of React so the rules can be tested on their own.
 */

import type { MessageHeader } from "@/types/message";
import { translate } from "@/lib/i18n/runtime";

/** An object whose values are looked up (translated) when read, so they follow the language. */
function liveLabels<K extends string>(keys: readonly K[], label: (key: K) => string): Record<K, string> {
  const out = {} as Record<K, string>;
  for (const key of keys) Object.defineProperty(out, key, { enumerable: true, get: () => label(key) });
  return out;
}

/**
 * What a swipe can do ("menu" opens the row's action menu). Same list as
 * SWIPE_ACTIONS in the backend.
 */
export const SWIPE_ACTIONS = ["none", "archive", "delete", "read", "star", "spam", "snooze", "menu"] as const;
export type SwipeAction = (typeof SWIPE_ACTIONS)[number];

export const DEFAULT_SWIPE_RIGHT: SwipeAction = "read";
export const DEFAULT_SWIPE_LEFT: SwipeAction = "archive";

/** Label of a swipe action (settings selects), in the language shown. */
export function swipeActionLabel(action: SwipeAction): string {
  return translate("swipe.actions")(action);
}

/** Labels for the settings selects (translated when read). */
export const SWIPE_ACTION_LABELS: Record<SwipeAction, string> = liveLabels(SWIPE_ACTIONS, swipeActionLabel);

export function parseSwipeAction(value: unknown, fallback: SwipeAction): SwipeAction {
  return SWIPE_ACTIONS.includes(value as SwipeAction) ? (value as SwipeAction) : fallback;
}

/** What a swipe on an opened message (phone reading view) can do. Same list as READER_SWIPE_ACTIONS in the backend. */
export const READER_SWIPE_ACTIONS = ["none", "back", "previous", "next"] as const;
export type ReaderSwipeAction = (typeof READER_SWIPE_ACTIONS)[number];

export const DEFAULT_READER_SWIPE_RIGHT: ReaderSwipeAction = "back";
export const DEFAULT_READER_SWIPE_LEFT: ReaderSwipeAction = "next";

export function readerSwipeActionLabel(action: ReaderSwipeAction): string {
  return translate("swipe.reader")(action);
}

/** Labels of the reader swipe actions (translated when read). */
export const READER_SWIPE_ACTION_LABELS: Record<ReaderSwipeAction, string> = liveLabels(
  READER_SWIPE_ACTIONS,
  readerSwipeActionLabel,
);

export function parseReaderSwipeAction(value: unknown, fallback: ReaderSwipeAction): ReaderSwipeAction {
  return READER_SWIPE_ACTIONS.includes(value as ReaderSwipeAction) ? (value as ReaderSwipeAction) : fallback;
}

/**
 * The item before or after the current one in a list (k / j order: "next" is
 * the row below). Null at either end, or when the current item is not in it.
 */
export function listNeighbour<T>(items: readonly T[], isCurrent: (item: T) => boolean, direction: "previous" | "next"): T | null {
  const i = items.findIndex(isCurrent);
  if (i < 0) return null;
  return items[direction === "next" ? i + 1 : i - 1] ?? null;
}

export interface ScrollBox {
  scrollLeft: number;
  scrollWidth: number;
  clientWidth: number;
}

/**
 * Which way a swipe may be taken over where content scrolls sideways (a wide
 * HTML mail): only towards a side where every horizontally scrollable box
 * under the finger is already at its edge. The finger moving right scrolls
 * towards the left edge, and the other way round.
 */
export function swipeSidesFreeOfScrolling(boxes: readonly ScrollBox[]): { right: boolean; left: boolean } {
  let right = true;
  let left = true;
  for (const b of boxes) {
    if (b.scrollWidth <= b.clientWidth + 1) continue;
    if (b.scrollLeft > 0.5) right = false;
    if (b.scrollLeft + b.clientWidth < b.scrollWidth - 1) left = false;
  }
  return { right, left };
}

/** Actions that take the row out of the list (it slides away first). */
export function removesRow(action: SwipeAction): boolean {
  return action === "archive" || action === "delete" || action === "spam";
}

// ---------------------------------------------------------------------------
// Folders
// ---------------------------------------------------------------------------

export interface FolderLike {
  name: string;
  attributes?: string[];
  /** A shared mailbox's folder (GET /api/folders). */
  shared?: { mailbox_id: number; kind?: string } | null;
  /** A folder in a tree the mail server shares, such as a Stalwart group (GET /api/folders). */
  server_shared?: { root: string; kind?: string } | null;
  /**
   * The user's own archive, trash or spam folder, as the server finds it
   * (GET /api/folders): the folder its Archive, Delete and Spam move to.
   */
  role?: "archive" | "trash" | "spam" | null;
}

type SpecialKind = "archive" | "trash" | "spam";

const SPECIAL_USE = { trash: "\\trash", spam: "\\junk" } as const;

/**
 * The account's Archive / Trash / Spam folder: the one the server names in
 * `role` (special-use attributes, common names such as `INBOX.Trash`,
 * Gmail's All Mail where there is no archive), so Delete here moves to the
 * same folder as the server's Delete, and no list of names is kept here.
 * Null when the account has none. With `from`, a folder of a shared mailbox:
 * that mailbox's own (`shared.kind`); a folder in a tree the mail server
 * shares (a Stalwart group): that tree's own trash or spam folder
 * (`server_shared.kind`, null when it has none: Delete then deletes for
 * good after asking, as in a mailbox without a trash), so the mail does not
 * leave the group for everyone. Its Archive is the user's.
 */
export function findSpecialFolder(all: readonly FolderLike[], kind: SpecialKind, from?: string | null): string | null {
  const here = from ? all.find((f) => f.name === from) : undefined;
  const want = kind === "spam" ? "junk" : kind;
  // Mail in a shared mailbox goes to that mailbox's own folder, never across.
  const mailbox = here?.shared?.mailbox_id;
  if (mailbox != null) {
    return all.find((f) => f.shared?.mailbox_id === mailbox && f.shared.kind === want)?.name ?? null;
  }
  const tree = kind === "archive" ? undefined : here?.server_shared?.root;
  if (tree != null) {
    return all.find((f) => f.server_shared?.root === tree && f.server_shared.kind === want)?.name ?? null;
  }
  return all.find((f) => !f.shared && f.role === kind)?.name ?? null;
}

/**
 * The inbox of the mailbox `from` belongs to: a shared mailbox's own inbox
 * (`shared.kind`, null when it has none), a server-shared tree's (Not junk
 * in a Stalwart group's Junk Mail), else the user's INBOX (as the account
 * names it; IMAP's INBOX is case-insensitive).
 */
export function findInbox(all: readonly FolderLike[], from?: string | null): string | null {
  const here = from ? all.find((f) => f.name === from) : undefined;
  const mailbox = here?.shared?.mailbox_id;
  if (mailbox != null) return all.find((f) => f.shared?.mailbox_id === mailbox && f.shared.kind === "inbox")?.name ?? null;
  const tree = here?.server_shared?.root;
  if (tree != null) return all.find((f) => f.server_shared?.root === tree && f.server_shared.kind === "inbox")?.name ?? null;
  return all.find((f) => !f.shared && f.name.toUpperCase() === "INBOX")?.name ?? "INBOX";
}

/**
 * Whether `folder` is the trash or the spam folder, which can be emptied in
 * one go: its special-use attribute, or else the server's `role` for it (the
 * folder Delete or Spam moves to, found by name when no folder carries the
 * attribute). Null for any other. The server allows emptying these
 * (`folder_kind::emptiable`, which also takes a second common name).
 */
export function emptiableKind(folder: FolderLike): "trash" | "spam" | null {
  const attrs = (folder.attributes ?? []).map((a) => a.toLowerCase());
  if (attrs.includes(SPECIAL_USE.trash)) return "trash";
  if (attrs.includes(SPECIAL_USE.spam)) return "spam";
  return folder.role === "trash" || folder.role === "spam" ? folder.role : null;
}

export interface SwipeFolders {
  archive: string | null;
  trash: string | null;
  spam: string | null;
  snoozed: string;
}

/**
 * What a configured action does on a row of `folder`: archive without an
 * archive folder deletes instead; actions that would leave the message where
 * it is (archive in Archive, spam in Spam, snooze in Trash) do nothing.
 */
export function effectiveSwipeAction(action: SwipeAction, folder: string, folders: SwipeFolders): SwipeAction {
  switch (action) {
    case "archive":
      if (!folders.archive) return effectiveSwipeAction("delete", folder, folders);
      return folder === folders.archive ? "none" : "archive";
    case "spam":
      return !folders.spam || folder === folders.spam ? "none" : "spam";
    case "snooze":
      return folder === folders.trash ? "none" : "snooze";
    default:
      return action;
  }
}

/** Swipe actions of the phone layout, the same for every row of a list. */
export interface RowSwipe {
  /** The configured actions; each row works out what they mean in its folder. */
  right: SwipeAction;
  left: SwipeAction;
  folders: SwipeFolders;
  /** A row's own mailbox's folders, where a list spans several (a search, All Sent); else `folders`. */
  foldersOf?: (folder: string) => SwipeFolders;
  reducedMotion: boolean;
  onAction: (action: SwipeAction, message: MessageHeader) => Promise<unknown> | void;
}

// ---------------------------------------------------------------------------
// Gesture
// ---------------------------------------------------------------------------

/** Movement (px) before the gesture decides between swiping and scrolling. */
export const DIRECTION_LOCK_PX = 10;
/** Share of the row's width past which letting go performs the action. */
export const COMMIT_RATIO = 0.38;
/** Touches this close to a screen edge are left to the browser (edge back gesture). */
export const EDGE_GUARD_PX = 16;

export type SwipePhase =
  /** Not decided yet: less than DIRECTION_LOCK_PX of movement. */
  | "pending"
  /** Horizontal: the row follows the finger. */
  | "swiping"
  /** Vertical (or a side without an action): the list scrolls, the row stays. */
  | "ignored";

export interface SwipeState {
  phase: SwipePhase;
  startX: number;
  startY: number;
  /** Offset of the row; positive = swiped right. */
  dx: number;
  /** Past the threshold: letting go now performs the action. */
  armed: boolean;
}

export interface SwipeSides {
  /** Width of the row (px). */
  width: number;
  canSwipeRight: boolean;
  canSwipeLeft: boolean;
  /** Whether letting go can perform the action (default yes); false = the row moves but always springs back. */
  canCommitRight?: boolean;
  canCommitLeft?: boolean;
  /** Share of the width past which the swipe is armed (default COMMIT_RATIO). */
  commitRatio?: number;
}

export function swipeStart(x: number, y: number, viewportWidth: number): SwipeState {
  const nearEdge = x < EDGE_GUARD_PX || x > viewportWidth - EDGE_GUARD_PX;
  return { phase: nearEdge ? "ignored" : "pending", startX: x, startY: y, dx: 0, armed: false };
}

export function swipeThreshold(width: number, ratio: number = COMMIT_RATIO): number {
  return width * ratio;
}

export function swipeMove(state: SwipeState, x: number, y: number, sides: SwipeSides): SwipeState {
  if (state.phase === "ignored") return state;
  const rawDx = x - state.startX;
  if (state.phase === "pending") {
    const ady = Math.abs(y - state.startY);
    const adx = Math.abs(rawDx);
    if (Math.max(adx, ady) < DIRECTION_LOCK_PX) return state;
    const side = rawDx > 0 ? sides.canSwipeRight : sides.canSwipeLeft;
    if (adx <= ady || !side) return { ...state, phase: "ignored" };
  }
  // The row moves only towards a side that has an action, never past the row.
  let dx = rawDx;
  if (dx > 0 && !sides.canSwipeRight) dx = 0;
  if (dx < 0 && !sides.canSwipeLeft) dx = 0;
  dx = Math.max(-sides.width, Math.min(sides.width, dx));
  const commit = dx > 0 ? sides.canCommitRight !== false : sides.canCommitLeft !== false;
  return { ...state, phase: "swiping", dx, armed: commit && dx !== 0 && Math.abs(dx) >= swipeThreshold(sides.width, sides.commitRatio) };
}

/** On release: which side's action to perform, or null to spring back. */
export function swipeEnd(state: SwipeState): "right" | "left" | null {
  if (state.phase !== "swiping" || !state.armed) return null;
  return state.dx > 0 ? "right" : "left";
}
