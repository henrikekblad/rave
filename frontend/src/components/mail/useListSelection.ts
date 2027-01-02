"use client";

import { useCallback, useEffect, useRef } from "react";
import { toast } from "sonner";
import { messageSelectionKey, type MessageSelectionKey } from "@/lib/messageSelection";
import { useUiStore } from "@/stores/useUiStore";
import { useOpenDraft } from "@/hooks/useOpenDraft";
import { useTranslations } from "@/lib/i18n";
import type { MessageHeader } from "@/types/message";

/**
 * Opening and selecting the list's rows: a click opens (Ctrl/⌘ toggles,
 * Shift selects a range), the row's checkbox or circle toggles, and the
 * header's checkbox selects every loaded row.
 */
export function useListSelection({
  messages,
  isTagView,
  showingPrevious,
  activeFolder,
  scheduledDrafts,
  isMobile,
  isPhoneSelecting,
}: {
  messages: MessageHeader[];
  isTagView: boolean;
  showingPrevious: boolean;
  activeFolder: string;
  scheduledDrafts: Map<number, Date>;
  isMobile: boolean;
  isPhoneSelecting: () => boolean;
}) {
  const t = useTranslations("mailList");
  const selectedMessageUid = useUiStore((s) => s.selectedMessageUid);
  const selectMessage = useUiStore((s) => s.selectMessage);
  const selectedMessageUids = useUiStore((s) => s.selectedMessageUids);
  const toggleBulkSelect = useUiStore((s) => s.toggleBulkSelect);
  const selectAllMessages = useUiStore((s) => s.selectAllMessages);
  const clearBulkSelection = useUiStore((s) => s.clearBulkSelection);
  // A draft opens in the composer (hooks/useOpenDraft.ts).
  const openDraftRow = useOpenDraft();

  // Anchor UID for shift-click range selection.
  const anchorUidRef = useRef<MessageSelectionKey | null>(null);

  const handleClick = useCallback(
    (message: MessageHeader, e: React.MouseEvent) => {
      if (showingPrevious) return;
      const key = messageSelectionKey(message, isTagView);
      const openKey = selectedMessageUid === null ? null : messageSelectionKey({ uid: selectedMessageUid, folder_name: activeFolder }, isTagView);
      const isMod = e.metaKey || e.ctrlKey;
      const isShift = e.shiftKey;

      if (isMod) {
        // Cmd/Ctrl+click: toggle this message in bulk selection.
        // If entering bulk mode while reading a message, include the read message too.
        if (selectedMessageUids.length === 0 && openKey != null && openKey !== key) {
          selectAllMessages([openKey, key]);
        } else {
          toggleBulkSelect(key);
        }
        anchorUidRef.current = key;
        return;
      }

      if (isShift && anchorUidRef.current != null) {
        // Shift+click: select range from anchor to clicked message.
        const uids = messages.map((m) => messageSelectionKey(m, isTagView));
        const anchorIdx = uids.indexOf(anchorUidRef.current);
        const clickedIdx = uids.indexOf(key);
        if (anchorIdx !== -1 && clickedIdx !== -1) {
          const start = Math.min(anchorIdx, clickedIdx);
          const end = Math.max(anchorIdx, clickedIdx);
          selectAllMessages(uids.slice(start, end + 1));
        }
        return;
      }

      // Plain click: open the message. A selection stays (and selection mode with it),
      // so one can read a selected message to check it and go back to the list.
      if (isTagView) selectMessage(message.uid, message.folder_name);
      else selectMessage(message.uid);
      anchorUidRef.current = key;
    },
    [selectMessage, toggleBulkSelect, selectAllMessages, messages, selectedMessageUid, selectedMessageUids, activeFolder, isTagView, showingPrevious],
  );

  // The row's checkbox or circle: toggles it, or with Shift adds the range from
  // the last toggled (or clicked) row. Reads the list and the selection when
  // called, so the memoized rows keep the same callback.
  const messagesRef = useRef(messages);
  useEffect(() => {
    messagesRef.current = messages;
  });
  const handleBulkToggle = useCallback(
    (message: MessageHeader, shift: boolean) => {
      if (showingPrevious) return;
      const key = messageSelectionKey(message, isTagView);
      const anchor = anchorUidRef.current;
      anchorUidRef.current = key;
      if (shift && anchor != null && anchor !== key) {
        const uids = messagesRef.current.map((m) => messageSelectionKey(m, isTagView));
        const a = uids.indexOf(anchor);
        const b = uids.indexOf(key);
        if (a !== -1 && b !== -1) {
          const range = uids.slice(Math.min(a, b), Math.max(a, b) + 1);
          const current = useUiStore.getState().selectedMessageUids;
          selectAllMessages([...current, ...range.filter((u) => !current.includes(u))]);
          return;
        }
      }
      toggleBulkSelect(key);
    },
    [selectAllMessages, toggleBulkSelect, showingPrevious, isTagView],
  );

  // The row menu's Select: selection mode with this row selected (as in Gmail).
  const selectRow = useCallback(
    (message: MessageHeader) => {
      const key = messageSelectionKey(message, isTagView);
      if (!useUiStore.getState().selectedMessageUids.includes(key)) handleBulkToggle(message, false);
    },
    [handleBulkToggle, isTagView],
  );

  // Press and hold set to Select (issue #166): a long press starts the
  // selection with the row, and during one toggles it, as a tap does then.
  const holdRow = useCallback((message: MessageHeader) => handleBulkToggle(message, false), [handleBulkToggle]);

  // A row's click: one function per message for as long as the list is shown,
  // so the memoized rows are not all drawn again on every scroll step.
  const openRow = (message: MessageHeader, e: React.MouseEvent) => {
    if (showingPrevious) return;
    // While messages are selected on a phone, a tap adds the row to the
    // selection or takes it out (as in Gmail) instead of opening it; wider
    // layouts keep click = open, with Ctrl/⌘-click to toggle (issue #166).
    if (isPhoneSelecting()) {
      handleBulkToggle(message, false);
      return;
    }
    const isDraftMessage = message.flags.includes("\\Draft");
    const scheduledFor = message.folder_name === activeFolder ? scheduledDrafts.get(message.uid) : undefined;
    if (isDraftMessage && scheduledFor) {
      toast.info(t("scheduledInOutbox"));
      if (isMobile) useUiStore.getState().setMobilePanelView("sidebar");
      useUiStore.getState().setOutboxOpen(true);
    } else if (isDraftMessage) {
      openDraftRow(message.folder_name, message.uid);
    } else {
      handleClick(message, e);
    }
  };
  const openRowRef = useRef(openRow);
  useEffect(() => {
    openRowRef.current = openRow;
  });
  // One handler per message, kept in a ref: the list's memoized rows see the same
  // function as long as the message object is the same.
  const rowClicks = useRef(new WeakMap<MessageHeader, (e: React.MouseEvent) => void>());
  const rowClick = useCallback((message: MessageHeader) => {
    let click = rowClicks.current.get(message);
    if (!click) {
      click = (e: React.MouseEvent) => openRowRef.current(message, e);
      rowClicks.current.set(message, click);
    }
    return click;
  }, []);

  const allUids = messages.map((m) => messageSelectionKey(m, isTagView));
  const allSelected =
    allUids.length > 0 && allUids.every((key) => selectedMessageUids.includes(key));
  const someSelected = selectedMessageUids.length > 0 && !allSelected;

  const toggleSelectAll = useCallback(() => {
    if (allSelected) {
      clearBulkSelection();
    } else {
      selectAllMessages(allUids);
    }
  }, [allSelected, allUids, clearBulkSelection, selectAllMessages]);

  return { handleBulkToggle, selectRow, holdRow, rowClick, allSelected, someSelected, toggleSelectAll };
}
