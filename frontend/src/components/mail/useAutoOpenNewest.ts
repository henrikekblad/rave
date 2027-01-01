"use client";

import { useCallback, useEffect, useRef } from "react";
import { usePrefetchMessage } from "@/hooks/useMessages";
import { isPhoneLayout } from "@/lib/layout";
import { afterPaint } from "@/lib/afterPaint";
import { useUiStore } from "@/stores/useUiStore";
import { isDraftsFolder } from "./FolderTree";

/**
 * Opening a folder shows its newest message (`newestUid`), like a desktop
 * client. Only once per folder visit (`visit`: closing the message keeps the
 * pane empty), not on phones (it would leave the list), not in a tag's list,
 * and not in Drafts (a draft opens in the composer). The message stays unread
 * until the user picks it. `newestUid` is undefined while the list still
 * shows the previous one's rows (keepPreviousData): the visit would be spent
 * on a message of the folder left behind.
 *
 * The message opens after the list has painted (#282): opening it in the
 * same task drew the reading pane, the action bar and everything else that
 * follows the open message before the rows could show. Its request goes
 * at once, so the pane mostly opens with the message there. Until then the
 * list's cursor stays off its first row (useFirstRowCursor), as when the
 * message opened at once: the returned function says whether it is pending.
 */
export function useAutoOpenNewest(activeFolder: string, visit: string, newestUid: number | undefined, isTagView: boolean, isMobile: boolean): () => boolean {
  const autoOpenMessage = useUiStore((s) => s.autoOpenMessage);
  const autoOpenedFor = useRef<string | null>(null);
  const prefetchMessage = usePrefetchMessage();
  const pendingAutoOpen = useRef<(() => void) | null>(null);
  const latestVisit = useRef({ visit, newestUid, isMobile });
  useEffect(() => {
    latestVisit.current = { visit, newestUid, isMobile };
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
      if (latest.visit !== visit || latest.newestUid === undefined || latest.isMobile || !canOpen()) return;
      autoOpenMessage(latest.newestUid);
    });
  }, [activeFolder, visit, newestUid, isTagView, isMobile, autoOpenMessage, prefetchMessage]);
  useEffect(() => () => pendingAutoOpen.current?.(), []);
  return useCallback(() => pendingAutoOpen.current !== null, []);
}
