"use client";

import { useEffect, useState } from "react";
import { CheckCheck, Sparkles } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useSeeBoard } from "@/hooks/useBoardSeen";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";
import type { Board, TaskList } from "@/types/task";

/**
 * A board's "Changed" filter: only the cards others changed since the user
 * last looked (backend tasks::seen), on the board it was turned on for. The
 * Tasks icon opening the board to show its changes turns it on, once; when
 * all are seen (cards opened, *Mark all as seen*) it goes off, so the board
 * is not left empty.
 */
export function useChangedFilter(listId: number, loaded: Board | undefined) {
  const [changedFor, setChangedFor] = useState<number | null>(null);
  const onlyChanged = changedFor === listId;
  const changedFocus = useUiStore((s) => s.boardChangedFocus);
  if (changedFocus === listId && !onlyChanged) setChangedFor(listId);
  useEffect(() => {
    if (changedFocus === listId) useUiStore.getState().setBoardChangedFocus(null);
  }, [changedFocus, listId]);
  // Cards others changed since the user last looked, also those a filter hides (on a list that is not shared: an agent).
  const changedCount = loaded ? loaded.cards.filter((c) => c.change && !c.archived).length : 0;
  if (onlyChanged && loaded && changedCount === 0 && changedFocus !== listId) setChangedFor(null);
  return {
    onlyChanged,
    changedCount,
    toggle: () => setChangedFor(onlyChanged ? null : listId),
    show: () => setChangedFor(listId),
    clear: () => setChangedFor(null),
  };
}

/** A phone: changed cards and *Mark all read* in one tap, above the cards. */
export function ChangedPill({ count, on, onToggle, onSeeAll, pending }: { count: number; on: boolean; onToggle: () => void; onSeeAll: () => void; pending: boolean }) {
  const tch = useTranslations("tasks.changes");
  return (
    <div className="flex items-center gap-1 border-b border-border px-2 py-1.5" data-testid="board-changed-pill">
      <button
        type="button"
        aria-pressed={on}
        onClick={onToggle}
        aria-label={tch("showChanged", { count })}
        className={cn("inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-xs font-medium", on ? "bg-primary text-primary-foreground" : "bg-primary/10 text-primary")}
      >
        <Sparkles className="size-3.5" aria-hidden />
        {tch("changedCount", { count })}
      </button>
      <span aria-hidden className="text-muted-foreground">·</span>
      <button
        type="button"
        onClick={onSeeAll}
        disabled={pending}
        className="inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-xs font-medium text-primary hover:bg-primary/10 disabled:opacity-50"
        data-testid="board-mark-read"
      >
        <CheckCheck className="size-3.5" aria-hidden />
        {tch("markAllRead")}
      </button>
    </div>
  );
}

/** *Mark all as seen* above a list shown as a list (a board has its own among its filters). */
export function MarkListSeen({ list }: { list: TaskList }) {
  const tch = useTranslations("tasks.changes");
  const see = useSeeBoard(list.id);
  const count = list.changed ?? 0;
  if (count === 0) return null;
  return (
    <Button variant="ghost" size="sm" onClick={() => see.mutate()} disabled={see.isPending} title={tch("count", { count })} aria-label={tch("markAllSeen")} data-testid="list-mark-seen">
      <CheckCheck className="size-4" />
      <span className="hidden sm:inline">{tch("markAllSeen")}</span>
    </Button>
  );
}
