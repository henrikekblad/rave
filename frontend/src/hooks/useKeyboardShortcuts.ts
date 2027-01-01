"use client";

import { useEffect, useCallback, useMemo, useRef } from "react";
import { useUiStore, type OpenedBy } from "@/stores/useUiStore";
import { useUpdateFlags } from "@/hooks/useMessages";
import { useFolderLists } from "@/hooks/useFolderLists";
import { messageSelectionKey, selectsAcrossFolders, selectsAllMatching, type MessageSelectionKey } from "@/lib/messageSelection";
import { useRemoveTagFromMessage, useTagMessages } from "@/hooks/useTags";
import { useSearch } from "@/hooks/useSearch";
import { useListScope } from "@/hooks/useFolderSources";
import { useReplyToOpenMessage } from "@/hooks/useReplyToOpenMessage";
import { isValidCommittedSearch, normalizeSearchQuery } from "@/lib/search-parser";
import type { MessageHeader } from "@/types/message";
import { useComposeStore } from "@/stores/useComposeStore";
import { createMatcher, eventMatchesAny, isMacPlatform, isTypingTarget } from "@/lib/shortcuts/engine";
import { ALLOWED_WHILE_TYPING, NOTES_ONLY, isPaletteAction, type BindableAction, type ShortcutAction } from "@/lib/shortcuts/presets";
import { runPaletteAction } from "@/lib/shortcuts/paletteActions";
import { useShortcutBindings } from "@/lib/shortcuts/useShortcutBindings";
import {
  isCursorSelection,
  noteCursorSelection,
  noteImplicitSelection,
  noteSingleMessageSelection,
  runLastUndo,
  runShortcutHandler,
  runShortcutHandlerAfterRender,
  runShortcutHandlerSoon,
} from "@/lib/shortcuts/handlers";
import { snoozedFolderName } from "@/lib/snoozedFolder";
import { focusMailSearch } from "@/lib/crossView";
import { showFolder } from "@/lib/showFolder";
import { isPhoneLayout } from "@/lib/layout";
import { useConversationRowsStore } from "@/stores/useConversationRowsStore";
import { useFolders } from "@/hooks/useFolders";
import { goToFolderName, isTrashFolder } from "@/lib/folders";

/** Focus the settings search on screen; on a phone's tab page, go to the list first. */
function focusSettingsSearch() {
  const visible = () =>
    Array.from(document.querySelectorAll<HTMLInputElement>("[data-settings-search]")).find((el) => el.offsetParent !== null);
  const input = visible();
  if (input) {
    input.focus();
    input.select();
    return;
  }
  useUiStore.getState().setSettingsTab("");
  setTimeout(() => visible()?.focus(), 50);
}

const hasFlag = (m: { flags: string }, flag: string) => m.flags.includes(flag);

/** A focused control that Enter or Space presses (a button, a link, a menu item). */
function isPressable(el: Element | null): boolean {
  if (!el || el === document.body) return false;
  return !!el.closest("button, a[href], summary, [role=button], [role=link], [role=menuitem], [role=option], [role=tab], [role=checkbox], [role=switch]");
}

/** Actions on the open message or the list only make sense in the mail view. */
const MAIL_ONLY = new Set<ShortcutAction>([
  "reply", "replyAll", "forward", "next", "prev", "nextInThread", "prevInThread", "open", "archive",
  "archivePrev", "archiveNext", "removePrev", "removeNext", "delete", "spam", "star", "markRead", "markUnread", "toggleRead",
  "markUnreadFrom", "moreActions", "expandAll", "collapseAll",
  "moveTo", "label", "snooze", "mute", "assign", "makeTask", "select", "selectAll", "selectNone", "selectRead", "selectUnread",
  "selectStarred", "selectUnstarred",
]);

/** While messages are selected, these act on the selection instead of the open message. */
const BULK_ACTIONS = new Set<ShortcutAction>(["archive", "delete", "spam", "star", "markRead", "markUnread", "moveTo", "label", "snooze", "mute", "assign", "moreActions"]);

/**
 * With no message open and nothing selected, these act on the list's cursor
 * row (Gmail): through the selection bar, as if the row were selected, so a
 * conversation's row takes its whole conversation (a line of an expanded
 * conversation only its own message) and a move offers Undo.
 */
const CURSOR_ACTIONS = new Set<ShortcutAction>(["archive", "delete", "spam", "markRead", "markUnread", "moveTo", "label", "snooze", "mute", "moreActions"]);
/** Of those, the ones that open a menu: closed without a pick, the row is no longer selected. */
const CURSOR_MENUS = new Set<ShortcutAction>(["moveTo", "label", "snooze", "moreActions"]);
/** Of those, the ones that take the row out of the list: the cursor moves on first. */
const CURSOR_MOVES = new Set<ShortcutAction>(["archive", "delete", "spam"]);

type Target = { folder: string; uid: number };

/**
 * The app's keyboard shortcuts: one keydown handler, driven by the shortcut
 * set chosen in Settings → Reading (lib/shortcuts/presets.ts). Keys for what
 * an action bar does run that bar's own code (lib/shortcuts/handlers.ts).
 */
export function useKeyboardShortcuts() {
  const bindings = useShortcutBindings();
  const activeFolder = useUiStore((s) => s.activeFolder);
  // The trash, Sent, Drafts and Archive by what the server calls them (`[Gmail]/Trash`).
  const folders = useFolders().data?.folders;
  const scope = useListScope();
  const activeTagId = useUiStore((s) => s.activeTagId);
  const { data: tagData } = useTagMessages(activeTagId);
  const selectedMessageUid = useUiStore((s) => s.selectedMessageUid);
  const listCursorUid = useUiStore((s) => s.listCursorUid);
  const selectMessage = useUiStore((s) => s.selectMessage);
  const setActiveFolder = useUiStore((s) => s.setActiveFolder);
  const searchActive = useUiStore((s) => s.searchActive);
  const searchQuery = useUiStore((s) => s.searchQuery);
  const searchSortOrder = useUiStore((s) => s.searchSortOrder);

  const updateFlags = useUpdateFlags();
  const removeTag = useRemoveTagFromMessage();
  // The list's rows: its one list, or its inbox sections' one after the other.
  const { rows: listRows, isPlaceholderData } = useFolderLists(activeFolder, scope);
  const reply = useReplyToOpenMessage();

  const hasActiveSearch = searchActive && isValidCommittedSearch(normalizeSearchQuery(searchQuery));

  const { data: searchData } = useSearch(hasActiveSearch ? searchQuery : "", undefined, searchSortOrder);
  const searchResults = useMemo(() => searchData?.pages.flatMap((p) => p.results) ?? [], [searchData?.pages]);
  const folderMessages = useMemo(() => {
    if (activeTagId) return tagData?.messages ?? [];
    return isPlaceholderData ? [] : listRows;
  }, [activeTagId, tagData, listRows, isPlaceholderData]);

  const selectSearchResult = useCallback(
    (result: Target, openedBy: OpenedBy = "open") => {
      // A selection in the results stays (its keys carry each hit's folder).
      const kept = useUiStore.getState().selectedMessageUids;
      setActiveFolder(result.folder);
      if (kept.length > 0) useUiStore.getState().selectAllMessages(kept);
      selectMessage(result.uid, undefined, openedBy);
      (document.activeElement as HTMLElement)?.blur?.();
      useUiStore.getState().setKeyboardNav(true);
    },
    [setActiveFolder, selectMessage],
  );

  /**
   * The message after / before the open one in the list on screen (search
   * results or the folder), or after / before the list's cursor when the
   * message was closed. With neither: the first (next) or, in search
   * results, the last (previous); in a folder the first either way.
   * In conversation view the folder's order is the list's lines
   * (useConversationRowsStore): an expanded conversation's messages are
   * stepped through one by one; in the search results likewise the
   * messages of the open message's conversation listed under its hit (when
   * the open message is no hit), from SearchResults.
   */
  const neighbour = useCallback(
    (direction: "next" | "prev"): Target | null => {
      const anchor = selectedMessageUid ?? listCursorUid;
      if (hasActiveSearch) {
        const { searchOrder, searchOrderAt } = useConversationRowsStore.getState();
        if (searchOrder && searchOrder.length > 0) {
          let i = anchor === null ? -1 : searchOrder.findIndex((r) => r.folder === activeFolder && r.uid === anchor);
          if (i === -1 && anchor !== null) i = searchOrderAt;
          if (i !== -1) return searchOrder[direction === "next" ? i + 1 : i - 1] ?? null;
        }
        if (searchResults.length === 0) return null;
        const i =
          anchor === null
            ? -1
            : searchResults.findIndex((r) => r.folder_name === activeFolder && r.uid === anchor);
        const r =
          i === -1
            ? direction === "next"
              ? searchResults[0]
              : searchResults[searchResults.length - 1]
            : searchResults[direction === "next" ? i + 1 : i - 1];
        return r ? { folder: r.folder_name, uid: r.uid } : null;
      }
      const { order, orderAt } = useConversationRowsStore.getState();
      if (order && !activeTagId) {
        if (order.length === 0) return null;
        let i = anchor === null ? -1 : order.findIndex((r) => r.folder === activeFolder && r.uid === anchor);
        // A message shown by its conversation's (collapsed) row.
        if (i === -1 && anchor !== null) i = orderAt;
        if (i === -1) return order[0];
        return order[direction === "next" ? i + 1 : i - 1] ?? null;
      }
      if (folderMessages.length === 0) return null;
      const i = anchor === null ? -1 : folderMessages.findIndex((m) => m.uid === anchor && m.folder_name === activeFolder);
      if (i === -1) return { folder: folderMessages[0].folder_name, uid: folderMessages[0].uid };
      const m = folderMessages[direction === "next" ? i + 1 : i - 1];
      return m ? { folder: m.folder_name, uid: m.uid } : null;
    },
    [hasActiveSearch, searchResults, folderMessages, selectedMessageUid, listCursorUid, activeFolder, activeTagId],
  );

  /** Whether a row is on screen in the search results (a hit, or a message listed under one). */
  const inSearchResults = useCallback(
    (target: Target) =>
      searchResults.some((x) => x.folder_name === target.folder && x.uid === target.uid) ||
      !!useConversationRowsStore.getState().searchOrder?.some((x) => x.folder === target.folder && x.uid === target.uid),
    [searchResults],
  );

  /**
   * Move the list's cursor to a row without opening it (j/k while no message
   * is open, as in Gmail's list). False when there is no such row.
   */
  const moveCursor = useCallback(
    (target: Target | null): boolean => {
      if (!target) return false;
      if (hasActiveSearch && !inSearchResults(target)) return false;
      const ui = useUiStore.getState();
      ui.setListCursor(target.uid, target.folder === ui.activeFolder ? undefined : target.folder);
      (document.activeElement as HTMLElement)?.blur?.();
      ui.setKeyboardNav(true);
      return true;
    },
    [hasActiveSearch, inSearchResults],
  );

  const goTo = useCallback(
    // openedBy "step" for j/k and the arrows (and archive-then-next): with "On
    // open" the message waits a moment before it is marked read; Enter opens.
    (target: Target | null, openedBy: OpenedBy) => {
      if (!target) return;
      if (hasActiveSearch) {
        // A hit, or a message listed under one (useConversationRowsStore.searchOrder).
        if (inSearchResults(target)) selectSearchResult(target, openedBy);
        return;
      }
      if (activeTagId) selectMessage(target.uid, target.folder, openedBy);
      else selectMessage(target.uid, undefined, openedBy);
      (document.activeElement as HTMLElement)?.blur?.();
      useUiStore.getState().setKeyboardNav(true);
    },
    [hasActiveSearch, inSearchResults, selectSearchResult, selectMessage, activeTagId],
  );

  // What the handler reads, current when the key is pressed.
  const current = { activeFolder, folders, activeTagId, selectedMessageUid, folderMessages, searchResults, hasActiveSearch, neighbour, goTo, moveCursor, reply, updateFlags, removeTag };
  const state = useRef(current);
  useEffect(() => {
    state.current = current;
  });

  // The list's cursor row left the list on screen (Shift+I under the Unread
  // filter, a move from another device): the cursor goes on to the next row
  // still there (older, or newer at the end), as after e or #, so a key never
  // takes a row that is no longer shown. Only within the same list: a search
  // keeps the folder's cursor for when it closes.
  // The lines are read from the list's store when the rows change (the list
  // sets them in its own effect, which runs first); subscribing to them here
  // would render the whole mail view again each time the list sets them.
  const listId = hasActiveSearch ? `search\n${searchQuery}` : `folder\n${activeFolder}\n${activeTagId ?? ""}`;
  const shownBefore = useRef<{ listId: string; rows: Target[]; threads: Map<unknown, string> } | null>(null);
  useEffect(() => {
    const { order, searchOrder } = useConversationRowsStore.getState();
    const hits = hasActiveSearch ? searchResults : folderMessages;
    const lines = hasActiveSearch ? searchOrder : activeTagId ? null : order;
    const shownRows: Target[] = lines && lines.length > 0 ? lines : hits.map((m) => ({ folder: m.folder_name, uid: m.uid }));
    const before = shownBefore.current;
    const ui = useUiStore.getState();
    const across = selectsAcrossFolders(ui);
    // Each conversation row's conversation, by its selection key.
    const threads = new Map<unknown, string>();
    for (const m of hits) {
      const thread = (m as { thread_key?: string }).thread_key;
      if (thread) threads.set(messageSelectionKey(m, across), `${m.folder_name}\n${thread}`);
    }
    shownBefore.current = { listId, rows: shownRows, threads };
    // Selected rows that left the list (read under the Unread filter, unstarred
    // in Starred: actions that keep the selection, #156) are no longer
    // selected, so a later key never takes mail that is not shown. A
    // conversation whose row now stands for another of its messages (a reply
    // came in) stays selected, as that row; "Select all N matching" stays on.
    if (before && before.listId === listId && shownRows.length > 0 && ui.selectedMessageUids.length > 0) {
      const keyOf = (r: Target) => messageSelectionKey({ uid: r.uid, folder_name: r.folder }, across);
      const shownKeys = new Set<unknown>([...shownRows.map(keyOf), ...hits.map((m) => messageSelectionKey(m, across))]);
      const gone = new Set<unknown>(before.rows.map(keyOf).filter((k) => !shownKeys.has(k)));
      if (gone.size > 0 && ui.selectedMessageUids.some((k) => gone.has(k))) {
        const rowOfThread = new Map<string, MessageSelectionKey>();
        for (const [key, thread] of threads) rowOfThread.set(thread, key as MessageSelectionKey);
        const next: MessageSelectionKey[] = [];
        for (const k of ui.selectedMessageUids) {
          const now = gone.has(k) ? rowOfThread.get(before.threads.get(k) ?? "") : k;
          if (now !== undefined && !next.includes(now)) next.push(now);
        }
        const allMatching = selectsAllMatching(ui);
        if (next.length > 0) {
          ui.selectAllMessages(next);
          if (allMatching) useUiStore.getState().setSelectAllMatching(true);
        } else ui.clearBulkSelection();
      }
    }
    const cursor = ui.listCursorUid;
    // A list still loading (no rows) says nothing yet.
    if (!before || before.listId !== listId || cursor === null || ui.selectedMessageUid !== null || shownRows.length === 0) return;
    const folder = ui.activeFolder;
    const isCursor = (r: Target) => r.folder === folder && r.uid === cursor;
    // A message shown by its (collapsed) conversation's row is on screen too.
    if (shownRows.some(isCursor) || hits.some((m) => m.folder_name === folder && m.uid === cursor)) return;
    const was = before.rows.findIndex(isCursor);
    if (was < 0) return;
    const still = (r: Target) => shownRows.some((x) => x.folder === r.folder && x.uid === r.uid);
    const next = before.rows.slice(was + 1).find(still) ?? before.rows.slice(0, was).reverse().find(still) ?? null;
    if (next) ui.setListCursor(next.uid, next.folder === folder ? undefined : next.folder);
    else ui.setListCursor(null);
  }, [listId, hasActiveSearch, activeTagId, searchResults, folderMessages]);

  const matcher = useMemo(
    () => createMatcher(bindings, { allowWhileTyping: ALLOWED_WHILE_TYPING }),
    [bindings],
  );

  useEffect(() => {
    function setFlag(uid: number, flag: string, add: boolean) {
      const { updateFlags, activeFolder } = state.current;
      updateFlags.mutate({ folder: activeFolder, uid, flags: [flag], add });
    }

    // As a click on the folder does: out of a search, into the folder; the
    // folder shown already keeps its selection (lib/showFolder).
    const goFolder = showFolder;

    /**
     * Show the mail a search finds as the list (Gmail's g s, g a): the
     * results, with the focus left where it was and the cursor on the first
     * of them (useFirstRowCursor), so x, o and j/k go on from there.
     */
    function goSearch(query: string) {
      const ui = useUiStore.getState();
      ui.setViewMode("mail");
      ui.setActiveTag(null);
      ui.setSearchQuery(query);
      ui.setSearchActive(true);
      ui.setListCursorToFirst(true);
      ui.setMobileSearchOpen(true);
      ui.setMobilePanelView("list");
      const el = document.activeElement as HTMLElement | null;
      if (el?.matches?.("[data-search-input]")) el.blur();
    }

    /**
     * Whether the row of `uid` in the active folder is in the list on screen:
     * a search result (or a message listed under one) while searching, else
     * a row (or an expanded conversation's line) of the folder's list. The
     * list's cursor is kept across a search, so it may be on a row that is
     * not shown.
     */
    function onScreen(uid: number): boolean {
      const { activeFolder, hasActiveSearch, searchResults, folderMessages } = state.current;
      const { order, searchOrder } = useConversationRowsStore.getState();
      return hasActiveSearch
        ? searchResults.some((r) => r.folder_name === activeFolder && r.uid === uid) ||
            !!searchOrder?.some((r) => r.folder === activeFolder && r.uid === uid)
        : folderMessages.some((m) => m.uid === uid && m.folder_name === activeFolder) ||
            (!!order && order.some((r) => r.folder === activeFolder && r.uid === uid));
    }

    /** The flags of a row on screen (the search results while searching, else the list). */
    function rowFlags(folder: string, uid: number): string | null {
      const { hasActiveSearch, searchResults, folderMessages } = state.current;
      const rows: Pick<MessageHeader, "uid" | "folder_name" | "flags">[] = hasActiveSearch ? searchResults : folderMessages;
      return rows.find((m) => m.uid === uid && m.folder_name === folder)?.flags ?? null;
    }

    /**
     * An action on the list's cursor row (no message open, nothing selected):
     * x selects it, s stars it, and the rest act on it through the selection
     * bar (CURSOR_ACTIONS). False when it does not apply. A cursor on a row
     * that is not on screen (left in the folder's list while a search shows
     * other mail) takes nothing: the key must not act on a message the user
     * cannot see.
     */
    function runOnCursor(action: ShortcutAction): boolean | null {
      const ui = useUiStore.getState();
      const { activeFolder, neighbour, moveCursor } = state.current;
      const cursor = ui.listCursorUid;
      if (cursor === null || ui.selectedMessageUid !== null || !onScreen(cursor)) return null;
      const key = messageSelectionKey({ uid: cursor, folder_name: activeFolder }, selectsAcrossFolders(ui));
      if (action === "select") {
        ui.toggleBulkSelect(key);
        return true;
      }
      if (action === "star") {
        const flags = rowFlags(activeFolder, cursor);
        setFlag(cursor, "\\Flagged", !(flags !== null && hasFlag({ flags }, "\\Flagged")));
        return true;
      }
      // Rows selected by the user take the key; the row the previous key
      // selected for itself (still being acted on) does not.
      const previous = ui.selectedMessageUids.length > 0;
      if (!CURSOR_ACTIONS.has(action) || (previous && !isCursorSelection(ui.selectedMessageUids))) return null;
      if (action === "snooze" && isTrashFolder(state.current.folders, activeFolder)) return false;
      // The row leaves the list: the cursor goes on to the next one (older,
      // or newer at the end), as in Gmail.
      if (CURSOR_MOVES.has(action)) {
        const next = neighbour("next") ?? neighbour("prev");
        if (next && !(next.folder === activeFolder && next.uid === cursor)) moveCursor(next);
      }
      noteImplicitSelection(CURSOR_MENUS.has(action) ? key : null);
      // On a line of an expanded conversation: that message alone (as with
      // it open); on a conversation's row: the whole conversation.
      const picked = [key];
      const line = state.current.hasActiveSearch ? null : useConversationRowsStore.getState().order?.find((r) => r.folder === activeFolder && r.uid === cursor);
      noteSingleMessageSelection(line?.sub ? picked : null);
      noteCursorSelection(CURSOR_MENUS.has(action) ? null : picked);
      ui.selectAllMessages(picked);
      // The selection bar is on screen with the previous key's row: its
      // handlers run once it has the new one.
      if (previous) runShortcutHandlerAfterRender("bulk", action);
      else runShortcutHandlerSoon("bulk", action);
      return true;
    }

    /** Select the rows on screen that match: the search results while searching, else the list. */
    function selectWhere(pred: (m: { flags: string }) => boolean) {
      const ui = useUiStore.getState();
      const { hasActiveSearch, searchResults, folderMessages } = state.current;
      const rows: Pick<MessageHeader, "uid" | "folder_name" | "flags">[] = hasActiveSearch ? searchResults : folderMessages;
      const uids = rows.filter(pred).map((m) => messageSelectionKey(m, selectsAcrossFolders(ui)));
      if (uids.length) ui.selectAllMessages(uids);
      else ui.clearBulkSelection();
    }

    /** Carry out an action; false when it did nothing (the key then keeps its usual meaning). */
    function run(action: BindableAction): boolean {
      // A palette command with a key of its own runs as the palette runs it (issue #168).
      if (isPaletteAction(action)) return runPaletteAction(action);
      const ui = useUiStore.getState();
      const { activeFolder, selectedMessageUid: uid, folderMessages, neighbour, goTo, reply } = state.current;
      if (MAIL_ONLY.has(action) && ui.viewMode !== "mail") return false;
      if (NOTES_ONLY.has(action)) {
        if (ui.viewMode !== "notes") return false;
        // ⌥+←/→ moves by word in a text field on a Mac: it keeps doing that there.
        if ((action === "noteTabNext" || action === "noteTabPrev") && isMacPlatform() && isTypingTarget(document.activeElement)) return false;
        return runShortcutHandler("notes", action);
      }

      if (BULK_ACTIONS.has(action) && ui.selectedMessageUids.length > 0 && !(uid === null && isCursorSelection(ui.selectedMessageUids))) {
        return runShortcutHandler("bulk", action);
      }
      if (uid === null && ui.viewMode === "mail") {
        const done = runOnCursor(action);
        if (done !== null) return done;
      }

      switch (action) {
        case "help":
          ui.setShortcutsOpen(true);
          return true;
        case "commandPalette":
          ui.setCommandPaletteOpen(true);
          return true;
        case "globalSearch":
          ui.setGlobalSearchOpen(true);
          return true;
        case "search":
          // The search of the view: in Settings the settings search, in Mail
          // the mail search (Gmail's /); views without a search key of their
          // own get the global search, which searches them too.
          if (ui.viewMode === "settings") {
            focusSettingsSearch();
            return true;
          }
          if (ui.viewMode !== "mail") {
            ui.setGlobalSearchOpen(true);
            return true;
          }
          void focusMailSearch();
          return true;
        case "compose":
          useComposeStore.getState().openCompose();
          return true;
        case "undo":
          return runLastUndo();

        case "goInbox":
          goFolder("INBOX");
          return true;
        case "goSent":
          goFolder(goToFolderName(state.current.folders, "sent"));
          return true;
        case "goDrafts":
          goFolder(goToFolderName(state.current.folders, "drafts"));
          return true;
        case "goArchive":
          goFolder(goToFolderName(state.current.folders, "archive"));
          return true;
        case "goSnoozed":
          goFolder(snoozedFolderName());
          return true;
        case "goMail":
          ui.setViewMode("mail");
          return true;
        case "goStarred":
          // Starred mail of every folder, like Gmail's Starred: a search.
          goSearch("is:starred");
          return true;
        case "goAllMail":
          // Gmail's All Mail: every folder but the trash and spam (a search, as
          // Rave has no such folder).
          goSearch("in:all");
          return true;
        case "goLabel":
          // Gmail's g l: the mail search, with the tag operator typed in.
          ui.setSearchSeed({ view: "mail", query: "label:" });
          void focusMailSearch();
          return true;
        case "goTasks":
          ui.setViewMode("tasks");
          return true;
        case "goContacts":
          ui.setViewMode("contacts");
          return true;
        case "goCalendar":
          ui.setViewMode("calendar");
          return true;

        case "next":
        case "prev": {
          const target = neighbour(action);
          // No message open: the list's cursor moves (Gmail's list view); with
          // one open, the next or previous one opens (its conversation view).
          if (uid === null) return state.current.moveCursor(target);
          goTo(target, "step");
          return target !== null;
        }
        case "open":
          if (uid === null) {
            // The row under the list's cursor (a message just closed), else the first.
            const cursor = ui.listCursorUid;
            if (cursor !== null && onScreen(cursor)) {
              goTo({ folder: activeFolder, uid: cursor }, "open");
              return true;
            }
            const first = neighbour("next");
            goTo(first, "open");
            return first !== null;
          }
          // Picked by the user: a message shown automatically now counts as opened.
          ui.selectMessage(uid);
          return true;
        case "backToList":
          // Without a reading pane the open message covers the list (or the
          // search results): back to them first. Closing a message leaves the
          // list's cursor on its row (Gmail's u), and clearing the search keeps
          // the open message open, so the folder list comes back at it.
          // A selection ends next (issue #166), before the search and the
          // message beside the list.
          if (uid !== null && (ui.readingPane === "off" || isPhoneLayout())) ui.closeMessage();
          else if (ui.selectedMessageUids.length > 0 || ui.bulkSelectMode) ui.clearBulkSelection();
          else if (ui.searchActive) ui.clearSearch();
          else if (uid !== null) ui.closeMessage();
          else return false;
          return true;

        case "selectAll":
          selectWhere(() => true);
          return true;
        case "selectNone":
          ui.clearBulkSelection();
          return true;
        case "selectRead":
          selectWhere((m) => hasFlag(m, "\\Seen"));
          return true;
        case "selectUnread":
          selectWhere((m) => !hasFlag(m, "\\Seen"));
          return true;
        case "selectStarred":
          selectWhere((m) => hasFlag(m, "\\Flagged"));
          return true;
        case "selectUnstarred":
          selectWhere((m) => !hasFlag(m, "\\Flagged"));
          return true;
        default:
          break;
      }

      // The rest act on the open message.
      if (uid === null) return false;
      const row = folderMessages.find((m) => m.uid === uid && m.folder_name === activeFolder);

      switch (action) {
        case "reply":
          if (runShortcutHandler("reader", "reply")) return true;
          reply?.();
          return !!reply;
        case "makeTask":
        case "mute":
        case "assign":
        case "replyAll":
        case "forward":
        case "archive":
        case "delete":
        case "spam":
          return runShortcutHandler("reader", action);
        case "archivePrev":
        case "archiveNext": {
          // Gmail: archive, then on to the newer (}) or older ({) conversation.
          const target = neighbour(action === "archiveNext" ? "next" : "prev");
          if (!runShortcutHandler("reader", "archive")) return false;
          if (target) goTo(target, "step");
          return true;
        }
        case "removePrev":
        case "removeNext": {
          // Gmail's ] and [: out of the view shown, then on to the newer (])
          // or older ([) one. In a tag's list the tag comes off (Gmail's
          // labels); anywhere else that is archiving.
          const target = neighbour(action === "removeNext" ? "next" : "prev");
          const { activeTagId, removeTag } = state.current;
          if (activeTagId) removeTag.mutate({ tagId: activeTagId, messageUid: uid, messageFolder: activeFolder });
          else if (!runShortcutHandler("reader", "archive")) return false;
          if (target) goTo(target, "step");
          else if (activeTagId) ui.closeMessage();
          return true;
        }
        case "moreActions":
          return runShortcutHandler("more", "moreActions");
        case "expandAll":
        case "collapseAll":
          return runShortcutHandler("thread", action);
        case "markUnreadFrom":
          // The conversation's list does it for this and the later messages;
          // a message on its own is just marked unread. Back to the list, so
          // it is not marked read again.
          if (runShortcutHandler("thread", "markUnreadFrom")) return true;
          setFlag(uid, "\\Seen", false);
          ui.closeMessage();
          return true;
        case "nextInThread":
        case "prevInThread":
          return runShortcutHandler("thread", action);
        case "star":
          if (runShortcutHandler("reader", "star")) return true;
          if (row) setFlag(uid, "\\Flagged", !hasFlag(row, "\\Flagged"));
          return !!row;
        case "markRead":
          setFlag(uid, "\\Seen", true);
          return true;
        case "markUnread":
          setFlag(uid, "\\Seen", false);
          return true;
        case "toggleRead":
          if (row) setFlag(uid, "\\Seen", !hasFlag(row, "\\Seen"));
          return !!row;
        case "moveTo":
          ui.setMoveMenuOpen(true);
          return true;
        case "label":
          ui.setTagMenuOpen(true);
          return true;
        case "snooze":
          if (isTrashFolder(state.current.folders, activeFolder)) return false;
          ui.setSnoozeMenuOpen(true);
          return true;
        case "select":
          ui.toggleBulkSelect(messageSelectionKey({ uid, folder_name: activeFolder }, selectsAcrossFolders(ui)));
          return true;
        default:
          return false;
      }
    }

    function handleKeyDown(e: KeyboardEvent) {
      if (e.defaultPrevented) return;
      const ui = useUiStore.getState();
      const searchInput = document.querySelector("[data-search-input]") as HTMLInputElement | null;
      const inSearchField = !!searchInput && document.activeElement === searchInput;
      const hasActiveSearch = ui.searchActive && isValidCommittedSearch(normalizeSearchQuery(ui.searchQuery));

      // Arrow keys leave the search field for the results.
      if (hasActiveSearch && inSearchField && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
        searchInput.blur();
      }

      // Ctrl/⌘+A in search results selects the search text (Rave's own), unless
      // the keys in use select all with it (Outlook, Thunderbird, or the
      // user's own key): then it selects the results, as in a folder,
      // outside the search field.
      const ctrlASelectsAll = !inSearchField && eventMatchesAny(bindings.selectAll, e);
      if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key === "a" && ui.searchActive && searchInput && !ctrlASelectsAll) {
        e.preventDefault();
        searchInput.focus();
        searchInput.select();
        return;
      }

      // The shortcut list, the command palette and the global search take the keys while open,
      // and an attachment preview: arrows page through it or scroll a PDF,
      // not the list behind it (also with the focus out of it, after a click
      // into a PDF).
      if (ui.shortcutsOpen || ui.commandPaletteOpen || ui.globalSearchOpen) return;
      if (document.querySelector("[data-attachment-preview]")) return;
      // Enter and Space on a focused button or link press it.
      if ((e.key === "Enter" || e.key === " ") && isPressable(document.activeElement)) return;

      const result = matcher.match(e, isTypingTarget(document.activeElement));
      if (result.kind === "pending") {
        e.preventDefault();
        return;
      }
      if (result.kind === "action" && run(result.action)) e.preventDefault();
    }

    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
      matcher.reset();
    };
  }, [matcher, bindings]);
}
