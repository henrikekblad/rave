"use client";

import { useMemo } from "react";
import { User } from "lucide-react";
import { useBoardMembers } from "@/hooks/useBoards";
import { useUpdateTask } from "@/hooks/useTasks";
import { avatarColor, avatarInitial } from "@/lib/avatar";
import { useTranslations } from "@/lib/i18n";
import type { Task, TaskList } from "@/types/task";

/** The user as the assignee of a task in a list that is not shared. */
export const ME = "me";

/** A shared board's people by Matrix ID (none for other lists), and the user's ID there. */
export interface Assignable {
  /** Members (joined and invited) in the order the server gives them. */
  people: { id: string; name: string }[];
  names: Map<string, string>;
  /** The user's Matrix ID on a shared board; "me" on any other list. */
  me: string;
  shared: boolean;
}

export function useAssignable(list: TaskList | undefined): Assignable {
  const shared = list?.kind === "matrix";
  const { data } = useBoardMembers(list?.id ?? 0, shared);
  return useMemo(() => {
    const people = (data?.members ?? []).map((m) => ({ id: m.user_id, name: m.name?.trim() || m.user_id }));
    return { people, names: new Map(people.map((p) => [p.id, p.name])), me: shared ? (list?.shared?.user_id ?? "") : ME, shared };
  }, [data, shared, list?.shared?.user_id]);
}

/** A Matrix user ID as a card's assignee (`@local:server`), as the server checks it. */
export function isUserId(s: string): boolean {
  return s.length > 3 && s.length <= 255 && s.startsWith("@") && s.slice(1).includes(":") && !/[\s\p{Cc}]/u.test(s);
}

/** A person's name: from the board's members, else their Matrix ID. */
function nameOf(id: string, a: Assignable): string {
  return a.names.get(id) ?? id;
}

/** Who a card is assigned to: a small circle each (at most three, then +n). */
export function AssigneeFaces({ ids, assignable }: { ids: string[]; assignable: Assignable }) {
  const t = useTranslations("tasks.assign");
  if (ids.length === 0) return null;
  const names = ids.map((id) => nameOf(id, assignable));
  const label =
    ids.length === 1 && ids[0] === ME
      ? t("toMe")
      : t("assignedTo", { names: names.map((n, i) => (ids[i] === assignable.me ? t("you", { name: n }) : n)).join(", ") });
  const shown = ids.slice(0, 3);
  return (
    <span className="ml-auto inline-flex items-center -space-x-1" title={label} aria-label={label} role="img" data-testid="card-assignees">
      {shown.map((id, i) =>
        id === ME ? (
          <span key={id} className="flex size-5 items-center justify-center rounded-full bg-primary text-primary-foreground ring-2 ring-card" aria-hidden>
            <User className="size-3" />
          </span>
        ) : (
          <span
            key={id}
            className="flex size-5 items-center justify-center rounded-full text-[10px] font-semibold text-white ring-2 ring-card"
            style={{ backgroundColor: avatarColor(id) }}
            aria-hidden
          >
            {avatarInitial(names[i], id.replace(/^@/, ""))}
          </span>
        ),
      )}
      {ids.length > shown.length && (
        <span className="flex size-5 items-center justify-center rounded-full bg-muted text-[10px] text-muted-foreground ring-2 ring-card" aria-hidden>
          +{ids.length - shown.length}
        </span>
      )}
    </span>
  );
}

/**
 * Who the task is assigned to, in the task's panel: on a shared board its
 * members to tick (saved at once), on any other list only the user.
 */
export function AssigneeField({ task, list, readOnly }: { task: Task; list: TaskList | undefined; readOnly: boolean }) {
  const t = useTranslations("tasks.assign");
  const update = useUpdateTask();
  const assignable = useAssignable(list);
  // A shared card sends its whole list again: anything that is not a Matrix
  // ID (written by another app) is left out, so the change is not refused.
  const set = (ids: string[]) => update.mutate({ id: task.id, patch: { assignees: assignable.shared ? ids.filter(isUserId) : ids } });

  if (!assignable.shared) {
    return (
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={task.assigned_to_me} disabled={readOnly} onChange={(e) => set(e.target.checked ? [ME] : [])} />
        {t("toMe")}
      </label>
    );
  }
  // Members, and anyone assigned who is no longer one.
  const people = [...assignable.people, ...task.assignees.filter((id) => isUserId(id) && !assignable.names.has(id)).map((id) => ({ id, name: id }))];
  return (
    <fieldset className="space-y-1" data-testid="task-assignees">
      <legend className="text-sm font-medium">{t("label")}</legend>
      {people.length === 0 && <p className="text-xs text-muted-foreground">{t("nobody")}</p>}
      <ul className="max-h-40 space-y-0.5 overflow-y-auto">
        {people.map((p) => {
          const on = task.assignees.includes(p.id);
          return (
            <li key={p.id}>
              <label className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={on}
                  disabled={readOnly}
                  onChange={() => set(on ? task.assignees.filter((x) => x !== p.id) : [...task.assignees, p.id])}
                />
                <span className="min-w-0 flex-1 truncate" title={p.id}>
                  {p.id === assignable.me ? t("you", { name: p.name }) : p.name}
                </span>
              </label>
            </li>
          );
        })}
      </ul>
    </fieldset>
  );
}
