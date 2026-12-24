/**
 * The buttons of a mail notification (Settings → Mobile, issue #170): which
 * ones, in which order. Same list as NOTIFICATION_ACTIONS in the backend,
 * which sends the choice in each mail push. The Android app shows them all
 * (Reply as a quick reply typed in the notification); browsers have no quick
 * reply and show the first two of the others (public/sw.js). A notification
 * about several mails offers only Mark as read.
 */

export const NOTIFICATION_ACTIONS = ["reply", "read", "archive", "delete"] as const;
export type NotificationAction = (typeof NOTIFICATION_ACTIONS)[number];

/** Buttons a notification can have: Android's limit. */
export const MAX_NOTIFICATION_ACTIONS = 3;

/** Buttons a browser's notification shows (most show two). */
export const MAX_BROWSER_NOTIFICATION_ACTIONS = 2;

export const DEFAULT_NOTIFICATION_ACTIONS: readonly NotificationAction[] = ["reply", "read", "archive"];

/** The stored comma list as buttons in order: unknown or repeated ones dropped, at most three. Unset: the default. */
export function parseNotificationActions(value: string | null | undefined): NotificationAction[] {
  if (value === null || value === undefined) return [...DEFAULT_NOTIFICATION_ACTIONS];
  const out: NotificationAction[] = [];
  for (const part of value.split(",").map((p) => p.trim())) {
    if ((NOTIFICATION_ACTIONS as readonly string[]).includes(part) && !out.includes(part as NotificationAction)) {
      out.push(part as NotificationAction);
    }
  }
  return out.slice(0, MAX_NOTIFICATION_ACTIONS);
}

export function serializeNotificationActions(actions: readonly NotificationAction[]): string {
  return actions.join(",");
}

/**
 * The buttons with slot `index` set to `action` (null: none). Taking an
 * action another slot has moves it here (the slots swap); empty slots close
 * up, so the buttons stay in the order shown.
 */
export function setNotificationActionSlot(
  current: readonly NotificationAction[],
  index: number,
  action: NotificationAction | null,
): NotificationAction[] {
  const slots: (NotificationAction | null)[] = Array.from({ length: MAX_NOTIFICATION_ACTIONS }, (_, i) => current[i] ?? null);
  if (action !== null) {
    const other = slots.indexOf(action);
    if (other >= 0 && other !== index) slots[other] = slots[index];
  }
  slots[index] = action;
  return slots.filter((a): a is NotificationAction => a !== null);
}

/** What a browser's notification about one mail shows: the first two that are not Reply. */
export function browserNotificationActions(actions: readonly NotificationAction[]): NotificationAction[] {
  return actions.filter((a) => a !== "reply").slice(0, MAX_BROWSER_NOTIFICATION_ACTIONS);
}
