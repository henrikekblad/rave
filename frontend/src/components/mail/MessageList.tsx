"use client";

import { isPhoneLayout } from "@/lib/layout";
import { showListAvatars } from "@/lib/senderImages";
import { setSenderImageLookupsPaused } from "@/hooks/useSenderImage";
import { useRef, useCallback, useEffect, useMemo, useState, useLayoutEffect, type ReactNode } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { AnimatePresence } from "framer-motion";
import { RefreshCw } from "lucide-react";
import { useMessage, usePrefetchMessage, useRefreshFolder } from "@/hooks/useMessages";
import { usePullToRefresh } from "@/hooks/usePullToRefresh";
import { useSnoozedFolder, useSnoozeTimes } from "@/hooks/useSnooze";
import { useMutedMessages } from "@/hooks/useMute";
import { useFollowUps } from "@/hooks/useFollowUps";
import { useOutboxList } from "@/hooks/useCompose";
import { createFadeSlideVariants, type MotionVariants } from "@/lib/motion/variants";
import type { AnimationMode } from "@/lib/motion/config";
import { ANIMATION_MODES } from "@/lib/motion/config";
import { messageSelectionKey } from "@/lib/messageSelection";
import { useUiStore } from "@/stores/useUiStore";
import { useIsMobile } from "@/hooks/useIsMobile";
import { messageRowHeight } from "./MessageListItem";
import { newestFirst } from "./ConversationSubRow";
import type { MessageHeader, ThreadMessage } from "@/types/message";
import { useConversationThreads } from "@/hooks/useConversationThreads";
import { conversationRowKey, useConversationRowsStore, type ListRowRef } from "@/stores/useConversationRowsStore";
import { SnoozeSheet } from "./SnoozeSheet";
import { MessageRowMenu, threadMessageAsRow, type RowMenuTarget } from "./MessageRowMenu";
import type { MenuPoint } from "@/hooks/useRowMenuTrigger";
import { useRowSwipe } from "@/hooks/useSwipeActions";
import { formatFolderName, isDraftsFolder } from "./FolderTree";
import { useListScope, useListTitle } from "@/hooks/useFolderSources";
import { QuickFilterChips } from "@/components/mail/QuickFilterChips";
import { AssignedFilterChips, AssignPickerHost, SharedRowsProvider } from "@/components/mail/SharedConversation";
import { InboxTabs } from "@/components/mail/InboxTabs";
import { SelectAllMatchingBanner } from "./SelectAllMatchingBanner";
import { SelectHint } from "./SelectHint";
import { EmptyFolderButton, EmptyFolderDialog } from "./EmptyFolderDialog";
import { useFolders } from "@/hooks/useFolders";
import { outgoingFolders } from "@/lib/outgoingFolders";
import { mixesAccounts, useMailSourcesState } from "@/hooks/useMailSources";
import { emptiableKind } from "@/lib/swipe";
import { cn } from "@/lib/utils";
import { useFirstRowCursor } from "@/hooks/useFirstRowCursor";
import { afterPaint } from "@/lib/afterPaint";
import { useTranslations } from "@/lib/i18n";
import { useMessageListData } from "./useMessageListData";
import { useListSelection } from "./useListSelection";
import { ListEmptyState, ListErrorState, MessageListHeader, SkeletonRows } from "./MessageListParts";
import { MessageListRow, type DisplayRow, type RowContext } from "./MessageListRow";
import { sectionRowHeight } from "./InboxSectionRows";

/** Faster than this (about 50 rows a second) the list looks up no sender images. */
const FAST_SCROLL_PX_PER_MS = 3;

/** At most this many pages are loaded to find the open message's row (50 rows each). */
const SEEK_PAGES = 20;

/** Pre-computed fade-slide variants keyed by animation mode — avoids per-render allocation. */
const ROW_MOTION_VARIANTS_BY_MODE: Record<AnimationMode, MotionVariants> = Object.fromEntries(
  ANIMATION_MODES.map((mode) => [mode, createFadeSlideVariants(mode, "y")]),
) as Record<AnimationMode, MotionVariants>;

/** No rows for the shared mailbox's chips (a tag's list). */
const NO_ROWS: readonly { thread_key?: string }[] = [];

export function MessageList({ banner }: { banner?: ReactNode } = {}) {
  const t = useTranslations("mailList");
  const activeFolder = useUiStore((s) => s.activeFolder);
  const activeYear = useUiStore((s) => s.activeYear);
  const activeSource = useUiStore((s) => s.activeSource);
  const listFilters = useUiStore((s) => s.listFilters);
  const listAssigned = useUiStore((s) => s.listAssigned);
  const scope = useListScope();
  const listTitle = useListTitle();
  const snoozedFolder = useSnoozedFolder();
  const snoozeTimes = useSnoozeTimes();
  const mutedMessages = useMutedMessages();
  const followUps = useFollowUps();
  // Drafts scheduled with "Send later": shown as scheduled and not opened for
  // editing, so the message can't be sent a second time from Drafts.
  const { data: outboxData } = useOutboxList();
  const inDrafts = isDraftsFolder(activeFolder);
  // The trash and the spam folder can be emptied in one go. The count is the
  // whole folder's, from the folder list: emptying takes all of it.
  const { data: foldersData } = useFolders();
  const outgoing = useMemo(() => outgoingFolders(foldersData?.folders ?? []), [foldersData]);
  const activeFolderEntry = foldersData?.folders.find((f) => f.name === activeFolder);
  const emptyKind = activeFolderEntry ? emptiableKind(activeFolderEntry) : null;
  const folderTotal = activeFolderEntry?.total_count ?? 0;
  const [emptyOpen, setEmptyOpen] = useState(false);
  const scheduledDrafts = useMemo(() => {
    const out = new Map<number, Date>();
    if (!inDrafts) return out;
    for (const e of outboxData?.entries ?? []) {
      if (e.scheduled && e.state !== "failed" && e.draft_uid != null) out.set(e.draft_uid, new Date(e.send_after));
    }
    return out;
  }, [inDrafts, outboxData]);
  const activeTagId = useUiStore((s) => s.activeTagId);
  const density = useUiStore((s) => s.density);
  const selectedMessageUid = useUiStore((s) => s.selectedMessageUid);
  const listCursorUid = useUiStore((s) => s.listCursorUid);
  const selectedMessageUids = useUiStore((s) => s.selectedMessageUids);
  const bulkSelectMode = useUiStore((s) => s.bulkSelectMode);
  // On a phone selection mode lasts while something is selected (the top bar is the selection bar).
  const phoneSelecting = selectedMessageUids.length > 0;
  const keyboardNav = useUiStore((s) => s.keyboardNav);
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const shouldAnimateRows = effectiveAnimationMode !== "off";

  const {
    isTagView,
    activeTagName,
    messages,
    sections,
    hasData,
    isLoading,
    isFetching,
    isError,
    refetch,
    fetchNextPage,
    hasNextPage,
    isFetchingNextPage,
    canFetchNextPage,
    totalCount,
    isSyncing,
    showingPrevious,
    firstRowReady,
  } = useMessageListData();

  // Account colour dots only where the rows come from more than one account.
  const mailSources = useMailSourcesState();
  const accountDots = useMemo(() => mixesAccounts(messages, mailSources), [messages, mailSources]);

  // Opening a folder shows its newest message, like a desktop client. Only once per
  // folder visit (closing the message keeps the pane empty), not on phones (it would
  // leave the list), and not in Drafts (a draft opens in the composer). The message
  // stays unread until the user picks it.
  const isMobile = useIsMobile();
  // Messages are selected on a phone: a tap on a row selects instead of opening (issue #166).
  const isMobileRef = useRef(isMobile);
  useEffect(() => {
    isMobileRef.current = isMobile;
  });
  const isPhoneSelecting = useCallback(
    () => isMobileRef.current && useUiStore.getState().selectedMessageUids.length > 0,
    [],
  );
  const listAvatarsPhone = useUiStore((s) => s.listAvatarsPhone);
  const listAvatarsWide = useUiStore((s) => s.listAvatarsWide);
  const showAvatars = showListAvatars({ list_avatars_phone: listAvatarsPhone, list_avatars_wide: listAvatarsWide }, isMobile);
  const autoOpenMessage = useUiStore((s) => s.autoOpenMessage);
  const autoOpenedFor = useRef<string | null>(null);
  // While a new folder (or year, account, filter) loads, the list still shows the
  // previous one's rows (keepPreviousData): wait for the new rows, or the visit is
  // spent on a message of the folder left behind.
  const newestUid = showingPrevious ? undefined : messages[0]?.uid;
  const visit = `${activeFolder}\n${activeYear ?? ""}\n${activeSource ?? ""}\n${listFilters.join(",")}\n${scope.tab ?? ""}`;
  // The message opens after the list has painted (#282): opening it in the
  // same task drew the reading pane, the action bar and everything else that
  // follows the open message before the rows could show. Its request goes
  // at once, so the pane mostly opens with the message there. Until then the
  // list's cursor stays off its first row (useFirstRowCursor), as when the
  // message opened at once.
  const prefetchMessage = usePrefetchMessage();
  const pendingAutoOpen = useRef<(() => void) | null>(null);
  const latestVisit = useRef({ visit, newestUid });
  useEffect(() => {
    latestVisit.current = { visit, newestUid };
  });
  useEffect(() => {
    // useIsMobile is false during the first render, so read the layout directly.
    const phone = isMobile || isPhoneLayout();
    if (isTagView || phone || newestUid === undefined) return;
    if (autoOpenedFor.current === visit) return;
    autoOpenedFor.current = visit;
    // Not without a reading pane: the message would cover the list.
    // Nor over a message the user has open or just closed (the list comes back
    // at it after a search, not at the newest).
    const canOpen = () => {
      const { selectedMessageUid: current, listCursorUid: cursor, readingPane, bulkSelectMode: bulk } = useUiStore.getState();
      return current === null && cursor === null && readingPane !== "off" && !bulk;
    };
    if (!canOpen() || isDraftsFolder(activeFolder)) return;
    prefetchMessage(activeFolder, newestUid);
    pendingAutoOpen.current?.();
    pendingAutoOpen.current = afterPaint(() => {
      pendingAutoOpen.current = null;
      // Still this visit, and nothing picked meanwhile (a click, a key).
      const latest = latestVisit.current;
      if (latest.visit !== visit || latest.newestUid === undefined || isMobileRef.current || !canOpen()) return;
      autoOpenMessage(latest.newestUid);
    });
  }, [activeFolder, visit, newestUid, isTagView, isMobile, autoOpenMessage, prefetchMessage]);
  useEffect(() => () => pendingAutoOpen.current?.(), []);
  const autoOpenPending = useCallback(() => pendingAutoOpen.current !== null, []);

  // Otherwise the list's cursor starts on its first row (after the effect
  // above, which may have opened the newest message instead).
  const isOnScreen = useCallback(
    (uid: number) => messages.some((m) => m.uid === uid && m.folder_name === activeFolder),
    [messages, activeFolder],
  );
  useFirstRowCursor(messages[0], firstRowReady, isOnScreen, autoOpenPending);

  // A row's action menu (long press, right-click, Shift+F10, or a swipe set to Menu).
  const [rowMenu, setRowMenu] = useState<RowMenuTarget | null>(null);
  const closeRowMenu = useCallback(() => setRowMenu(null), []);
  const openRowMenu = useCallback((message: MessageHeader, at: MenuPoint, row: HTMLElement) => {
    setRowMenu({ message, single: false, at, returnFocus: row });
  }, []);
  // A line of an expanded conversation: the menu acts on that message alone.
  const openSubRowMenu = useCallback((m: ThreadMessage, at: MenuPoint, row: HTMLElement) => {
    setRowMenu({ message: threadMessageAsRow(m), single: true, at, returnFocus: row });
  }, []);
  const swipeMenu = useCallback((message: MessageHeader) => {
    setRowMenu({ message, single: false, at: { x: 0, y: 0 }, returnFocus: null });
  }, []);

  // Swipe actions on the rows, for a finger on any layout (Settings → Mobile; #174).
  const { swipe, snoozeTarget, closeSnooze, pickSnooze } = useRowSwipe(true, effectiveAnimationMode === "off", swipeMenu);

  const parentRef = useRef<HTMLDivElement>(null);
  const refreshFolder = useRefreshFolder();
  const refresh = () => (isTagView ? refetch() : refreshFolder(activeFolder));
  const { pull, refreshing, ready } = usePullToRefresh(
    parentRef,
    refresh,
    isMobile && !isLoading && !isError && messages.length > 0,
  );
  const rowHeight = messageRowHeight(density, isMobile);
  // An expanded conversation's messages are one line each.
  const subRowHeight = density === "compact" ? 28 : isMobile ? 52 : 36;
  // The row last scrolled into view, as "open|cursor" (see below).
  const scrolledToRef = useRef<string | null>(null);

  useEffect(() => () => setSenderImageLookupsPaused(false), []);

  // Another folder or tag starts at its newest message: the list element stays
  // mounted (the previous list is shown until the new one arrives), so it kept
  // the scroll position of the folder before.
  const listLocation = activeTagId ?? activeFolder;
  useLayoutEffect(() => {
    if (parentRef.current) parentRef.current.scrollTop = 0;
    // Back at the top, a message scrolled to before (opened again from the
    // thread view after a visit to another folder) is scrolled to again.
    scrolledToRef.current = null;
    // Conversations expanded by hand belong to the list they were expanded in.
    useConversationRowsStore.getState().resetExpanded();
  }, [listLocation, activeYear, activeSource, listFilters, scope.tab]);

  // Scroll the virtualizer to keep the open message (or the cursor's row once
  // it is closed) visible with a 3-row buffer so the user can preview upcoming
  // messages. Runs when either changes (keyboard nav, Escape), and when the list
  // mounts again after a search was cleared, not on every render. A row not
  // loaded yet (a search result further down the folder, a reply in Sent opened
  // from the thread view) is scrolled to when its page arrives; the pages up to
  // it are loaded below.
  const scrollTargetUid = selectedMessageUid ?? listCursorUid;
  const scrollKey = `${activeFolder}|${selectedMessageUid ?? ""}|${listCursorUid ?? ""}`;
  // The open message's details (the reading pane's query, so from its cache;
  // after Escape the message under the list's cursor, opened just before):
  // in conversation view the list has a row per conversation, the newest
  // message of it in this folder, so an older message of the conversation
  // (opened from the thread view) is shown by that row, expanded.
  const conversationView = useUiStore((s) => s.conversationView);
  // In conversation view the server counts a folder's conversations, not its
  // messages (a change of the setting resets the lists, so the count is never
  // the other kind). A tag's list has a row per message.
  const countsConversations = conversationView && !isTagView;
  const openDetailQuery = useMessage(isTagView ? "" : activeFolder, scrollTargetUid ?? 0);
  const openDetail =
    openDetailQuery.data && openDetailQuery.data.uid === scrollTargetUid && openDetailQuery.data.folder_name === activeFolder
      ? openDetailQuery.data
      : null;
  const exactIdx = useMemo(
    () => (scrollTargetUid == null ? -1 : messages.findIndex((m) => m.uid === scrollTargetUid && m.folder_name === activeFolder)),
    [messages, scrollTargetUid, activeFolder],
  );
  // The open message's own row can still turn up in a later page: the list is
  // newest first, so not once the loaded rows are older than the message.
  // The list goes by arrival; the reader's `date` is when it was sent, and
  // `received` is there only when the two are over half an hour apart (#163).
  const lastLoadedDate = messages[messages.length - 1]?.date;
  const targetDate = openDetail?.received ? Date.parse(openDetail.received) : Date.parse(openDetail?.date ?? "") - 30 * 60 * 1000;
  const lastDate = Date.parse(lastLoadedDate ?? "");
  const pastTarget = !Number.isNaN(targetDate) && !Number.isNaN(lastDate) && lastDate < targetDate;
  const ownRowMayFollow = showingPrevious || (hasNextPage && !pastTarget);
  const targetIdx = useMemo(() => {
    // The conversation's row stands for the message only when it has no row
    // of its own: one further down (a separate conversation in the list) is
    // looked for first, else the row already open would keep the highlight.
    if (exactIdx >= 0 || !conversationView || !openDetail) return exactIdx;
    const inThread = new Set(
      (openDetail.thread ?? []).filter((m) => m.folder_name === activeFolder).map((m) => m.uid),
    );
    const idx = messages.findIndex((m) => m.folder_name === activeFolder && inThread.has(m.uid));
    if (idx < 0) return -1;
    // A row that holds all of the conversation's messages here holds this one;
    // otherwise only once its own row can no longer follow.
    return messages[idx].thread_count >= inThread.size || !ownRowMayFollow ? idx : -1;
  }, [exactIdx, messages, activeFolder, conversationView, openDetail, ownRowMayFollow]);

  // ----- Expanded conversations (conversation view, not in a tag's list) -----
  // The rules are in useConversationRowsStore: expanded by hand with a row's
  // count badge, or by itself for the open message's conversation when its
  // row stands for it (no row of its own: an older message opened from the
  // thread view). That one collapses again when another conversation is
  // opened, as it follows the open message.
  const canExpand = conversationView && !isTagView;
  const expandedByHand = useConversationRowsStore((s) => s.expanded);
  const folded = useConversationRowsStore((s) => s.folded);
  const openKey = scrollTargetUid == null ? null : conversationRowKey(activeFolder, scrollTargetUid);
  const standingRow = canExpand && exactIdx < 0 && targetIdx >= 0 ? messages[targetIdx] : null;
  const standingKey = standingRow ? conversationRowKey(standingRow.folder_name, standingRow.uid) : null;
  const autoExpandedKey =
    standingKey && !(folded && folded.row === standingKey && folded.open === openKey) ? standingKey : null;
  const expandedRows = useMemo(() => {
    if (!canExpand) return [];
    const keys = new Set(expandedByHand);
    if (autoExpandedKey) keys.add(autoExpandedKey);
    return messages.filter((m) => keys.has(conversationRowKey(m.folder_name, m.uid)));
  }, [canExpand, expandedByHand, autoExpandedKey, messages]);
  const threads = useConversationThreads(expandedRows);

  // The list's lines: the rows, each expanded conversation's messages under
  // it; with inbox sections each section's head, then its rows (none while
  // folded), then "Show more" while it has more on the server.
  const rows = useMemo<DisplayRow[]>(() => {
    const expandedKeys = new Set(expandedRows.map((m) => conversationRowKey(m.folder_name, m.uid)));
    const out: DisplayRow[] = [];
    const push = (message: MessageHeader) => {
      const key = messageSelectionKey(message, isTagView);
      const rowKey = conversationRowKey(message.folder_name, message.uid);
      const expanded = expandedKeys.has(rowKey);
      out.push({ kind: "message", key, message, expanded });
      if (!expanded) return;
      // The open message's thread is there at once (the reading pane's);
      // another conversation's is loaded.
      const ownsOpen =
        openDetail?.thread?.some((m) => m.folder_name === message.folder_name && m.uid === message.uid) ?? false;
      const thread = threads.get(rowKey) ?? (ownsOpen ? openDetail?.thread : undefined);
      if (!thread) {
        out.push({ kind: "loading", key: `loading:${key}`, parent: message });
        return;
      }
      for (const m of newestFirst(thread)) {
        out.push({ kind: "sub", key: `sub:${key}:${m.folder_name}:${m.uid}`, parent: message, message: m });
      }
    };
    if (!sections) {
      messages.forEach(push);
      return out;
    }
    for (const section of sections) {
      out.push({ kind: "section", key: `section:${section.key}`, section });
      if (section.collapsed) continue;
      section.messages.forEach(push);
      if (section.hasNextPage) out.push({ kind: "more", key: `more:${section.key}`, section });
      else if (section.messages.length === 0 && !section.isPending) out.push({ kind: "empty", key: `empty:${section.key}`, section });
    }
    return out;
  }, [messages, sections, expandedRows, threads, openDetail, isTagView]);

  const sizeOf = useCallback(
    (row: DisplayRow | undefined) =>
      !row || row.kind === "message"
        ? messageRowHeight(density, isMobile)
        : row.kind === "section" || row.kind === "more" || row.kind === "empty"
          ? sectionRowHeight(isMobile)
          : subRowHeight,
    [density, isMobile, subRowHeight],
  );
  // Where each line starts (conversation sub-rows are shorter than message rows).
  const rowStarts = useMemo(() => {
    const starts: number[] = [];
    let top = 0;
    for (const row of rows) {
      starts.push(top);
      top += sizeOf(row);
    }
    return starts;
  }, [rows, sizeOf]);

  // The line shown as open (or under the cursor): the message's sub-row in
  // its expanded conversation, else its own row, else its conversation's.
  const highlightIdx = useMemo(() => {
    if (scrollTargetUid == null) return -1;
    const sub = rows.findIndex(
      (r) => r.kind === "sub" && r.message.folder_name === activeFolder && r.message.uid === scrollTargetUid,
    );
    if (sub >= 0) return sub;
    if (targetIdx < 0) return -1;
    const target = messages[targetIdx];
    return rows.findIndex((r) => r.kind === "message" && r.message === target);
  }, [rows, scrollTargetUid, activeFolder, targetIdx, messages]);
  const highlightIsSub = rows[highlightIdx]?.kind === "sub";

  // What j / k step through (useKeyboardShortcuts): the rows, an expanded
  // conversation's messages in this folder instead of its row (those in other
  // folders are a click away; stepping onto them would leave the folder).
  const setOrder = useConversationRowsStore((s) => s.setOrder);
  useEffect(() => {
    if (!canExpand || showingPrevious) {
      setOrder(null);
      return;
    }
    const order: ListRowRef[] = [];
    let at = -1;
    rows.forEach((row, i) => {
      if (row.kind !== "message" && row.kind !== "sub") return;
      if (row.kind === "message") {
        const subs = row.expanded
          ? rows.filter(
              (r): r is Extract<DisplayRow, { kind: "sub" }> =>
                r.kind === "sub" && r.parent === row.message && r.message.folder_name === activeFolder,
            )
          : [];
        const ownSub = subs.some((r) => r.message.uid === row.message.uid);
        if (subs.length > 0 && ownSub) return;
      } else if (row.message.folder_name !== activeFolder) {
        return;
      }
      if (i === highlightIdx) at = order.length;
      order.push({ folder: row.message.folder_name, uid: row.message.uid, ...(row.kind === "sub" ? { sub: true } : {}) });
    });
    // The line standing for the open message, when it is not in the order itself.
    if (at < 0 && highlightIdx >= 0) {
      const row = rows[highlightIdx];
      if (row.kind === "message") at = order.findIndex((r) => r.folder === row.message.folder_name && r.uid === row.message.uid);
    }
    setOrder(order, at);
  }, [rows, canExpand, showingPrevious, activeFolder, highlightIdx, setOrder]);
  useEffect(() => () => setOrder(null), [setOrder]);

  // Expand or collapse a conversation with its row's count badge. Reads the
  // state when called, so the memoized rows keep the same callback.
  const expansionRef = useRef({ autoExpandedKey, standingKey, openKey });
  useEffect(() => {
    expansionRef.current = { autoExpandedKey, standingKey, openKey };
  });
  const toggleConversation = useCallback((message: MessageHeader) => {
    const key = conversationRowKey(message.folder_name, message.uid);
    const { autoExpandedKey, standingKey, openKey } = expansionRef.current;
    const store = useConversationRowsStore.getState();
    const byHand = store.expanded.includes(key);
    if (byHand || key === autoExpandedKey) {
      if (byHand) store.toggleExpanded(key);
      // The open message's conversation stays collapsed while it is open.
      if (key === standingKey && openKey) store.setFolded({ row: key, open: openKey });
      return;
    }
    if (store.folded?.row === key) store.setFolded(null);
    store.toggleExpanded(key);
  }, []);

  // A message of an expanded conversation: opened in its own folder (a reply
  // in Sent switches the list to Sent), as the thread view does.
  const showingPreviousRef = useRef(showingPrevious);
  useEffect(() => {
    showingPreviousRef.current = showingPrevious;
  });
  const openSubRow = useCallback((m: ThreadMessage) => {
    if (showingPreviousRef.current) return;
    const ui = useUiStore.getState();
    // While selecting on a phone a tap selects; a conversation's lines are not
    // selectable on their own, so the tap does nothing (issue #166).
    if (isPhoneSelecting()) return;
    if (m.folder_name !== ui.activeFolder) ui.setActiveFolder(m.folder_name);
    ui.selectMessage(m.uid);
  }, [isPhoneSelecting]);

  // Refresh the virtualizer's estimates when the rows or their layout change.
  // eslint-disable-next-line react-hooks/exhaustive-deps -- Changing sizeOf invalidates the virtualizer's size estimates.
  const rowKeyAt = useCallback((i: number) => String(rows[i]?.key ?? i), [rows, sizeOf]);
  const lastScrollRef = useRef<{ offset: number; at: number } | null>(null);
  // eslint-disable-next-line react-hooks/incompatible-library -- useVirtualizer is designed for this usage
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: (i) => sizeOf(rows[i]),
    getItemKey: rowKeyAt,
    overscan: 10,
    // A fast scroll (wheel flicks, the scrollbar dragged) looks up no sender
    // images for the rows flying past; the rows shown when it settles are.
    onChange: (instance) => {
      const offset = instance.scrollOffset ?? 0;
      const at = performance.now();
      const last = lastScrollRef.current;
      if (!instance.isScrolling) {
        lastScrollRef.current = null;
        setSenderImageLookupsPaused(false);
        return;
      }
      lastScrollRef.current = { offset, at };
      if (last && at > last.at && Math.abs(offset - last.offset) / (at - last.at) > FAST_SCROLL_PX_PER_MS) {
        setSenderImageLookupsPaused(true);
      }
    },
  });

  // Scroll the open line into view (see above). Once more when it turns into
  // a sub-row (the conversation's messages arrived after its row was shown).
  useEffect(() => {
    const key = `${scrollKey}|${highlightIsSub ? "sub" : "row"}`;
    if (scrollTargetUid == null || key === scrolledToRef.current) return;

    const idx = highlightIdx;
    if (idx < 0) return;

    const scrollEl = parentRef.current;
    if (!scrollEl) return;
    scrolledToRef.current = key;

    const itemTop = rowStarts[idx];
    const itemBottom = itemTop + sizeOf(rows[idx]);
    const viewTop = scrollEl.scrollTop;
    const viewBottom = viewTop + scrollEl.clientHeight;
    const buffer = rowHeight * 3;

    if (itemTop < viewTop + buffer) {
      scrollEl.scrollTop = Math.max(0, itemTop - buffer);
    } else if (itemBottom > viewBottom - buffer) {
      scrollEl.scrollTop = itemBottom - scrollEl.clientHeight + buffer;
    }
  }, [scrollTargetUid, scrollKey, highlightIdx, highlightIsSub, rowStarts, rows, sizeOf, rowHeight]);

  // The open message is not among the loaded rows (it is older than the first
  // page: a reply in Sent opened from the thread view, a search result): load
  // the next pages until its row is there. Not past the message's date (the
  // list is newest first, so it is not in this list), and not more than
  // SEEK_PAGES pages for one message.
  const seekRef = useRef<{ key: string; pages: number } | null>(null);
  useEffect(() => {
    if (scrollTargetUid == null || isTagView || showingPrevious || targetIdx >= 0 || pastTarget) return;
    if (!canFetchNextPage || scrolledToRef.current?.startsWith(`${scrollKey}|`)) return;
    // Its date tells where to stop.
    if (openDetailQuery.isLoading) return;
    if (seekRef.current?.key !== scrollKey) seekRef.current = { key: scrollKey, pages: 0 };
    if (seekRef.current.pages >= SEEK_PAGES) return;
    seekRef.current.pages += 1;
    void fetchNextPage();
  }, [
    scrollTargetUid,
    scrollKey,
    targetIdx,
    pastTarget,
    lastLoadedDate, // a page arrived: look on
    isTagView,
    showingPrevious,
    canFetchNextPage,
    openDetailQuery.isLoading,
    fetchNextPage,
  ]);

  // Fetch next page when scrolling near the bottom.
  const virtualItems = virtualizer.getVirtualItems();
  const rowMotionVariants = ROW_MOTION_VARIANTS_BY_MODE[effectiveAnimationMode];
  const prevVisibleUidsRef = useRef<Set<DisplayRow["key"]>>(new Set());

  const changedVisibleDelays = new Map<DisplayRow["key"], number>();
  if (shouldAnimateRows) {
    const previous = prevVisibleUidsRef.current;
    let changedVisibleIndex = 0;
    for (const item of virtualItems) {
      const row = rows[item.index];
      if (!row) continue;
      const key = row.key;
      if (!previous.has(key)) {
        const boundedIndex = Math.min(changedVisibleIndex, 6);
        changedVisibleDelays.set(key, boundedIndex * 0.03);
        changedVisibleIndex += 1;
      }
    }
  }

  useEffect(() => {
    const nextVisible = new Set<DisplayRow["key"]>();
    for (const item of virtualItems) {
      const row = rows[item.index];
      if (row) nextVisible.add(row.key);
    }
    prevVisibleUidsRef.current = nextVisible;
  }, [rows, virtualItems]);

  const lastItem = virtualItems[virtualItems.length - 1];
  const lastItemIndex = lastItem?.index;

  useEffect(() => {
    if (lastItemIndex == null) return;
    if (lastItemIndex >= rows.length - 10 && canFetchNextPage) {
      fetchNextPage();
    }
  }, [lastItemIndex, rows.length, canFetchNextPage, fetchNextPage]);

  // Inbox sections: the last section unfolded loads on as it is scrolled to
  // its end, as the one list does; an earlier one on its "Show more", so the
  // sections after it stay in reach.
  const openSections = sections?.filter((s) => !s.collapsed) ?? [];
  const lastOpenSection = openSections[openSections.length - 1];
  const lastMoreShown = lastOpenSection?.hasNextPage === true && virtualItems.some((item) => rows[item.index]?.key === `more:${lastOpenSection.key}`);
  useEffect(() => {
    if (lastMoreShown && lastOpenSection?.canFetchNextPage) void lastOpenSection.fetchNextPage();
  }, [lastMoreShown, lastOpenSection]);

  const { handleBulkToggle, selectRow, holdRow, rowClick, allSelected, someSelected, toggleSelectAll } = useListSelection({
    messages,
    isTagView,
    showingPrevious,
    activeFolder,
    scheduledDrafts,
    isMobile,
    isPhoneSelecting,
  });
  // Wider layouts: the header row turns into the selection bar in place (phones
  // use the top app bar), so nothing below it moves.
  const desktopSelecting = !isMobile && selectedMessageUids.length > 0;

  const longPress = useUiStore((s) => s.longPress);
  const rowContext: RowContext = {
    activeFolder,
    outgoing,
    outgoingList: !isTagView && outgoing.has(activeFolder),
    density,
    isMobile,
    keyboardNav,
    effectiveAnimationMode,
    rowMotionVariants,
    showingPrevious,
    snoozedFolder,
    snoozeTimes,
    mutedMessages,
    followUps,
    scheduledDrafts,
    bulkSelectMode: isMobile ? phoneSelecting : bulkSelectMode,
    selectedMessageUids,
    swipe,
    showAvatars,
    accountDots,
    canExpand,
    countsConversations,
    holdToSelect: longPress === "select",
    rowClick,
    onBulkToggle: handleBulkToggle,
    onToggleExpand: toggleConversation,
    onOpenMenu: openRowMenu,
    onHold: holdRow,
    onOpenSub: openSubRow,
    onOpenSubMenu: openSubRowMenu,
  };

  const filtered = listFilters.length > 0 || listAssigned !== null;
  // With inbox sections the list shows while any section has mail (a folded
  // one only its head); with none at all, as an empty folder.
  const hasRows = sections ? totalCount > 0 || messages.length > 0 : messages.length > 0;

  return (
    <SharedRowsProvider folder={activeFolder} rows={isTagView ? NO_ROWS : messages}>
    <div className="flex h-full flex-col">
      <MessageListHeader
        selecting={desktopSelecting}
        showSelectAll={!isLoading && !isError}
        allSelected={allSelected}
        someSelected={someSelected}
        empty={messages.length === 0}
        selectAllDisabled={showingPrevious}
        onToggleSelectAll={toggleSelectAll}
        title={isTagView ? t("tagTitle", { name: activeTagName ?? "…" }) : listTitle}
        countLabel={
          isLoading && !hasData
            ? "…"
            : t(countsConversations ? "conversationCount" : "messageCount", { count: totalCount })
        }
        isFetching={isFetching}
        isSyncing={isSyncing}
        onRefresh={refresh}
      />

      {/* Warnings from the page above the rows, e.g. a connected account whose sign-in failed (#145) */}
      {banner}

      {/* "Select all N matching" once the loaded rows are all selected (not on a
          tag's list, nor across inbox sections: the server acts on one list) */}
      {!isTagView && !sections && !showingPrevious && (
        <SelectAllMatchingBanner
          loaded={messages.length}
          allLoadedSelected={allSelected}
          more={!!hasNextPage || totalCount > messages.length}
        />
      )}

      {/* Inbox tabs (split inbox; not on a tag's list) */}
      {!isTagView && <InboxTabs />}

      {/* Quick filters (not on a tag's list) */}
      {!isTagView && (
        <QuickFilterChips
          trailing={
            // Not while a year, an account or a quick filter narrows the list:
            // the button would empty more than is shown (the folder's menu still can).
            emptyKind && folderTotal > 0 && activeYear === null && activeSource === null && listFilters.length === 0 ? (
              <EmptyFolderButton folder={activeFolder} kind={emptyKind} onOpen={() => setEmptyOpen(true)} />
            ) : undefined
          }
        />
      )}

      {/* A shared mailbox's Assigned to me / Unassigned (not on a tag's list) */}
      {!isTagView && <AssignedFilterChips folder={activeFolder} />}

      {/* Empty trash / spam: its button is at the end of the quick filter row */}
      {!isTagView && emptyKind && (
        <EmptyFolderDialog
          folder={activeFolder}
          label={formatFolderName(activeFolder)}
          total={folderTotal}
          open={emptyOpen}
          onOpenChange={setEmptyOpen}
        />
      )}

      {/* Phones, once: a tap on the circle selects (issue #166). Mounted on
          wider layouts too, where it draws nothing. */}
      <SelectHint show={showAvatars && !isLoading && !isError && messages.length > 0 && !showingPrevious} />

      {/* Non-blocking refetch indicator */}
      <div className="relative h-0">
        {isFetching && !isLoading && messages.length > 0 && (
          <div className="absolute inset-x-0 top-0 h-0.5 animate-pulse bg-primary/30" />
        )}
      </div>

      {/* Loading state (true initial load only) */}
      {isLoading && !hasData && (
        <SkeletonRows count={8} height={rowHeight} compact={density === "compact"} />
      )}

      {/* Error state */}
      {isError && <ListErrorState onRetry={() => refetch()} />}

      {/* Empty state */}
      {!isLoading && !isError && !hasRows && (
        <ListEmptyState isTagView={isTagView} filtered={filtered} inInbox={activeFolder === "INBOX"} />
      )}

      {/* Pull-to-refresh indicator (phones) */}
      {(pull > 0 || refreshing) && (
        <div className="flex shrink-0 items-end justify-center overflow-hidden" style={{ height: pull }}>
          <RefreshCw
            className={cn("mb-2 size-5 text-muted-foreground", (ready || refreshing) && "text-primary", refreshing && "animate-spin")}
            style={refreshing ? undefined : { transform: `rotate(${pull * 4}deg)` }}
          />
        </div>
      )}

      {/* Scrollable virtualized message list */}
      {!isLoading && !isError && hasRows && (
        <div
          ref={parentRef}
          className="flex-1 overflow-y-auto overscroll-y-contain"
          onMouseMove={keyboardNav ? () => useUiStore.getState().setKeyboardNav(false) : undefined}
        >
          <div
            style={{
              height: virtualizer.getTotalSize(),
              width: "100%",
              position: "relative",
            }}
          >
            <AnimatePresence initial={false}>
              {virtualItems.map((virtualRow) => {
                const row = rows[virtualRow.index];
                if (!row) return null;
                const highlighted = virtualRow.index === highlightIdx;
                return (
                  <MessageListRow
                    key={row.key}
                    row={row}
                    ctx={rowContext}
                    start={virtualRow.start}
                    size={virtualRow.size}
                    isOpen={highlighted && selectedMessageUid !== null}
                    isCursor={highlighted && selectedMessageUid === null && listCursorUid !== null}
                    changed={changedVisibleDelays.has(row.key)}
                    staggerDelay={changedVisibleDelays.get(row.key) ?? 0}
                  />
                );
              })}
            </AnimatePresence>
          </div>
          {snoozeTarget && (
            <SnoozeSheet subject={snoozeTarget.subject} onClose={closeSnooze} onPick={pickSnooze} />
          )}
          {rowMenu && (
            <MessageRowMenu
              key={`${rowMenu.message.folder_name}:${rowMenu.message.uid}:${rowMenu.single}`}
              target={rowMenu}
              sheet={isMobile}
              onClose={closeRowMenu}
              onSelect={selectRow}
            />
          )}
          {isFetchingNextPage && (
            <div className="flex items-center justify-center py-2">
              <span className="text-xs text-muted-foreground">{t("loadingMore")}</span>
            </div>
          )}
        </div>
      )}
      <AssignPickerHost />
    </div>
    </SharedRowsProvider>
  );
}
