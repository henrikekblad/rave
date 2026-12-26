"use client";

import { useMemo, useState } from "react";
import { FilePlus2, FileText, Home } from "lucide-react";
import { Dialog } from "@/components/ui/Dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useNoteTitles } from "@/hooks/useNotebook";
import { nameMatches } from "@/lib/globalSearch";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/** At most this many notes listed (typing narrows them). */
const SHOWN = 100;

/** The "new note" row's choice (never a note id). */
const NEW = Symbol("new");

/**
 * Where a note goes (Move to…, Clone to…): the top of the notebook or a note,
 * found by its title. `exclude` (the note itself) is not offered; without
 * `allowTop` only notes are. With `newNote` (Save to note…) a first row makes
 * a new note instead (`newNote.onPick`) and is chosen to begin with, so Enter
 * or the confirm button does that at once.
 */
export function NotePickerDialog({
  title,
  confirmLabel,
  exclude,
  allowTop = true,
  newNote,
  onPick,
  onClose,
}: {
  title: string;
  confirmLabel: string;
  exclude?: string;
  allowTop?: boolean;
  /** A first row, chosen by default, for a new note rather than one picked. */
  newNote?: { label: string; onPick: () => void };
  onPick: (parent: string | null) => void;
  onClose: () => void;
}) {
  const t = useTranslations("notes");
  const tc = useTranslations("common");
  const { data } = useNoteTitles();
  const [query, setQuery] = useState("");
  const [chosen, setChosen] = useState<string | null | undefined | typeof NEW>(newNote ? NEW : undefined);
  const titles = useMemo(
    () => (data ?? []).filter((n) => n.id !== exclude && (!query.trim() || nameMatches(n.title, query))).slice(0, SHOWN),
    [data, exclude, query],
  );
  const pick = (id: string | null | typeof NEW) => (id === NEW ? newNote?.onPick() : onPick(id));
  const confirm = () => {
    if (chosen !== undefined) pick(chosen);
  };
  const row = (id: string | null | typeof NEW, label: string, icon: React.ReactNode) => (
    <li key={id === NEW ? "new" : (id ?? "top")}>
      <button
        type="button"
        className={cn("flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm hover:bg-accent", chosen === id && "bg-accent font-medium")}
        aria-pressed={chosen === id}
        onClick={() => setChosen(id)}
        onDoubleClick={() => pick(id)}
      >
        {icon}
        <span className="truncate">{label}</span>
      </button>
    </li>
  );
  return (
    <Dialog
      title={title}
      onClose={onClose}
      size="md"
      testId="note-picker"
      footer={
        <>
          <Button variant="outline" onClick={onClose}>
            {tc("cancel")}
          </Button>
          <Button disabled={chosen === undefined} onClick={confirm}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      <Input
        aria-label={t("findNote")}
        placeholder={t("findNote")}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
          e.preventDefault();
          confirm();
        }}
        autoFocus
      />
      <ul className="mt-2 max-h-72 list-none overflow-y-auto p-0">
        {newNote && row(NEW, newNote.label, <FilePlus2 className="size-4 shrink-0 text-muted-foreground" aria-hidden />)}
        {allowTop && !query.trim() && row(null, t("top"), <Home className="size-4 shrink-0 text-muted-foreground" aria-hidden />)}
        {titles.map((n) => row(n.id, n.title, <FileText className="size-4 shrink-0 text-muted-foreground" aria-hidden />))}
      </ul>
    </Dialog>
  );
}
