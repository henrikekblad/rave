"use client";

import {
  AlarmClock,
  AlarmClockOff,
  Archive,
  Bell,
  BellOff,
  FolderInput,
  Forward,
  ListPlus,
  Mail,
  MailOpen,
  Printer,
  Reply,
  ReplyAll,
  ShieldCheck,
  ShieldOff,
  Star,
  StarOff,
  Tag,
  Trash2,
} from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import { EN_MESSAGES } from "@/lib/i18n/messages";
import { usePaletteContext, type ContextCommand } from "@/lib/paletteContext";

/**
 * The command palette's actions for the open message and for the selected
 * messages (lib/paletteContext, board card #245). Each runs what its button
 * and its key run, so the palette, the bar and the key cannot differ.
 */

const icon = "size-4";
const en = EN_MESSAGES;

/** What the reading pane's action bar can do with the open message now. */
export interface MessageContextActions {
  reply: () => void;
  replyAll: () => void;
  forward: () => void;
  /** Absent where it cannot (the archive itself, no archive folder). */
  archive?: () => void;
  delete: { label: string; run: () => void };
  /** In the spam folder: Not junk instead. */
  spam?: () => void;
  notJunk?: () => void;
  star: { on: boolean; run: () => void };
  read: { seen: boolean; run: () => void };
  moveTo: () => void;
  tags: () => void;
  /** Absent in the trash. */
  snooze?: () => void;
  unsnooze?: () => void;
  mute?: { muted: boolean; run: () => void };
  makeTask: () => void;
  print: () => void;
}

/** Offer the open message's actions to the palette (null: no message loaded). */
export function usePaletteMessageContext(actions: MessageContextActions | null): void {
  const t = useTranslations("reader.actions");
  const tb = useTranslations("bulk");
  const tm = useTranslations("mute");
  const tp = useTranslations("commandPalette");
  let commands: ContextCommand[] = [];
  if (actions) {
    const a = actions;
    commands = [
      { id: "reply", label: t("reply"), icon: <Reply className={icon} />, shortcut: "reply", run: a.reply },
      { id: "replyAll", label: t("replyAll"), icon: <ReplyAll className={icon} />, shortcut: "replyAll", run: a.replyAll },
      { id: "forward", label: t("forward"), icon: <Forward className={icon} />, shortcut: "forward", run: a.forward },
      ...(a.archive ? [{ id: "archive", label: t("archive"), icon: <Archive className={icon} />, shortcut: "archive" as const, run: a.archive }] : []),
      { id: "delete", label: a.delete.label, keywords: [en.common.delete], icon: <Trash2 className={icon} />, shortcut: "delete", run: a.delete.run },
      ...(a.spam ? [{ id: "spam", label: t("markAsJunk"), keywords: [en.reader.actions.markAsJunk], icon: <ShieldOff className={icon} />, shortcut: "spam" as const, run: a.spam }] : []),
      ...(a.notJunk ? [{ id: "notJunk", label: t("notJunk"), keywords: [en.reader.actions.notJunk], icon: <ShieldCheck className={icon} />, run: a.notJunk }] : []),
      a.star.on
        ? { id: "unstar", label: t("unstar"), keywords: [en.reader.actions.unstar], icon: <StarOff className={icon} />, shortcut: "star", run: a.star.run }
        : { id: "star", label: t("star"), keywords: [en.reader.actions.star], icon: <Star className={icon} />, shortcut: "star", run: a.star.run },
      a.read.seen
        ? { id: "markUnread", label: t("markAsUnread"), keywords: [en.reader.actions.markAsUnread], icon: <Mail className={icon} />, shortcut: "markUnread", run: a.read.run }
        : { id: "markRead", label: t("markAsRead"), keywords: [en.reader.actions.markAsRead], icon: <MailOpen className={icon} />, shortcut: "markRead", run: a.read.run },
      { id: "moveTo", label: tb("moveToFolderMore"), keywords: [en.bulk.moveToFolderMore], icon: <FolderInput className={icon} />, shortcut: "moveTo", run: a.moveTo },
      { id: "tags", label: tb("addTagMore"), keywords: [en.bulk.addTagMore, tp("context.labelWords")], icon: <Tag className={icon} />, shortcut: "label", run: a.tags },
      ...(a.snooze ? [{ id: "snooze", label: tb("snoozeMore"), keywords: [en.bulk.snoozeMore], icon: <AlarmClock className={icon} />, shortcut: "snooze" as const, run: a.snooze }] : []),
      ...(a.unsnooze ? [{ id: "unsnooze", label: t("unsnooze"), keywords: [en.reader.actions.unsnooze], icon: <AlarmClockOff className={icon} />, run: a.unsnooze }] : []),
      ...(a.mute
        ? [
            a.mute.muted
              ? { id: "unmute", label: tm("unmute"), keywords: [en.mute.unmute], icon: <Bell className={icon} />, shortcut: "mute" as const, run: a.mute.run }
              : { id: "mute", label: tm("muteConversation"), keywords: [en.mute.muteConversation], icon: <BellOff className={icon} />, shortcut: "mute" as const, run: a.mute.run },
          ]
        : []),
      { id: "makeTask", label: t("makeTask"), keywords: [en.reader.actions.makeTask], icon: <ListPlus className={icon} />, shortcut: "makeTask", run: a.makeTask },
      { id: "print", label: t("print"), keywords: [en.reader.actions.print], icon: <Printer className={icon} />, run: a.print },
    ];
  }
  usePaletteContext(actions ? { kind: "message", heading: tp("context.message"), commands } : null);
}

/** What the selection bar can do with the selected messages now. */
export interface SelectionContextActions {
  count: number;
  /** "Select all N matching": how many, null while counting. */
  allMatching: number | null | false;
  archive?: () => void;
  delete: () => void;
  spam?: () => void;
  /** Some of the selection is in a spam folder: back to the inbox. */
  notJunk?: () => void;
  markRead: () => void;
  markUnread: () => void;
  star: () => void;
  moveTo: () => void;
  tags: () => void;
  snooze?: () => void;
  unsnooze?: () => void;
  mute?: { muted: boolean; run: () => void };
}

/** Offer the selection's actions to the palette (nothing selected: none). */
export function usePaletteSelectionContext(actions: SelectionContextActions | null): void {
  const t = useTranslations("bulk");
  const tr = useTranslations("reader.actions");
  const tm = useTranslations("mute");
  const tl = useTranslations("mailList");
  const tp = useTranslations("commandPalette");
  let commands: ContextCommand[] = [];
  if (actions) {
    const a = actions;
    commands = [
      ...(a.archive ? [{ id: "archive", label: tl("archive"), icon: <Archive className={icon} />, shortcut: "archive" as const, run: a.archive }] : []),
      { id: "delete", label: t("delete"), keywords: [en.bulk.delete], icon: <Trash2 className={icon} />, shortcut: "delete", run: a.delete },
      ...(a.spam ? [{ id: "spam", label: t("markAsJunk"), keywords: [en.bulk.markAsJunk], icon: <ShieldOff className={icon} />, shortcut: "spam" as const, run: a.spam }] : []),
      ...(a.notJunk ? [{ id: "notJunk", label: tr("notJunk"), keywords: [en.reader.actions.notJunk], icon: <ShieldCheck className={icon} />, run: a.notJunk }] : []),
      { id: "markRead", label: t("markAsRead"), keywords: [en.bulk.markAsRead], icon: <MailOpen className={icon} />, shortcut: "markRead", run: a.markRead },
      { id: "markUnread", label: t("markAsUnread"), keywords: [en.bulk.markAsUnread], icon: <Mail className={icon} />, shortcut: "markUnread", run: a.markUnread },
      { id: "star", label: t("star"), keywords: [en.bulk.star], icon: <Star className={icon} />, shortcut: "star", run: a.star },
      { id: "moveTo", label: t("moveToFolderMore"), keywords: [en.bulk.moveToFolderMore], icon: <FolderInput className={icon} />, shortcut: "moveTo", run: a.moveTo },
      { id: "tags", label: t("addTagMore"), keywords: [en.bulk.addTagMore, tp("context.labelWords")], icon: <Tag className={icon} />, shortcut: "label", run: a.tags },
      ...(a.snooze ? [{ id: "snooze", label: t("snoozeMore"), keywords: [en.bulk.snoozeMore], icon: <AlarmClock className={icon} />, shortcut: "snooze" as const, run: a.snooze }] : []),
      ...(a.unsnooze ? [{ id: "unsnooze", label: t("unsnooze"), keywords: [en.bulk.unsnooze], icon: <AlarmClockOff className={icon} />, run: a.unsnooze }] : []),
      ...(a.mute
        ? [
            a.mute.muted
              ? { id: "unmute", label: tm("unmute"), keywords: [en.mute.unmute], icon: <Bell className={icon} />, shortcut: "mute" as const, run: a.mute.run }
              : { id: "mute", label: tm("muteConversation"), keywords: [en.mute.muteConversation], icon: <BellOff className={icon} />, shortcut: "mute" as const, run: a.mute.run },
          ]
        : []),
    ];
  }
  // As the selection bar says it: "3 selected", "All 1,204 selected".
  const heading =
    actions && typeof actions.allMatching === "number"
      ? t("selectedAllMatching", { count: actions.allMatching })
      : t("selected", { count: actions?.count ?? 0 });
  usePaletteContext(actions ? { kind: "selection", heading, commands } : null);
}
