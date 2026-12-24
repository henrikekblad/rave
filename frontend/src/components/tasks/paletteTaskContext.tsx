"use client";

import {
  Archive,
  ArrowRightLeft,
  CalendarClock,
  CircleCheck,
  CircleDot,
  FolderInput,
  Flag,
  Link as LinkIcon,
  MessageSquare,
  Pencil,
  Tag,
  Trash2,
  UserMinus,
  UserPlus,
  Users,
  X,
} from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import { EN_MESSAGES } from "@/lib/i18n/messages";
import { usePaletteContext, type ContextCommand } from "@/lib/paletteContext";

/**
 * The command palette's actions for the open task (lib/paletteContext, board
 * card #245): what the task panel's status menu, ⋯ menu and keys do, each
 * with the panel's own key where it has one (TaskDetail; the same in every
 * shortcut set, so not changeable).
 */

const icon = "size-4";

export interface TaskContextActions {
  /** Not done yet: Done (on a board, into its done column). */
  done?: () => void;
  /** Done, in a list: open again. */
  reopen?: () => void;
  /** A board's other columns, by name. */
  columns: { id: string; name: string; run: () => void }[];
  /** A shared list picks people; else the task is for me or no one. */
  assign?: { kind: "pick" } | { kind: "toggle"; mine: boolean };
  runAssign: () => void;
  labels?: () => void;
  milestone?: () => void;
  due?: () => void;
  edit?: () => void;
  comment?: () => void;
  copyLink: () => void;
  moveToList?: () => void;
  archive?: () => void;
  delete?: () => void;
  close: () => void;
}

/** Offer the open task's actions to the palette. */
export function usePaletteTaskContext(a: TaskContextActions): void {
  const tk = useTranslations("shortcuts.taskPanel");
  const tp = useTranslations("commandPalette.context");
  const ta = useTranslations("tasks.assign");
  const tpanel = useTranslations("tasks.panel");
  const tb = useTranslations("tasks.board");
  const tc = useTranslations("common");
  const en = EN_MESSAGES;

  const commands: ContextCommand[] = [
    ...(a.done ? [{ id: "done", label: tp("markDone"), keywords: [en.commandPalette.context.markDone, en.tasks.panel.done], icon: <CircleCheck className={icon} />, run: a.done }] : []),
    ...(a.reopen ? [{ id: "reopen", label: tp("markOpen"), keywords: [en.commandPalette.context.markOpen], icon: <CircleDot className={icon} />, run: a.reopen }] : []),
    ...a.columns.map((c) => ({
      id: `column:${c.id}`,
      label: tp("moveToColumn", { column: c.name }),
      keywords: [en.tasks.panel.column, en.tasks.board.moveToHeading],
      icon: <ArrowRightLeft className={icon} />,
      run: c.run,
    })),
    ...(a.assign
      ? [
          a.assign.kind === "pick"
            ? { id: "assign", label: tk("assign"), keywords: [en.shortcuts.taskPanel.assign, "assign"], icon: <Users className={icon} />, keys: "a", run: a.runAssign }
            : a.assign.mine
              ? { id: "unassign", label: tp("unassignMe"), keywords: [en.commandPalette.context.unassignMe], icon: <UserMinus className={icon} />, keys: "a", run: a.runAssign }
              : { id: "assign", label: ta("assignMe"), keywords: [en.tasks.assign.assignMe], icon: <UserPlus className={icon} />, keys: "a", run: a.runAssign },
        ]
      : []),
    ...(a.due ? [{ id: "due", label: tk("due"), keywords: [en.shortcuts.taskPanel.due, "deadline"], icon: <CalendarClock className={icon} />, keys: "d", run: a.due }] : []),
    ...(a.labels ? [{ id: "labels", label: tk("labels"), keywords: [en.shortcuts.taskPanel.labels, "tags"], icon: <Tag className={icon} />, keys: "l", run: a.labels }] : []),
    ...(a.milestone ? [{ id: "milestone", label: tk("milestone"), keywords: [en.shortcuts.taskPanel.milestone], icon: <Flag className={icon} />, keys: "m", run: a.milestone }] : []),
    ...(a.edit ? [{ id: "edit", label: tk("edit"), keywords: [en.shortcuts.taskPanel.edit], icon: <Pencil className={icon} />, keys: "e", run: a.edit }] : []),
    ...(a.comment ? [{ id: "comment", label: tk("comment"), keywords: [en.shortcuts.taskPanel.comment], icon: <MessageSquare className={icon} />, keys: "c", run: a.comment }] : []),
    ...(a.moveToList ? [{ id: "moveToList", label: tpanel("moveToList"), keywords: [en.tasks.panel.moveToList], icon: <FolderInput className={icon} />, run: a.moveToList }] : []),
    { id: "copyLink", label: tpanel("copyLink"), keywords: [en.tasks.panel.copyLink], icon: <LinkIcon className={icon} />, run: a.copyLink },
    ...(a.archive ? [{ id: "archive", label: tb("archive"), keywords: [en.tasks.board.archive], icon: <Archive className={icon} />, run: a.archive }] : []),
    ...(a.delete ? [{ id: "delete", label: tc("delete"), keywords: [en.common.delete], icon: <Trash2 className={icon} />, run: a.delete }] : []),
    { id: "close", label: tk("close"), keywords: [en.shortcuts.taskPanel.close], icon: <X className={icon} />, keys: "Esc", run: a.close },
  ];
  usePaletteContext({ kind: "task", heading: tp("task"), commands });
}
