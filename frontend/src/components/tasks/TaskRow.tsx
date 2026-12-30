"use client";

import { CheckSquare, Flag, Mail } from "lucide-react";
import { useUpdateTask } from "@/hooks/useTasks";
import { getEventColorClasses } from "@/components/calendar/calendarUtils";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { Task, TaskList } from "@/types/task";
import { useAssignable } from "./Assignees";
import { CardChangeMark, useChangeReasons } from "./CardChange";
import { BlockedMark, useBlockedGuard } from "./CardLinks";
import { checklist } from "./boardUtils";
import { dueTime, isOverdue, priorityLevel } from "./taskUtils";

function DueChip({ task }: { task: Task }) {
  const t = useTranslations("tasks");
  if (!task.due) return null;
  const day = new Date(`${task.due.slice(0, 10)}T00:00:00`);
  const time = dueTime(task);
  const label = `${day.toLocaleDateString(undefined, { day: "numeric", month: "short" })}${time ? ` ${time}` : ""}`;
  const overdue = isOverdue(task);
  return (
    <span
      className={cn("shrink-0 rounded px-1.5 py-0.5 text-[11px]", overdue ? "bg-destructive/10 text-destructive" : "bg-muted text-muted-foreground")}
      title={overdue ? t("overdue") : t("due")}
      data-testid="task-due"
    >
      {label}
    </span>
  );
}

function PriorityMark({ priority }: { priority: number }) {
  const t = useTranslations("tasks.priorities");
  const level = priorityLevel(priority);
  if (!level) return null;
  const color = level === "high" ? "text-red-600 dark:text-red-400" : level === "medium" ? "text-amber-600 dark:text-amber-400" : "text-sky-600 dark:text-sky-400";
  return <Flag className={cn("size-3.5 shrink-0", color)} aria-label={t(level)} />;
}

/** A task in a list (`inList`, whose members name who changed it); a search hit also names its list (`list`). */
export function TaskRow({ task, depth, active, onOpen, list, inList }: { task: Task; depth: 0 | 1; active: boolean; onOpen: () => void; list?: TaskList; inList?: TaskList }) {
  const t = useTranslations("tasks");
  const tb = useTranslations("tasks.board");
  const update = useUpdateTask();
  const blockedGuard = useBlockedGuard();
  const items = checklist(task.notes);
  // What someone else (or an agent) changed since the user last looked; a list has no columns to name.
  const reasons = useChangeReasons([], () => "");
  const assignable = useAssignable(list ?? inList);
  return (
    <li
      className={cn("flex items-center gap-2 px-3 py-2 text-sm hover:bg-accent/50", active && "bg-accent", depth === 1 && "pl-9")}
      data-testid="task-row"
    >
      <input
        type="checkbox"
        checked={task.completed}
        disabled={!task.can_write}
        aria-label={task.completed ? t("markOpen", { title: task.title }) : t("markDone", { title: task.title })}
        onChange={async (e) => {
          const done = e.target.checked;
          if (done && !(await blockedGuard(task))) return;
          update.mutate({ id: task.id, patch: { completed: done } });
        }}
      />
      <button type="button" onClick={onOpen} className="flex min-w-0 flex-1 items-center gap-2 text-left">
        <span className="flex min-w-0 flex-1 flex-col">
          <span className={cn("truncate", task.completed && "text-muted-foreground line-through")}>{task.title || t("untitled")}</span>
          {task.change && <CardChangeMark reasons={reasons(task.change)} change={task.change} assignable={assignable} />}
          {list && (
            <span className="flex min-w-0 items-center gap-1 text-xs text-muted-foreground" data-testid="task-hit-list">
              <span className={cn("size-2 shrink-0 rounded-full", getEventColorClasses(list.color).dot)} aria-hidden />
              <span className="truncate">{list.name}</span>
            </span>
          )}
        </span>
        {items && (
          <span
            className="inline-flex shrink-0 items-center gap-0.5 text-[11px] text-muted-foreground"
            title={tb("checklist", { done: items.done, total: items.total })}
            data-testid="task-checklist"
          >
            <CheckSquare className="size-3" aria-hidden />
            {items.done}/{items.total}
          </span>
        )}
        {task.mail && <Mail className="size-3.5 shrink-0 text-muted-foreground" aria-label={t("fromEmail")} />}
        {!task.completed && <BlockedMark card={task} />}
        <PriorityMark priority={task.priority} />
        <DueChip task={task} />
      </button>
    </li>
  );
}
