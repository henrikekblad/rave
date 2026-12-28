"use client";

import { useCallback, useState } from "react";
import { messageSelectionKey, selectedMessageRef, selectsAcrossFolders, selectsAllMatching } from "@/lib/messageSelection";
import { toast } from "sonner";
import { useUiStore } from "@/stores/useUiStore";
import {
  useBulkUpdateFlags,
  useBulkMoveMessages,
  useBulkDeleteMessages,
} from "@/hooks/useMessages";
import { useFolders } from "@/hooks/useFolders";
import { useTags, useBulkAddTag, useBulkRemoveTag } from "@/hooks/useTags";
import { useReportHam, useReportSpam } from "@/hooks/useSpamReport";
import { useCurrentMatchingSet, useMatchingCount, useStartBulkJob, type StartBulkJob } from "@/hooks/useBulkJobs";
import { ApiRequestError, errorMessage } from "@/lib/apiErrors";
import { apiPost } from "@/lib/api";
import type { ConversationUidsResponse } from "@/types/generated/ConversationUidsResponse";
import { useSnoozedFolder } from "@/hooks/useSnooze";
import { useSnoozeWithUndo, useUnsnoozeNow } from "./SnoozeMenu";
import { mutedKey, useMutedMessages, useMuteWithUndo, useUnmuteNow } from "@/hooks/useMute";
import { translate, useTranslations } from "@/lib/i18n";
import { isCursorSelection, isSingleMessageSelection, rememberUndo, takeImplicitSelection, useShortcutHandlers } from "@/lib/shortcuts/handlers";
import { findInbox, findSpecialFolder } from "@/lib/swipe";
import { useUnblockSenders } from "@/hooks/useFilters";
import { isTrashFolder } from "@/lib/folders";
import type { BulkMessageOpResponse } from "@/types/generated/BulkMessageOpResponse";
import { confirmDialog } from "@/components/shared/ConfirmDialog";
import { formatFolderName } from "./FolderTree";
import { useExportMbox } from "@/hooks/useExportMbox";
import { usePaletteSelectionContext } from "./paletteMailContext";
import { openAssignPicker } from "./SharedConversation";

/** What the keyboard shortcuts open in whichever selection bar is showing. */
export type BulkMenuOpeners = {
  openMove: () => void;
  openTags: () => void;
  openSnooze: () => void;
  /** The ⋯ menu of all the actions (Gmail's .), where the bar has one. */
  openMore?: () => void;
  /**
   * The phone's selection bar: every action ends the selection there, as in
   * Gmail's app (the selection mode closes); only the desktop keeps it after
   * read, star and tags.
   */
  endsAlways?: boolean;
};

/**
 * The messages an action takes, by folder, and the selected rows among them
 * that were gone already (`missing`). Those are sent along all the same, so
 * the server counts them as not found and the list is loaded again.
 */
type Selection = { groups: Map<string, number[]>; missing: Set<string> };

/**
 * A move's Undo: where a folder's messages went, what the toast says, and
 * what else Undo does for each message before it goes back (`each`, with the
 * folder it went to and its UID there).
 */
type MoveUndo = {
  to: (from: string) => string | null | undefined;
  label: (count: number) => string;
  each?: (folder: string, uid: number) => void;
};

/** The jobs over all matching that leave the mail where it is: the selection stays (#156). */
const KEEPS_SELECTION: ReadonlySet<StartBulkJob["action"]> = new Set<StartBulkJob["action"]>(["read", "unread", "star", "unstar", "tag", "untag"]);

const refKey = (folder: string, uid: number) => `${folder}\n${uid}`;
const noneMissing = new Set<string>();

/** `groups` without the messages that were gone already. */
function present({ groups, missing }: Selection): [string, number[]][] {
  return Array.from(groups, ([folder, uids]) => [folder, uids.filter((uid) => !missing.has(refKey(folder, uid)))] as [string, number[]])
    .filter(([, uids]) => uids.length > 0);
}

/**
 * The actions on the selected messages, shared by the desktop's bar above the
 * list (or the search results) and the phone's selection app bar. Each
 * selected message is acted on in its own folder, as tag lists and search
 * results span folders; the mutations then reload the search results. It also answers the keyboard
 * shortcuts while there is a selection, so only one of the two bars may be
 * mounted at a time.
 *
 * With "Select all N matching" on, every action (but snoozing) runs on the
 * server over the whole folder list or search instead, as a background job
 * with its progress shown by BulkJobProgress.
 *
 * In a folder's list with conversations on, a row stands for its whole
 * conversation (the messages of it the list counts in that folder): delete,
 * archive, move, spam, read/unread and snooze take all of them, asked of the
 * server (`POST /messages/{folder}/conversations`) when the action runs.
 * Export takes each row's whole conversation across folders (the server's
 * `threads` export), as the reading pane's "Export conversation" does. Star, tags and mute stay with the row's own message (mute takes the
 * conversation by itself).
 */
export function useBulkActions(openers: BulkMenuOpeners) {
  const t = useTranslations("bulk");
  const tc = useTranslations("common");
  const tt = useTranslations("reader.toasts");
  // Tag lists and search results span folders: their selection keys carry the folder.
  const acrossFolders = useUiStore(selectsAcrossFolders);
  const selectedUids = useUiStore((s) => s.selectedMessageUids);
  const activeFolder = useUiStore((s) => s.activeFolder);
  const clearBulkSelection = useUiStore((s) => s.clearBulkSelection);
  /**
   * After an action that leaves the mail where it is (read, unread, star,
   * tags): the selection stays, as in Gmail (#156). A row selected only so a
   * key could act on it (Shift+I or l on the list's cursor, nothing selected)
   * is let go again.
   */
  const endsAlways = !!openers.endsAlways;
  const afterKeptAction = useCallback(() => {
    const implicit = takeImplicitSelection();
    const selected = useUiStore.getState().selectedMessageUids;
    const forKey = isCursorSelection(selected) || (implicit !== null && selected.length === 1 && selected[0] === implicit);
    if (forKey || endsAlways) clearBulkSelection();
  }, [clearBulkSelection, endsAlways]);
  const selectedMessageUid = useUiStore((s) => s.selectedMessageUid);
  const selectMessage = useUiStore((s) => s.selectMessage);
  const allMatching = useUiStore(selectsAllMatching);
  const shownSet = useCurrentMatchingSet();
  const matchingSet = allMatching ? shownSet : null;
  const { data: matchingCount } = useMatchingCount(matchingSet, allMatching);
  const startBulkJob = useStartBulkJob();

  const bulkUpdateFlags = useBulkUpdateFlags();
  const bulkMoveMessages = useBulkMoveMessages();
  const bulkDeleteMessages = useBulkDeleteMessages();
  const bulkAddTag = useBulkAddTag();
  const bulkRemoveTag = useBulkRemoveTag();
  const reportSpam = useReportSpam();
  const reportHam = useReportHam();
  const unblockSenders = useUnblockSenders();
  const snoozedFolder = useSnoozedFolder();
  const snoozeWithUndo = useSnoozeWithUndo();
  const unsnoozeNow = useUnsnoozeNow();
  const mutedMessages = useMutedMessages();
  const muteWithUndo = useMuteWithUndo();
  const unmuteNow = useUnmuteNow();
  const exportMbox = useExportMbox();

  const { data: foldersData } = useFolders();
  const folders = foldersData?.folders ?? [];
  const { data: tagsData } = useTags();
  const allTags = tagsData?.tags ?? [];

  const [isBusy, setIsBusy] = useState(false);

  const selectedMessages = selectedUids.map((key) => selectedMessageRef(key, activeFolder));
  const byFolder = new Map<string, number[]>();
  for (const { folder, uid } of selectedMessages) {
    const uids = byFolder.get(folder);
    if (uids) uids.push(uid);
    else byFolder.set(folder, [uid]);
  }

  // A folder's list with conversations on: its rows stand for conversations.
  const conversationView = useUiStore((s) => s.conversationView);
  const listSet = shownSet && "folder" in shownSet ? shownSet : null;
  // A key on a line of an expanded conversation selected that one message
  // (useKeyboardShortcuts): it is not a conversation's row.
  const rowsAreConversations = conversationView && !acrossFolders && !isSingleMessageSelection(selectedUids);

  /**
   * The messages the selection stands for, by folder: in conversation view
   * every message of the selected rows' conversations (as the list counts
   * them), else the selected messages.
   */
  const resolveSelection = async (): Promise<Selection> => {
    if (!rowsAreConversations || !listSet) return { groups: byFolder, missing: noneMissing };
    const groups = new Map<string, number[]>();
    const missing = new Set<string>();
    for (const [folder, uids] of byFolder) {
      const id = folders.find((f) => f.name === folder)?.id;
      if (!id) throw new Error(`Unknown folder "${folder}"`);
      const res = await apiPost<ConversationUidsResponse>(
        `/messages/${encodeURIComponent(id)}/conversations`,
        { uids, list: folder === listSet.folder ? listSet.list : "" },
      );
      for (const uid of res.missing) missing.add(refKey(folder, uid));
      groups.set(folder, [...res.uids, ...res.missing]);
    }
    return { groups, missing };
  };

  /**
   * Run `action` per folder on a resolved selection, then end the selection
   * (but not after an action that leaves the mail where it is: `keep`, see
   * afterKeptAction). A move (`undo`) then says so with Undo, as a single
   * message's move does: back from where each message went, by the UIDs the
   * server gave them there.
   */
  const runOn = async (
    { groups }: Selection,
    action: (folder: string, uids: number[]) => Promise<BulkMessageOpResponse>,
    undo?: MoveUndo,
    keep = false,
  ) => {
    setIsBusy(true);
    try {
      const sources = Array.from(groups.keys());
      const results = await Promise.allSettled(
        Array.from(groups, ([folder, uids]) => action(folder, uids)),
      );
      const skipped = results.reduce((count, result) =>
        count + (result.status === "fulfilled" ? result.value.failed_uids.length : 0), 0);
      for (const result of results) {
        if (result.status === "rejected") toast.error(String(result.reason));
      }
      if (skipped > 0) toast.warning(t("skipped", { count: skipped }));
      if (undo) offerMoveUndo(undo, sources, results);
    } finally {
      setIsBusy(false);
      if (keep) afterKeptAction();
      else clearBulkSelection();
    }
  };

  /** The toast after a move of the selection, with Undo when the server said where the messages went. */
  const offerMoveUndo = (undo: MoveUndo, sources: string[], results: PromiseSettledResult<BulkMessageOpResponse>[]) => {
    const back: { from: string; to: string; uids: number[] }[] = [];
    let count = 0;
    results.forEach((result, i) => {
      if (result.status !== "fulfilled") return;
      const from = sources[i];
      const to = undo.to(from);
      if (!to || to === from) return;
      const moved = result.value.moved ?? [];
      count += moved.length;
      if (moved.length > 0) back.push({ from, to, uids: moved.map((m) => m.new_uid) });
    });
    if (count === 0) return;
    const run = () => {
      for (const { from, to, uids } of back) {
        if (undo.each) for (const uid of uids) undo.each(to, uid);
        bulkMoveMessages.mutate(
          { fromFolder: to, toFolder: from, uids },
          { onError: (e) => toast.error(translate("mailList")("undoFailed", { error: errorMessage(e) })) },
        );
      }
    };
    rememberUndo(run);
    toast(undo.label(count), { duration: 5000, action: { label: tc("undo"), onClick: run } });
  };

  /** The selection resolved (see `resolveSelection`), or null after saying why not. */
  const resolved = async (): Promise<Selection | null> => {
    setIsBusy(true);
    try {
      return await resolveSelection();
    } catch (e) {
      toast.error(errorMessage(e));
      return null;
    } finally {
      setIsBusy(false);
    }
  };

  /** `fn` on the resolved selection: at once when the rows are just messages. */
  const withSelection = (fn: (selection: Selection) => void) => {
    if (!rowsAreConversations) return fn({ groups: byFolder, missing: noneMissing });
    void resolved().then((selection) => selection && fn(selection));
  };

  const runBulkAction = async (
    action: (folder: string, uids: number[]) => Promise<BulkMessageOpResponse>,
    whole = true,
    before?: (selection: Selection) => void,
    undo?: MoveUndo,
    keep = false,
  ) => {
    const selection = whole ? await resolved() : { groups: byFolder, missing: noneMissing };
    if (!selection) return;
    before?.(selection);
    await runOn(selection, action, undo, keep);
  };

  /**
   * All N matching: the server runs the action over the whole set, the one
   * whose count the user saw. When mail came or went since, the server says
   * so with the new count, and the user is asked again.
   */
  const runOnAllMatching = (job: Omit<StartBulkJob, "set" | "expected">, expected = matchingCount?.count) => {
    const keep = KEEPS_SELECTION.has(job.action);
    if (!matchingSet) return;
    if (selectedMessageUid !== null && job.to && job.to !== activeFolder) selectMessage(null);
    setIsBusy(true);
    startBulkJob.mutate(
      { ...job, set: matchingSet, expected },
      {
        onSuccess: () => (keep ? afterKeptAction() : clearBulkSelection()),
        onError: (e) => {
          const count = e instanceof ApiRequestError && e.code === "BULK_SET_CHANGED" ? Number(e.detail) : NaN;
          if (!Number.isFinite(count)) return void toast.error(errorMessage(e));
          void confirmDialog({
            message: t("setChanged", { count }),
            confirmLabel: job.action === "delete" ? t("delete") : t("goOn"),
            destructive: job.action === "delete",
          }).then((ok) => ok && runOnAllMatching(job, count));
        },
        onSettled: () => setIsBusy(false),
      },
    );
  };

  // Star marks the row's own message; read and unread the whole conversation.
  // The mail stays where it is, and so does the selection (#156).
  const setFlag = (flag: string, add: boolean, whole: boolean) =>
    runBulkAction((folder, uids) => bulkUpdateFlags.mutateAsync({ folder, uids, flags: [flag], add }), whole, undefined, undefined, true);
  const handleMarkRead = () => (allMatching ? runOnAllMatching({ action: "read" }) : setFlag("\\Seen", true, true));
  const handleMarkUnread = () => (allMatching ? runOnAllMatching({ action: "unread" }) : setFlag("\\Seen", false, true));
  const handleStar = () => (allMatching ? runOnAllMatching({ action: "star" }) : setFlag("\\Flagged", true, false));

  // If the message open in the reading pane leaves this folder, close it.
  const closeOpenIfSelected = (targetFolder: string | undefined, { groups }: Selection) => {
    if (selectedMessageUid === null || activeFolder === targetFolder) return;
    const key = messageSelectionKey({ uid: selectedMessageUid, folder_name: activeFolder }, acrossFolders);
    if (selectedUids.includes(key) || groups.get(activeFolder)?.includes(selectedMessageUid)) selectMessage(null);
  };

  // Delete moves to the trash, as the reading pane does; only mail already in
  // the trash (or an account without one) is deleted for good, after asking.
  const handleDelete = () => {
    // Not before the folder list has loaded: every folder would read as one
    // without a trash, deleted for good (on Gmail an expunge only archives).
    if (!foldersData) return;
    // The trash of the folder's own mailbox (a shared mailbox has its own).
    const trashOf = (folder: string) => findSpecialFolder(folders, "trash", folder);
    const trash = trashOf(activeFolder);
    if (allMatching && matchingSet) {
      // The whole trash (or an account without one): for good, after asking.
      // Anything else goes to the trash. A search never shows the trash.
      const inTrash = !trash || ("folder" in matchingSet && matchingSet.folder === trash);
      if (!inTrash) return runOnAllMatching({ action: "trash", to: trash });
      void confirmDialog({
        message: t("confirmDeleteForever", { count: matchingCount?.count ?? selectedUids.length }),
        confirmLabel: t("delete"),
        destructive: true,
      }).then((ok) => ok && runOnAllMatching({ action: "delete", confirmed: true }));
      return;
    }
    void (async () => {
      // A conversation's row: all of its messages here (counted for the question too).
      const selection = await resolved();
      if (!selection) return;
      const forever = present(selection).reduce((n, [folder, uids]) => {
        const to = trashOf(folder);
        return !to || folder === to ? n + uids.length : n;
      }, 0);
      if (forever > 0) {
        const ok = await confirmDialog({ message: t("confirmDeleteForever", { count: forever }), confirmLabel: t("delete"), destructive: true });
        if (!ok) return;
      }
      closeOpenIfSelected(trash ?? undefined, selection);
      await runOn(
        selection,
        (folder, uids) => {
          const to = trashOf(folder);
          return to && folder !== to
            ? bulkMoveMessages.mutateAsync({ fromFolder: folder, toFolder: to, uids })
            : bulkDeleteMessages.mutateAsync({ folder, uids });
        },
        { to: trashOf, label: (count) => t("trashedCount", { count }) },
      );
    })();
  };

  const moveTo = (
    targetFolder: string,
    label: (count: number) => string,
    before?: (selection: Selection) => void,
    each?: MoveUndo["each"],
  ) =>
    runBulkAction(
      (folder, uids) =>
        folder === targetFolder
          ? Promise.resolve({ failed_uids: [] })
          : bulkMoveMessages.mutateAsync({ fromFolder: folder, toFolder: targetFolder, uids }),
      true,
      (selection) => {
        closeOpenIfSelected(targetFolder, selection);
        before?.(selection);
      },
      { to: () => targetFolder, label, each },
    );

  const handleMoveTo = (targetFolder: string, label?: (count: number) => string) => {
    if (allMatching) return runOnAllMatching({ action: "move", to: targetFolder });
    void moveTo(targetFolder, label ?? ((count) => t("movedCount", { count, folder: formatFolderName(targetFolder) })));
  };

  // A shared mailbox's folder the user can edit: the rows' conversations can be assigned (the rows on screen, not all matching).
  const sharedFolder = byFolder.size === 1 ? folders.find((f) => f.name === selectedMessages[0].folder)?.shared : undefined;
  const canAssign = !allMatching && sharedFolder?.rights === "send";
  const handleAssign = () => (canAssign ? openAssignPicker(selectedMessages[0].folder, selectedMessages.map((m) => m.uid), true) : false);

  /**
   * Archive and spam: each message to its own mailbox's folder (a shared
   * mailbox has its own), as delete takes each to its own trash, so a
   * selection over several mailbox's folders (All Sent, a search) never
   * moves mail from one mailbox into another. For all matching the server
   * does the same (`routes::bulk_jobs`).
   */
  const moveEachTo = (
    toOf: (folder: string) => string | null,
    label: (count: number) => string,
    before?: (selection: Selection) => void,
    each?: MoveUndo["each"],
  ) =>
    runBulkAction(
      (folder, uids) => {
        const to = toOf(folder);
        // A mailbox without such a folder: its messages stay, counted as skipped.
        if (!to) return Promise.resolve({ failed_uids: uids });
        return folder === to
          ? Promise.resolve({ failed_uids: [] })
          : bulkMoveMessages.mutateAsync({ fromFolder: folder, toFolder: to, uids });
      },
      true,
      (selection) => {
        closeOpenIfSelected(toOf(activeFolder) ?? undefined, selection);
        before?.(selection);
      },
      { to: toOf, label, each },
    );
  const leaves = (toOf: (folder: string) => string | null) =>
    selectedMessages.some(({ folder }) => {
      const to = toOf(folder);
      return !!to && folder !== to;
    });

  const archiveRoot = (folder: string) => findSpecialFolder(folders, "archive", folder);
  // Mail in a folder under the archive (`Archive/2023`, as All Archive
  // lists it) is archived already: it stays where it is.
  const archiveOf = (folder: string) => {
    const root = archiveRoot(folder);
    if (!root) return null;
    const delimiter = folders.find((f) => f.name === root)?.delimiter ?? "/";
    return folder.startsWith(root + delimiter) ? folder : root;
  };
  const archiveFolder = archiveRoot(activeFolder) ?? selectedMessages.map(({ folder }) => archiveRoot(folder)).find(Boolean) ?? null;
  const canArchive = leaves(archiveOf);
  const handleArchive = () => {
    if (!archiveFolder || !canArchive) return;
    if (allMatching) return runOnAllMatching({ action: "archive", to: archiveFolder });
    void moveEachTo(archiveOf, (count) => t("archivedCount", { count }));
  };

  // Spam: into the spam folder, telling the spam filter (as a single
  // message's Spam does; for all matching the move alone). Undo tells it
  // they are not spam after all, as the spam swipe's Undo does.
  const spamOf = (folder: string) => findSpecialFolder(folders, "spam", folder);
  const spamFolder = spamOf(activeFolder) ?? selectedMessages.map(({ folder }) => spamOf(folder)).find(Boolean) ?? null;
  const canSpam = leaves(spamOf);
  const handleSpam = () => {
    if (!spamFolder || !canSpam) return;
    if (allMatching) return runOnAllMatching({ action: "spam", to: spamFolder });
    void moveEachTo(
      spamOf,
      (count) => t("spamCount", { count }),
      (selection) => {
        for (const [folder, uids] of present(selection)) {
          if (folder !== spamOf(folder)) for (const uid of uids) reportSpam.mutate({ folder, uid });
        }
      },
      (folder, uid) => reportHam.mutate({ folder, uid }),
    );
  };

  // Not junk (#184): the selected mail in a spam folder back to its own
  // mailbox's inbox (a shared mailbox's own, never the user's), telling the
  // spam filter it is not spam and no longer sending its senders to Spam, as
  // a single message's Not junk does. Mail elsewhere in the selection stays.
  // Undo moves it back and tells the filter it is spam after all. For all
  // matching the move alone, as Spam's (only over the spam folder's own list,
  // so mail from other folders a search found never goes to the inbox).
  const inSpam = (folder: string) => spamOf(folder) === folder;
  const notJunkOf = (folder: string) => (inSpam(folder) ? findInbox(folders, folder) : folder);
  const matchingSpamFolder = matchingSet && "folder" in matchingSet && inSpam(matchingSet.folder) ? matchingSet.folder : null;
  const canNotJunk = leaves(notJunkOf) && (!allMatching || matchingSpamFolder !== null);
  const handleNotJunk = () => {
    if (!canNotJunk) return;
    if (allMatching) {
      const inbox = matchingSpamFolder && findInbox(folders, matchingSpamFolder);
      return inbox ? runOnAllMatching({ action: "move", to: inbox }) : undefined;
    }
    const senders = unblockSenders.sendersOf(selectedMessages.filter(({ folder }) => inSpam(folder)));
    void moveEachTo(
      notJunkOf,
      (count) => t("notJunkCount", { count }),
      (selection) => {
        for (const [folder, uids] of present(selection)) {
          if (inSpam(folder)) for (const uid of uids) reportHam.mutate({ folder, uid });
        }
        void unblockSenders.unblock(senders).then((changed) => {
          if (changed.length === 1) toast(tt("senderUnjunked", { sender: changed[0] }));
          else if (changed.length > 1) toast(t("sendersUnjunked", { count: changed.length }));
        });
      },
      (folder, uid) => reportSpam.mutate({ folder, uid }),
    );
  };

  const handleBulkTag = (tagId: string) => {
    if (allMatching) return runOnAllMatching({ action: "tag", tagId });
    bulkAddTag.mutate({ tagId, messages: selectedMessages });
    afterKeptAction();
  };
  const handleBulkUntag = (tagId: string) => {
    if (allMatching) return runOnAllMatching({ action: "untag", tagId });
    bulkRemoveTag.mutate({ tagId, messages: selectedMessages });
    afterKeptAction();
  };

  // Snoozing stays with the loaded rows (each gets its own wake-up).
  const canUnsnooze = !allMatching && byFolder.size === 1 && byFolder.has(snoozedFolder);
  // Not in the trash (whatever the server calls it: `[Gmail]/Trash`).
  const canSnooze = !allMatching && Array.from(byFolder.keys()).every((folder) => !isTrashFolder(folders, folder));
  const handleSnooze = (at: Date) => {
    withSelection((selection) => {
      for (const [folder, uids] of present(selection)) {
        snoozeWithUndo(folder, uids, at, clearBulkSelection);
      }
    });
  };
  // A conversation row wakes all of the conversation's snoozed messages.
  const handleUnsnooze = () => {
    withSelection((selection) => {
      const uids = present(selection).find(([folder]) => folder === snoozedFolder)?.[1] ?? [];
      if (uids.length > 0) unsnoozeNow(uids);
      clearBulkSelection();
    });
  };

  // Mute the selected conversations; when all of them are muted, unmute.
  const allMuted = selectedMessages.length > 0 && selectedMessages.every(({ folder, uid }) => mutedMessages.has(mutedKey(folder, uid)));
  const handleMute = () => {
    // Only the rows on screen: never over all matching.
    if (allMatching) return;
    if (allMuted) {
      const threadIds = Array.from(new Set(selectedMessages.map(({ folder, uid }) => mutedMessages.get(mutedKey(folder, uid))!)));
      unmuteNow({ threadIds });
      clearBulkSelection();
      return;
    }
    for (const [folder, uids] of byFolder) {
      muteWithUndo(folder, uids, clearBulkSelection);
    }
  };

  // Export as one .mbox file; the selection stays (nothing changes).
  const handleExportMbox = () => {
    const ids = new Map(folders.map((f) => [f.name, f.id]));
    // All N matching: the server works out the whole set.
    if (allMatching && matchingSet) {
      if ("query" in matchingSet) return void exportMbox({ kind: "matching", set: { query: matchingSet.query } });
      const id = ids.get(matchingSet.folder);
      if (id) void exportMbox({ kind: "matching", set: { folder: id, list: matchingSet.list } });
      return;
    }
    const messages = Array.from(byFolder).flatMap(([folder, uids]) => {
      const id = ids.get(folder);
      return id ? uids.map((uid) => ({ folder: id, uid })) : [];
    });
    if (messages.length === 0) return;
    // Conversation rows: each row's whole conversation, across folders, as
    // "Export conversation" in the reading pane has it (your replies in Sent
    // too), not only its messages in this folder.
    void exportMbox({ kind: rowsAreConversations ? "threads" : "messages", messages });
  };

  /**
   * A menu closed without a pick: the row selected only for its key (v, l or
   * b on the list's cursor, see useKeyboardShortcuts) is no longer selected.
   */
  const releaseImplicitSelection = useCallback(() => {
    const key = takeImplicitSelection();
    const selected = useUiStore.getState().selectedMessageUids;
    if (key !== null && selected.length === 1 && selected[0] === key) clearBulkSelection();
  }, [clearBulkSelection]);

  // The keyboard shortcuts act on the selection while there is one.
  const { openMove, openTags, openSnooze, openMore } = openers;
  useShortcutHandlers("bulk", {
    markRead: handleMarkRead,
    markUnread: handleMarkUnread,
    star: handleStar,
    delete: handleDelete,
    archive: handleArchive,
    spam: handleSpam,
    moveTo: openMove,
    label: openTags,
    snooze: () => {
      if (canSnooze) openSnooze();
    },
    mute: handleMute,
    assign: handleAssign,
    moreActions: () => (openMore ? openMore() : false),
  });

  // The command palette lists the same actions for the selection (board card #245).
  usePaletteSelectionContext(
    selectedUids.length > 0
      ? {
          count: selectedUids.length,
          allMatching: allMatching ? (matchingCount?.count ?? null) : false,
          archive: canArchive ? handleArchive : undefined,
          delete: handleDelete,
          spam: canSpam ? handleSpam : undefined,
          notJunk: canNotJunk ? handleNotJunk : undefined,
          markRead: handleMarkRead,
          markUnread: handleMarkUnread,
          star: handleStar,
          moveTo: openMove,
          tags: openTags,
          snooze: canSnooze ? openSnooze : undefined,
          unsnooze: canUnsnooze ? handleUnsnooze : undefined,
          mute: allMatching ? undefined : { muted: allMuted, run: handleMute },
        }
      : null,
  );

  return {
    selectedUids,
    /** "Select all N matching" is on: how many (null while counting). */
    allMatching,
    matchingCount: allMatching ? (matchingCount?.count ?? null) : null,
    activeFolder: byFolder.size === 1 ? selectedMessages[0].folder : undefined,
    folders,
    allTags,
    isBusy,
    clearBulkSelection,
    handleMarkRead,
    handleMarkUnread,
    handleStar,
    handleDelete,
    handleMoveTo,
    handleArchive,
    canArchive,
    handleBulkTag,
    handleBulkUntag,
    canSpam,
    handleSpam,
    canNotJunk,
    handleNotJunk,
    canSnooze,
    canUnsnooze,
    handleSnooze,
    handleUnsnooze,
    allMuted,
    handleMute,
    canAssign,
    handleAssign,
    handleExportMbox,
    releaseImplicitSelection,
  };
}
