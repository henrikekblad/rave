"use client";

import { useCallback, useState, type ReactNode } from "react";
import { toast } from "sonner";
import { useOutboxList } from "@/hooks/useCompose";
import { useOpenDraft } from "@/hooks/useOpenDraft";
import { useRowSwipe } from "@/hooks/useSwipeActions";
import type { MenuPoint } from "@/hooks/useRowMenuTrigger";
import { useIsMobile } from "@/hooks/useIsMobile";
import { useTranslations } from "@/lib/i18n";
import type { RowSwipe } from "@/lib/swipe";
import { useUiStore } from "@/stores/useUiStore";
import type { Folder } from "@/types/folder";
import type { MessageHeader } from "@/types/message";
import { isDraftsFolder } from "./folderTreeModel";
import { MessageRowMenu, type RowMenuTarget } from "./MessageRowMenu";
import { SnoozeSheet } from "./SnoozeSheet";

/** A row of a list over several folders: its folder, UID and flags. */
interface ViewRow {
  folder_name: string;
  uid: number;
  flags: string;
}

/**
 * What a list over several folders (a search shown as a view: Starred, All
 * Sent, All Drafts) needs for its rows to act as a folder's do, each on the
 * message in its own folder and mailbox: a draft opens in the composer (one
 * waiting with Send later shows the outbox), and a view's rows get the row
 * menu and the swipes (`overlays` renders the menu and the snooze sheet).
 */
export function useViewRowActions({
  listRows,
  folders,
  onOpen,
  onSelect,
}: {
  /** The rows are the message list's (a view), not search hits. */
  listRows: boolean;
  folders: readonly Folder[] | undefined;
  /** Before a draft opens (the search is remembered). */
  onOpen: () => void;
  /** The menu's Select: selection mode with this row selected. */
  onSelect: (message: MessageHeader) => void;
}): {
  /** Opens the row in the composer when it is a draft in a Drafts folder; false when it is not one. */
  openAsDraft: (row: ViewRow) => boolean;
  swipe: RowSwipe | undefined;
  openRowMenu: (message: MessageHeader, at: MenuPoint, row: HTMLElement) => void;
  overlays: ReactNode;
} {
  const tm = useTranslations("mailList");
  const isMobile = useIsMobile();
  const openDraft = useOpenDraft();
  const { data: outboxData } = useOutboxList();
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);

  const openAsDraft = useCallback(
    (row: ViewRow): boolean => {
      if (!row.flags.includes("\\Draft")) return false;
      const sharedDrafts = folders?.find((f) => f.name === row.folder_name)?.shared?.kind === "drafts";
      if (!isDraftsFolder(row.folder_name) && !sharedDrafts) return false;
      // The outbox holds the user's own drafts scheduled with Send later.
      const scheduled =
        !sharedDrafts && (outboxData?.entries ?? []).some((e) => e.scheduled && e.state !== "failed" && e.draft_uid === row.uid);
      onOpen();
      if (scheduled) {
        toast.info(tm("scheduledInOutbox"));
        if (isMobile) useUiStore.getState().setMobilePanelView("sidebar");
        useUiStore.getState().setOutboxOpen(true);
      } else {
        openDraft(row.folder_name, row.uid);
      }
      return true;
    },
    [folders, outboxData, openDraft, onOpen, tm, isMobile],
  );

  // The row menu (long press, right-click, Shift+F10, a swipe set to Menu):
  // a row here is one message (search hits are messages, not conversations).
  const [rowMenu, setRowMenu] = useState<RowMenuTarget | null>(null);
  const closeRowMenu = useCallback(() => setRowMenu(null), []);
  const openRowMenu = useCallback((message: MessageHeader, at: MenuPoint, row: HTMLElement) => {
    setRowMenu({ message, single: true, at, returnFocus: row });
  }, []);
  const swipeMenu = useCallback((message: MessageHeader) => {
    setRowMenu({ message, single: true, at: { x: 0, y: 0 }, returnFocus: null });
  }, []);
  const { swipe, snoozeTarget, closeSnooze, pickSnooze } = useRowSwipe(listRows, effectiveAnimationMode === "off", swipeMenu);

  const overlays = (
    <>
      {snoozeTarget && <SnoozeSheet subject={snoozeTarget.subject} onClose={closeSnooze} onPick={pickSnooze} />}
      {rowMenu && (
        <MessageRowMenu
          key={`${rowMenu.message.folder_name}:${rowMenu.message.uid}`}
          target={rowMenu}
          sheet={isMobile}
          onClose={closeRowMenu}
          onSelect={onSelect}
        />
      )}
    </>
  );
  return { openAsDraft, swipe, openRowMenu, overlays };
}
