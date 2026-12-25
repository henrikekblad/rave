/**
 * The action menu of a message row (long press on a phone, right-click or
 * Shift+F10 elsewhere, or a swipe set to "Menu"): which actions it offers on
 * a given message. Kept free of React so the rules can be tested on their own.
 */

import type { SwipeFolders } from "@/lib/swipe";

export type RowMenuAction =
  | "reply"
  | "replyAll"
  | "forward"
  | "archive"
  | "delete"
  | "move"
  | "inboxTab"
  | "tag"
  | "assign"
  | "snooze"
  | "unsnooze"
  | "read"
  | "unread"
  | "star"
  | "unstar"
  | "spam"
  | "notSpam"
  | "select";

export interface RowMenuContext {
  /** The message's folder. */
  folder: string;
  /** The row (or, for a conversation, any of its messages here) is unread. */
  unread: boolean;
  flagged: boolean;
  /** The account's (or the shared mailbox's) Archive, Trash and Spam, and Snoozed. */
  folders: SwipeFolders;
  /** A shared mailbox the user may only read: only the seen flag can change. */
  readOnly?: boolean;
  /** A line of an expanded conversation: one message, not selectable on its own. */
  single?: boolean;
  /** The drafts folder: not snoozed or reported as spam. */
  drafts?: boolean;
  /** The folder shows inbox tabs (split inbox): "Move to tab". */
  tabs?: boolean;
  /** A shared mailbox's folder: "Assign…" (where the user may change it). */
  shared?: boolean;
}

/**
 * The actions offered, in the menu's order. Reply, Reply all and Forward come
 * first (#171), on any message but a draft, also in a shared folder the user
 * may only read. Then only what works on this message: no archive in Archive (nor without one), no spam in Spam (Not spam there
 * instead), no snooze in Trash, unsnooze only in Snoozed, and in a read-only
 * shared folder nothing but read/unread (and Select). Drafts are not snoozed
 * or reported as spam.
 */
export function rowMenuActions({
  folder,
  unread,
  flagged,
  folders,
  readOnly = false,
  single = false,
  drafts = false,
  tabs = false,
  shared = false,
}: RowMenuContext): RowMenuAction[] {
  const out: RowMenuAction[] = drafts ? [] : ["reply", "replyAll", "forward"];
  if (!readOnly) {
    if (folders.archive && folder !== folders.archive) out.push("archive");
    out.push("delete", "move");
    if (tabs) out.push("inboxTab");
    out.push("tag");
    if (shared && !drafts) out.push("assign");
    if (folder === folders.snoozed) out.push("unsnooze");
    if (folder !== folders.trash && !drafts) out.push("snooze");
  }
  out.push(unread ? "read" : "unread");
  if (!readOnly) {
    out.push(flagged ? "unstar" : "star");
    if (folders.spam && !drafts) out.push(folder === folders.spam ? "notSpam" : "spam");
  }
  if (!single) out.push("select");
  return out;
}

/** Whether Delete removes the message for good (in Trash, or no Trash at all). */
export function deletesForever(folder: string, folders: SwipeFolders): boolean {
  return !folders.trash || folder === folders.trash;
}

/**
 * What pressing and holding a message row does on a touch screen (Settings →
 * Mobile, issue #166): open the row's menu, or select the row (and, during a
 * selection, toggle it). Right-click and Shift+F10 open the menu either way.
 */
export const LONG_PRESS_ACTIONS = ["menu", "select"] as const;
export type LongPressAction = (typeof LONG_PRESS_ACTIONS)[number];
export const DEFAULT_LONG_PRESS: LongPressAction = "menu";

/** The stored value, or the default for anything else. */
export function parseLongPress(value: string | null | undefined): LongPressAction {
  return (LONG_PRESS_ACTIONS as readonly string[]).includes(value ?? "") ? (value as LongPressAction) : DEFAULT_LONG_PRESS;
}
