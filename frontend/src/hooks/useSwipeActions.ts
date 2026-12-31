"use client";

import { useCallback, useMemo, useState } from "react";
import { useReducedMotion } from "framer-motion";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { translate } from "@/lib/i18n";
import { ensureMessage, useDeleteMessage, useMoveMessage, useUpdateFlags } from "@/hooks/useMessages";
import { useUiStore } from "@/stores/useUiStore";
import { useFolders } from "@/hooks/useFolders";
import { useReportHam, useReportSpam } from "@/hooks/useSpamReport";
import { useSnoozedFolder } from "@/hooks/useSnooze";
import { useDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { useSnoozeWithUndo } from "@/components/mail/SnoozeMenu";
import { rememberUndo } from "@/lib/shortcuts/handlers";
import { formatFolderName } from "@/components/mail/FolderTree";
import { confirmDialog } from "@/components/shared/ConfirmDialog";
import {
  DEFAULT_SWIPE_LEFT,
  DEFAULT_SWIPE_RIGHT,
  findInbox,
  findSpecialFolder,
  parseSwipeAction,
  type RowSwipe,
  type SwipeAction,
  type SwipeFolders,
} from "@/lib/swipe";
import type { MessageDetail, MessageHeader } from "@/types/message";

/**
 * UIDs of the conversation a list row stands for, in the row's folder: the
 * row's own message first. Replies kept in other folders (Sent) stay put.
 */
export function conversationUids(row: MessageHeader, detail: MessageDetail | null | undefined): number[] {
  const uids = [row.uid];
  for (const m of detail?.thread ?? []) {
    if (m.folder_name === row.folder_name && !uids.includes(m.uid)) uids.push(m.uid);
  }
  return uids;
}

/** The unread messages of a row's conversation (the row's own message when the thread is unknown). */
export function unreadConversationUids(row: MessageHeader, detail: MessageDetail | null | undefined): number[] {
  const rowUnread = !row.flags.split(/[ ,]+/).includes("\\Seen");
  const out = rowUnread ? [row.uid] : [];
  for (const m of detail?.thread ?? []) {
    if (m.folder_name !== row.folder_name || out.includes(m.uid) || m.uid === row.uid) continue;
    if (!m.flags.split(/[ ,]+/).includes("\\Seen")) out.push(m.uid);
  }
  // The list says something is unread, but not what: at least the row itself.
  return out.length > 0 ? out : [row.uid];
}

/**
 * Performs a swipe action on a list row with the same mutations (optimistic
 * updates included) the action bars use. Archive, delete and spam act on the
 * row's whole conversation in its folder and offer Undo. Snooze is not here:
 * it needs a time, picked in a sheet, and then goes through useSnoozeWithUndo.
 */
export function useSwipeActions(): {
  folders: SwipeFolders;
  /**
   * The special folders for mail in `folder`: its own mailbox's (a shared
   * mailbox has its own Archive, Trash and Junk), whatever folder is open,
   * for lists over several folders (a search, All Sent).
   */
  foldersOf: (folder: string) => SwipeFolders;
  /**
   * Whether the folder list has loaded: before, every special folder reads
   * null, so "no trash" cannot be told from "not known yet".
   */
  loaded: boolean;
  run: (action: SwipeAction, row: MessageHeader) => Promise<void>;
  archiveOpen: (detail: MessageDetail, folder: string) => Promise<void>;
  /** Move the row's conversation (in its folder) to `toFolder`, with Undo. */
  moveTo: (row: MessageHeader, toFolder: string) => Promise<void>;
  /** Out of Spam into the inbox, telling the spam filter it is not spam. */
  notSpam: (row: MessageHeader) => Promise<void>;
} {
  const queryClient = useQueryClient();
  const { data: foldersData } = useFolders();
  const snoozed = useSnoozedFolder();
  const updateFlags = useUpdateFlags();
  const moveMessage = useMoveMessage();
  const deleteMessage = useDeleteMessage();
  const reportSpam = useReportSpam();
  const reportHam = useReportHam();

  // The open folder's (a shared mailbox has its own Archive, Trash and Junk).
  const activeFolder = useUiStore((s) => s.activeFolder);
  const foldersOf = useCallback(
    (from: string): SwipeFolders => {
      const list = foldersData?.folders ?? [];
      return {
        archive: findSpecialFolder(list, "archive", from),
        trash: findSpecialFolder(list, "trash", from),
        spam: findSpecialFolder(list, "spam", from),
        snoozed,
      };
    },
    [foldersData, snoozed],
  );
  const folders = useMemo<SwipeFolders>(() => foldersOf(activeFolder), [foldersOf, activeFolder]);

  const { mutate: setFlags } = updateFlags;
  const { mutateAsync: move } = moveMessage;
  const { mutate: remove } = deleteMessage;
  const { mutate: spam } = reportSpam;
  const { mutate: ham } = reportHam;

  const loadConversation = useCallback(
    async (row: MessageHeader): Promise<MessageDetail | null> => {
      if (row.thread_count <= 1) return null;
      try {
        return await ensureMessage(queryClient, row.folder_name, row.uid);
      } catch {
        return null;
      }
    },
    [queryClient],
  );

  /** Move these messages, then offer Undo (back with the new UIDs). */
  const moveUids = useCallback(
    async (from: string, uids: number[], toFolder: string, label: string, undoExtra?: (uid: number) => void) => {
      const results = await Promise.allSettled(uids.map((uid) => move({ fromFolder: from, toFolder, uid })));
      const failed = results.find((r): r is PromiseRejectedResult => r.status === "rejected");
      if (failed) {
        const reason = failed.reason instanceof Error ? failed.reason.message : String(failed.reason);
        toast.error(translate("mailList")("actionFailed", { error: reason }));
      }
      const newUids = results.flatMap((r) => (r.status === "fulfilled" && r.value?.new_uid ? [r.value.new_uid] : []));
      if (newUids.length === 0 && failed) return;
      const undo = () => {
        for (const uid of newUids) {
          undoExtra?.(uid);
          move({ fromFolder: toFolder, toFolder: from, uid }).catch((e: Error) =>
            toast.error(translate("mailList")("undoFailed", { error: e.message })),
          );
        }
      };
      if (newUids.length) rememberUndo(undo);
      toast(label, {
        duration: 5000,
        action: newUids.length ? { label: translate("common")("undo"), onClick: undo } : undefined,
      });
    },
    [move],
  );

  /** Move the conversation, then offer Undo (back with the new UIDs). */
  const moveConversation = useCallback(
    async (row: MessageHeader, toFolder: string, label: string, undoExtra?: (uid: number) => void) =>
      moveUids(row.folder_name, conversationUids(row, await loadConversation(row)), toFolder, label, undoExtra),
    [moveUids, loadConversation],
  );

  /**
   * Archive an open message's conversation (its messages in this folder), like
   * the archive swipe: into the server's archive folder, found by its special
   * use or a common name, not a fixed "Archive".
   */
  const archiveOpen = useCallback(
    async (detail: MessageDetail, folder: string) => {
      const archive = foldersOf(folder).archive;
      if (!archive) {
        toast.error(translate("mailList")("noArchiveFolder"));
        return;
      }
      const uids = conversationUids({ uid: detail.uid, folder_name: folder } as MessageHeader, detail);
      await moveUids(folder, uids, archive, translate("mailList")("archived"));
    },
    [foldersOf, moveUids],
  );

  const moveTo = useCallback(
    (row: MessageHeader, toFolder: string) =>
      moveConversation(row, toFolder, translate("rowMenu")("movedTo", { folder: formatFolderName(toFolder) })),
    [moveConversation],
  );

  // The inbox of the spam folder's mailbox (a shared mailbox has its own).
  const notSpam = useCallback(
    async (row: MessageHeader) => {
      // A shared mailbox's or a server-shared tree's (a Stalwart group's) own.
      const inbox = findInbox(foldersData?.folders ?? [], row.folder_name);
      if (!inbox) return;
      const uids = conversationUids(row, await loadConversation(row));
      for (const uid of uids) ham({ folder: row.folder_name, uid });
      // Undo tells the server it was spam after all.
      await moveConversation(row, inbox, translate("rowMenu")("movedTo", { folder: formatFolderName(inbox) }), (uid) =>
        spam({ folder: inbox, uid }),
      );
    },
    [foldersData, loadConversation, moveConversation, ham, spam],
  );

  const run = useCallback(
    async (action: SwipeAction, row: MessageHeader) => {
      const folder = row.folder_name;
      // The row's own mailbox's folders: in a list over several (All Sent)
      // the open folder may be another mailbox's.
      const targets = foldersOf(folder);
      switch (action) {
        case "read": {
          if (row.unread_count > 0) {
            for (const uid of unreadConversationUids(row, await loadConversation(row))) {
              setFlags({ folder, uid, flags: ["\\Seen"], add: true });
            }
          } else {
            setFlags({ folder, uid: row.uid, flags: ["\\Seen"], add: false });
          }
          return;
        }
        case "star": {
          const flagged = row.flags.split(/[ ,]+/).includes("\\Flagged");
          setFlags({ folder, uid: row.uid, flags: ["\\Flagged"], add: !flagged });
          return;
        }
        case "archive":
          if (targets.archive) await moveConversation(row, targets.archive, translate("mailList")("archived"));
          return;
        case "spam": {
          if (!targets.spam) return;
          const spamFolder = targets.spam;
          const uids = conversationUids(row, await loadConversation(row));
          for (const uid of uids) spam({ folder, uid });
          // Undo also tells the server it was not spam after all.
          await moveConversation(row, spamFolder, translate("mailList")("movedToSpam"), (uid) => ham({ folder: spamFolder, uid }));
          return;
        }
        case "delete": {
          // Before the folder list has loaded there is no telling whether a
          // trash exists: do nothing, as Delete in the toolbar does.
          if (foldersData === undefined) return;
          if (targets.trash && folder !== targets.trash) {
            await moveConversation(row, targets.trash, translate("mailList")("movedToTrash"));
            return;
          }
          // Already in Trash: gone for good, like the phone's delete button.
          // No trash (an account or shared mailbox without one, a Stalwart
          // group without Deleted Items, which takes it from every member):
          // asked first, as Delete in the toolbar does.
          const uids = conversationUids(row, await loadConversation(row));
          if (!targets.trash) {
            const ok = await confirmDialog({
              message: translate("bulk")("confirmDeleteForever", { count: uids.length }),
              confirmLabel: translate("bulk")("delete"),
              destructive: true,
            });
            if (!ok) return;
          }
          for (const uid of uids) {
            remove({ folder, uid }, { onError: (e) => toast.error(translate("mailList")("actionFailed", { error: e.message })) });
          }
          return;
        }
        default:
          return;
      }
    },
    [foldersOf, loadConversation, moveConversation, setFlags, spam, ham, remove],
  );

  return { folders, foldersOf, loaded: foldersData !== undefined, run, archiveOpen, moveTo, notSpam };
}

/**
 * Everything a message list needs for swiping its rows: the user's actions
 * (undefined when `enabled` is false) and the snooze sheet a snooze swipe
 * opens. Rows swipe on every layout, but only for a finger (#174). A swipe set
 * to "Menu" opens the row's action menu (`onMenu`).
 */
export function useRowSwipe(
  enabled: boolean,
  animationsOff: boolean,
  onMenu?: (message: MessageHeader) => void,
): {
  swipe: RowSwipe | undefined;
  snoozeTarget: MessageHeader | null;
  closeSnooze: () => void;
  pickSnooze: (at: Date) => void;
} {
  const { data: prefs } = useDisplayPreferences();
  const { folders, foldersOf, run } = useSwipeActions();
  const snoozeWithUndo = useSnoozeWithUndo();
  const prefersReducedMotion = useReducedMotion();
  const [snoozeTarget, setSnoozeTarget] = useState<MessageHeader | null>(null);

  const onAction = useCallback(
    (action: SwipeAction, message: MessageHeader) => {
      if (action === "snooze") {
        setSnoozeTarget(message);
        return;
      }
      if (action === "menu") {
        onMenu?.(message);
        return;
      }
      return run(action, message);
    },
    [run, onMenu],
  );

  const swipe = useMemo<RowSwipe | undefined>(
    () =>
      enabled
        ? {
            right: parseSwipeAction(prefs?.swipe_right, DEFAULT_SWIPE_RIGHT),
            left: parseSwipeAction(prefs?.swipe_left, DEFAULT_SWIPE_LEFT),
            folders,
            foldersOf,
            reducedMotion: !!prefersReducedMotion || animationsOff,
            onAction,
          }
        : undefined,
    [enabled, prefs?.swipe_right, prefs?.swipe_left, folders, foldersOf, prefersReducedMotion, animationsOff, onAction],
  );

  const closeSnooze = useCallback(() => setSnoozeTarget(null), []);
  const pickSnooze = useCallback(
    (at: Date) => {
      setSnoozeTarget(null);
      // The server snoozes the row's whole conversation in its folder.
      if (snoozeTarget) snoozeWithUndo(snoozeTarget.folder_name, [snoozeTarget.uid], at);
    },
    [snoozeTarget, snoozeWithUndo],
  );

  return { swipe, snoozeTarget, closeSnooze, pickSnooze };
}
