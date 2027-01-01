/**
 * Query keys of a folder's message lists. A folder has its whole list
 * (["messages", folder]) and, for the archive shown by year, one list per year
 * (["messages", folder, "year", 2025]), lists of a part of it (one account's
 * mail, quick filters: ["messages", folder, "view", ...]), the year counts
 * (["messages", folder, "years"]) and the per-account unread counts
 * (["messages", folder, "sources"]). Everything under ["messages", folder]
 * refetches when the folder changes (a move, a delete, a WebSocket event), so
 * the year counts follow mail moved into or out of the archive.
 */

import { replaceEqualDeep, type InfiniteData, type QueryClient, type QueryKey } from "@tanstack/react-query";

import { QUICK_FILTERS, type QuickFilter } from "@/lib/quickFilters";
import { listTab, type InboxTab } from "@/lib/inboxTabs";
import { listSections, sectionKey, showsSections, type ListSection } from "@/lib/inboxSections";
import { messageSelectionKey } from "@/lib/messageSelection";
import { useUiStore } from "@/stores/useUiStore";
import type { MessageHeader, MessagesResponse } from "@/types/message";
import type { AssignedFilter } from "@/lib/sharedConversations";

export type MessageListData = InfiniteData<MessagesResponse>;

export { QUICK_FILTERS, type QuickFilter } from "@/lib/quickFilters";

/**
 * Which part of a folder a list shows: one year (archive by year), one
 * connected account's mail (`source`: an account id, or "direct" for mail
 * that arrived in the mailbox itself; the per-account inbox) and the quick
 * filters, and the inbox tab (split inbox; null: no tabs, the whole folder).
 * A bare year (or null) is the same as `{ year }`.
 */
export interface ListScope {
  year?: number | null;
  source?: string | null;
  filters?: readonly QuickFilter[];
  tab?: InboxTab | null;
  /** A shared mailbox's Assigned to me / Unassigned. */
  assigned?: AssignedFilter | null;
  /** An inbox section's condition (lib/inboxSections: `unread`, `tag:<id>`, …). */
  section?: string | null;
  /** The inbox sections before it, whose mail it leaves out (Everything else: all of them). */
  except?: readonly string[];
}

interface Scope {
  year: number | null;
  source: string | null;
  filters: QuickFilter[];
  tab: InboxTab | null;
  assigned: AssignedFilter | null;
  section: string | null;
  except: readonly string[];
}

function scopeOf(scope: ListScope | number | null | undefined): Scope {
  if (scope === null || scope === undefined || typeof scope === "number") {
    return { year: scope ?? null, source: null, filters: [], tab: null, assigned: null, section: null, except: [] };
  }
  const filters = QUICK_FILTERS.filter((f) => scope.filters?.includes(f));
  return {
    year: scope.year ?? null,
    source: scope.source ?? null,
    filters,
    tab: scope.tab ?? null,
    assigned: scope.assigned ?? null,
    section: scope.section ?? null,
    except: scope.except ?? [],
  };
}

/**
 * The list of `folder`, of one year of it, or of another part of it
 * (["messages", folder, "view", "<year>|<source>|<filters>"], then the inbox
 * tab, a shared mailbox's assignment filter and an inbox section when there
 * are).
 */
export function messageListKey(folder: string, scope: ListScope | number | null = null): QueryKey {
  const { year, source, filters, tab, assigned, section, except } = scopeOf(scope);
  if (source === null && filters.length === 0 && tab === null && assigned === null && section === null && except.length === 0) {
    return year === null ? ["messages", folder] : ["messages", folder, "year", year];
  }
  let view = `${year ?? ""}|${source ?? ""}|${filters.join(",")}`;
  if (tab !== null) view += `|${tab}`;
  if (assigned !== null) view += `|assigned:${assigned}`;
  if (section !== null || except.length > 0) view += `|section:${section ?? ""}|except:${except.join(",")}`;
  return ["messages", folder, "view", view];
}

/** The query parameters of a list's part of the folder ("" for all of it), each starting with "&". */
export function listScopeParams(scope: ListScope | number | null = null): string {
  const { year, source, filters, tab, assigned, section, except } = scopeOf(scope);
  let q = year === null ? "" : `&year=${year}&tz_offset=${newYearTzOffset()}`;
  if (source !== null) q += `&source=${encodeURIComponent(source)}`;
  if (tab !== null) q += `&tab=${tab}`;
  for (const f of filters) q += f === "attachments" ? "&has_attachment=1" : `&${f}=1`;
  if (assigned !== null) q += `&assigned=${assigned}`;
  if (section !== null) q += `&section=${encodeURIComponent(section)}`;
  if (except.length > 0) q += `&except=${encodeURIComponent(except.join(","))}`;
  return q;
}

/** The year counts of `folder` (archive by year). */
export function folderYearsKey(folder: string): QueryKey {
  return ["messages", folder, "years"];
}

/** The connected accounts delivering into `folder`, with their unread counts (per-account inbox). */
export function folderSourcesKey(folder: string): QueryKey {
  return ["messages", folder, "sources"];
}

/** The inbox tabs of `folder` with their unread counts (of one account's mail with `source`). */
export function folderTabsKey(folder: string, source: string | null = null): QueryKey {
  return ["messages", folder, "tabs", source ?? ""];
}

/** The part of the open folder shown (year, account, quick filters, inbox tab). */
export function shownScope(): ListScope {
  const { activeFolder, activeYear, activeSource, listFilters, listAssigned, activeTab, inboxTabs, tabFolders } = useUiStore.getState();
  const tab = activeYear === null ? listTab(inboxTabs, activeFolder, tabFolders, activeTab) : null;
  return { year: activeYear, source: activeSource, filters: listFilters, tab, assigned: listAssigned };
}

/** The list of `folder` on screen: the part shown when that is the open folder. */
export function shownListKey(folder: string): QueryKey {
  const { activeFolder } = useUiStore.getState();
  return messageListKey(folder, activeFolder === folder ? shownScope() : null);
}

/** The list of one inbox section of the part `base` of the inbox. */
export function sectionScope(base: ListScope, section: ListSection): ListScope {
  return { ...base, section: section.spec, except: section.except };
}

/**
 * The lists of `folder` on screen, in order: the inbox's sections not folded
 * (an inbox type other than Default), else its one list (`shownListKey`).
 */
export function shownListKeys(folder: string): QueryKey[] {
  const ui = useUiStore.getState();
  if (ui.activeFolder !== folder || !showsSections(ui.inboxView, folder, ui.activeYear, ui.activeTagId !== null)) {
    return [shownListKey(folder)];
  }
  const base = shownScope();
  return listSections(ui.inboxView)
    .filter((s) => !ui.collapsedSections.includes(sectionKey(s)))
    .map((s) => messageListKey(folder, sectionScope(base, s)));
}

/** The rows of `folder` on screen, in order (see shownListKeys); undefined while none has loaded. */
export function shownListMessages(queryClient: QueryClient, folder: string): MessagesResponse["messages"] | undefined {
  const lists = shownListKeys(folder).map((key) => queryClient.getQueryData<MessageListData>(key));
  if (lists.every((l) => !l?.pages)) return undefined;
  return lists.flatMap((l) => l?.pages.flatMap((p) => p.messages) ?? []);
}

/**
 * The inbox's sections' rows with each message only in the first section
 * that has it. Each section's list is its own request, so a message that
 * moved between two sections (read, starred, tagged) shows in both while
 * only one of them has been fetched again.
 */
export function firstSectionWins(lists: readonly MessageHeader[][]): MessageHeader[][] {
  const seen = new Set<string | number>();
  return lists.map((rows) => {
    const kept = rows.filter((m) => {
      const key = messageSelectionKey(m, false);
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
    return kept.length === rows.length ? rows : kept;
  });
}

/** The newest of the rows by date (the first of them on a tie); undefined for none. */
export function newestRow<T extends { date: string }>(rows: readonly T[]): T | undefined {
  let best: T | undefined;
  let bestAt = Number.NEGATIVE_INFINITY;
  for (const m of rows) {
    const at = Date.parse(m.date);
    if (best === undefined || at > bestAt) {
      best = m;
      bestAt = Number.isNaN(at) ? Number.NEGATIVE_INFINITY : at;
    }
  }
  return best;
}

/**
 * After a message's flags or tags changed in `folder`: when the folder shows
 * as inbox sections that the change can move a message between (Unread
 * first: read or unread; Starred first: starred; Sections: a tag section on a
 * tag change, a saved search on any change), their lists are fetched again,
 * so the message goes to its section. The patched rows alone stay where
 * they were.
 */
export function refreshSectionsAfter(queryClient: QueryClient, folder: string, change: { flags?: readonly string[]; tag?: boolean }): void {
  const ui = useUiStore.getState();
  const view = ui.inboxView;
  if (!showsSections(view, folder, ui.activeYear, ui.activeTagId !== null)) return;
  const flags = change.flags ?? [];
  const moves =
    view.type === "unread"
      ? flags.includes("\\Seen")
      : view.type === "starred"
        ? flags.includes("\\Flagged")
        : view.sections.some((s) => s.kind === "search" || (s.kind === "tag" && !!change.tag));
  if (!moves) return;
  void queryClient.invalidateQueries({
    queryKey: ["messages", folder, "view"],
    predicate: (q) => {
      const view = q.queryKey[3];
      return typeof view === "string" && view.includes("|section:");
    },
  });
}

/** The message lists of `folder` (whole, per year, filtered), not its counts. */
export function messageListsFilter(folder: string) {
  return {
    queryKey: ["messages", folder],
    predicate: (q: { queryKey: QueryKey }) =>
      q.queryKey[2] === undefined || q.queryKey[2] === "year" || q.queryKey[2] === "view",
  };
}

/** Change every loaded list of `folder` (whole and per year) the same way. */
export function patchMessageLists(
  queryClient: QueryClient,
  folder: string,
  patch: (old: MessageListData) => MessageListData,
): void {
  queryClient.setQueriesData<MessageListData>(messageListsFilter(folder), (old) => (old?.pages ? patch(old) : old));
}

/** The loaded lists of `folder`, to put back with `restoreMessageLists`. */
export function snapshotMessageLists(queryClient: QueryClient, folder: string): [QueryKey, MessageListData | undefined][] {
  return queryClient.getQueriesData<MessageListData>(messageListsFilter(folder));
}

export function restoreMessageLists(queryClient: QueryClient, snapshot: [QueryKey, MessageListData | undefined][] | undefined): void {
  for (const [key, data] of snapshot ?? []) queryClient.setQueryData(key, data);
}

/**
 * Minutes east of UTC at New Year in the browser's time zone. Years are
 * counted and listed with this one offset, so a year's count and its list
 * always agree (New Year falls in winter time in the northern hemisphere, in
 * summer time in the southern one; this offset is the one in force then).
 */
export function newYearTzOffset(now: Date = new Date()): number {
  const offset = -new Date(now.getFullYear(), 0, 1).getTimezoneOffset();
  return offset === 0 ? 0 : offset; // not -0 in the URL
}

/** A folder's title with the year shown, if one is (archive by year): "Archive · 2025". */
export function withYear(title: string, year: number | null): string {
  return year === null ? title : `${title} · ${year}`;
}

/**
 * The senders of the selected rows, as the loaded folder lists and search
 * results have them (lower-cased, each once). A row not loaded (gone
 * already) has none.
 */
export function cachedSenders(queryClient: QueryClient, refs: readonly { folder: string; uid: number }[]): string[] {
  const key = (folder: string, uid: number) => `${folder}\n${uid}`;
  const want = new Set(refs.map(({ folder, uid }) => key(folder, uid)));
  const senders = new Set<string>();
  const take = (rows: unknown) => {
    if (!Array.isArray(rows)) return;
    for (const row of rows as { uid?: number; folder_name?: string; from_address?: string }[]) {
      if (row?.from_address && row.folder_name !== undefined && row.uid !== undefined && want.has(key(row.folder_name, row.uid))) {
        senders.add(row.from_address.toLowerCase());
      }
    }
  };
  for (const queryKey of [["messages"], ["search"], ["search-server"]]) {
    for (const [, data] of queryClient.getQueriesData<unknown>({ queryKey })) {
      const d = data as { pages?: unknown[]; messages?: unknown; results?: unknown } | undefined;
      for (const page of d?.pages ?? [d]) {
        const p = page as { messages?: unknown; results?: unknown } | undefined;
        take(p?.messages);
        take(p?.results);
      }
    }
  }
  return Array.from(senders);
}

/**
 * A fresh list with the cached rows kept where nothing about them changed
 * (the lists' `structuralSharing`). Every response mints a new folder token
 * for each row (`folder_id`: the folder encrypted with a fresh nonce), so no
 * row was ever equal to its cached one and each refresh (new mail, the reload
 * after the folder preview) re-rendered every visible row. A token is good
 * for the whole session (the key is the session's, nothing expires), so a
 * kept row's older one still works for every request that sends it back; a
 * row is matched by folder and UID, never by its token.
 */
export function shareListRows(old: unknown, next: unknown): unknown {
  const prev = old as MessageListData | undefined;
  const fresh = next as MessageListData | undefined;
  if (!prev?.pages || !fresh?.pages) return replaceEqualDeep(old, next);
  const key = (m: MessagesResponse["messages"][number]) => `${m.folder_name}\u0000${m.uid}`;
  const cached = new Map<string, MessagesResponse["messages"][number]>();
  for (const page of prev.pages) for (const m of page.messages) cached.set(key(m), m);
  // Row by row, not by position: new mail on top moves every row down one.
  const pages = fresh.pages.map((page, i) => {
    const messages = page.messages.map((m) => {
      const was = cached.get(key(m));
      return was ? replaceEqualDeep(was, { ...m, folder_id: was.folder_id }) : m;
    });
    const before = prev.pages[i];
    const same =
      !!before &&
      before.messages.length === messages.length &&
      before.messages.every((m, k) => m === messages[k]) &&
      sameFields(before, page);
    return same ? before : { ...page, messages };
  });
  const unchanged =
    pages.length === prev.pages.length &&
    pages.every((p, i) => p === prev.pages[i]) &&
    replaceEqualDeep(prev.pageParams, fresh.pageParams) === prev.pageParams;
  return unchanged ? prev : { ...fresh, pages };
}

/** Whether two pages of a list agree on everything but their rows (counts, page, syncing). */
function sameFields(a: MessagesResponse, b: MessagesResponse): boolean {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
  keys.delete("messages");
  return [...keys].every((k) => Object.is(a[k as keyof MessagesResponse], b[k as keyof MessagesResponse]));
}
