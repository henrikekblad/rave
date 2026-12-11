"use client";

import { useEffect, useState, type FormEvent } from "react";
import { ArrowDown, ArrowUp, Loader2, Plus, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useSaveBoardColumns } from "@/hooks/useTasks";
import { useTranslations } from "@/lib/i18n";
import type { Board, BoardColumnInput, BoardRole, TaskList } from "@/types/task";
import { ROLE_KEYS } from "./boardUtils";

const ROLES: BoardRole[] = ["todo", "in_progress", "done", "cancelled"];
/** As the server allows (tasks::board::MAX_COLUMNS). */
const MAX_COLUMNS = 30;

const fieldClass =
  "h-9 rounded-md border border-input bg-background px-2 text-sm text-foreground outline-none focus:border-ring focus:ring-[3px] focus:ring-ring/50 dark:bg-input/30";

/** A row being edited: `key` tells new rows apart before they have an id. */
interface Row extends BoardColumnInput {
  key: string;
}

/**
 * The board's columns: names, the status each stands for (at most one
 * column per status), order, new and removed columns. Removing a column
 * changes no task: its cards show in their status's column.
 */
export function BoardColumnsDialog({ board, list, onClose }: { board: Board; list: TaskList; onClose: () => void }) {
  const tb = useTranslations("tasks.board");
  const tr = useTranslations("tasks.board.roles");
  const tc = useTranslations("common");
  const save = useSaveBoardColumns(list.id);
  const [rows, setRows] = useState<Row[]>(() => board.columns.map((c) => ({ key: c.id, id: c.id, name: c.name, role: c.role })));
  const [next, setNext] = useState(1);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onClose]);

  const set = (i: number, patch: Partial<Row>) => setRows((rs) => rs.map((r, j) => (j === i ? { ...r, ...patch } : r)));
  const swap = (i: number, j: number) =>
    setRows((rs) => {
      const out = [...rs];
      [out[i], out[j]] = [out[j], out[i]];
      return out;
    });
  const nameOf = (r: Row) => r.name.trim() || (r.role ? tr(ROLE_KEYS[r.role]) : "");
  const unnamed = rows.some((r) => !r.role && !r.name.trim());

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (unnamed || rows.length === 0) return;
    const columns: BoardColumnInput[] = rows.map((r) => ({ ...(r.id ? { id: r.id } : {}), name: r.name.trim(), ...(r.role ? { role: r.role } : {}) }));
    save.mutate(columns, { onSuccess: onClose });
  };

  return (
    <div className="fixed inset-0 z-50 flex items-end justify-center sm:items-center">
      <div className="fixed inset-0 bg-black/50" onClick={onClose} data-testid="board-columns-overlay" />
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="board-columns-title"
        className="relative z-10 flex max-h-[90dvh] w-full max-w-lg flex-col rounded-t-lg border border-border bg-card p-5 shadow-lg sm:rounded-lg"
      >
        <h2 id="board-columns-title" className="text-base font-semibold">
          {tb("editColumns")}
        </h2>
        <p className="mt-1 text-xs text-muted-foreground">{list.kind === "google" ? tb("roleHintGoogle") : tb("roleHint")}</p>
        <form onSubmit={submit} className="mt-3 flex min-h-0 flex-col gap-3">
          <ul className="min-h-0 space-y-2 overflow-y-auto" data-testid="board-columns-rows">
            {rows.map((r, i) => (
              <li key={r.key} className="flex flex-wrap items-center gap-1.5">
                <Input
                  aria-label={tb("columnName")}
                  placeholder={r.role ? tr(ROLE_KEYS[r.role]) : tb("columnName")}
                  value={r.name}
                  maxLength={100}
                  onChange={(e) => set(i, { name: e.target.value })}
                  className="h-9 min-w-32 flex-1"
                />
                <select
                  aria-label={tb("status", { name: nameOf(r) })}
                  className={fieldClass}
                  value={r.role ?? ""}
                  onChange={(e) => set(i, { role: (e.target.value || undefined) as BoardRole | undefined })}
                >
                  <option value="">{tb("noStatus")}</option>
                  {ROLES.map((role) => (
                    <option key={role} value={role} disabled={rows.some((o, j) => j !== i && o.role === role)}>
                      {tr(ROLE_KEYS[role])}
                    </option>
                  ))}
                </select>
                <Button type="button" variant="ghost" size="icon" aria-label={tb("moveColumnUp", { name: nameOf(r) })} disabled={i === 0} onClick={() => swap(i, i - 1)}>
                  <ArrowUp className="size-4" />
                </Button>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  aria-label={tb("moveColumnDown", { name: nameOf(r) })}
                  disabled={i === rows.length - 1}
                  onClick={() => swap(i, i + 1)}
                >
                  <ArrowDown className="size-4" />
                </Button>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  aria-label={tb("removeColumn", { name: nameOf(r) })}
                  disabled={rows.length === 1}
                  onClick={() => setRows((rs) => rs.filter((_, j) => j !== i))}
                >
                  <Trash2 className="size-4" />
                </Button>
              </li>
            ))}
          </ul>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="self-start"
            disabled={rows.length >= MAX_COLUMNS}
            onClick={() => {
              setRows((rs) => [...rs, { key: `new-${next}`, name: "" }]);
              setNext((n) => n + 1);
            }}
          >
            <Plus className="size-4" />
            {tb("addColumn")}
          </Button>
          <p className="text-xs text-muted-foreground">{unnamed ? tb("nameNeeded") : tb("removedCards")}</p>
          <div className="flex justify-end gap-2">
            <Button type="button" variant="outline" onClick={onClose}>
              {tc("cancel")}
            </Button>
            <Button type="submit" disabled={unnamed || save.isPending}>
              {save.isPending && <Loader2 className="size-4 animate-spin" />}
              {tc("save")}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}
