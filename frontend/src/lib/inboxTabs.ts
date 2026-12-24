/**
 * Split inbox (inbox tabs, #50): Gmail's five categories. The server sorts
 * every message into one of them; Settings → Reading turns the split on (off
 * by default) and picks which categories get a tab of their own. Primary
 * always has one, and a category without a tab is shown under Primary.
 */

import type { Category } from "@/types/generated/Category";

export type InboxTab = Category;

/** Every tab, in tab order. */
export const INBOX_TABS: readonly InboxTab[] = ["primary", "promotions", "social", "updates", "forums"];

/** The categories that can have a tab of their own. */
export const OPTIONAL_TABS: readonly InboxTab[] = ["promotions", "social", "updates", "forums"];

/** Gmail's default: Promotions and Social. */
export const DEFAULT_TABS: readonly InboxTab[] = ["promotions", "social"];

export function isInboxTab(value: string | null | undefined): value is InboxTab {
  return (INBOX_TABS as readonly string[]).includes(value ?? "");
}

/** The stored tab list ("promotions,social"): the optional tabs it names, in tab order. */
export function parseInboxTabs(value: string | null | undefined): InboxTab[] {
  if (value === null || value === undefined) return [...DEFAULT_TABS];
  const parts = value.split(",").map((p) => p.trim());
  return OPTIONAL_TABS.filter((t) => parts.includes(t));
}

/**
 * The tabs a folder shows: Primary and the chosen ones, while the split inbox
 * is on (`tabs` not null) and the folder has tabs (the inbox, and folders the
 * server said have them). Empty otherwise, and when no tab but Primary is
 * chosen (then the list is the whole folder).
 */
export function shownTabs(tabs: readonly InboxTab[] | null, folder: string, tabFolders: readonly string[]): InboxTab[] {
  if (tabs === null || !(folder === "INBOX" || tabFolders.includes(folder))) return [];
  const chosen = OPTIONAL_TABS.filter((t) => tabs.includes(t));
  return chosen.length === 0 ? [] : ["primary", ...chosen];
}

/**
 * The tab a folder's list shows: the one picked, Primary by default or when
 * the picked one has no tab (any more); null when the folder shows no tabs.
 */
export function listTab(tabs: readonly InboxTab[] | null, folder: string, tabFolders: readonly string[], picked: InboxTab | null): InboxTab | null {
  const shown = shownTabs(tabs, folder, tabFolders);
  if (shown.length === 0) return null;
  return picked && shown.includes(picked) ? picked : "primary";
}
