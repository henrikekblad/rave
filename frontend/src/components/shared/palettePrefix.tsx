"use client";

import type { ReactNode } from "react";
import { Command } from "cmdk";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Search } from "lucide-react";
import { useDebouncedValue } from "@/hooks/useDebouncedValue";
import { useTaskLists } from "@/hooks/useTasks";
import { apiGet } from "@/lib/api";
import { nameMatches, openHit, showAllIn, type GlobalHit } from "@/lib/globalSearch";
import { useTranslations } from "@/lib/i18n";
import type { Contact } from "@/types/contact";
import type { NoteListResponse } from "@/types/generated/NoteListResponse";
import type { Task } from "@/types/task";
import { KIND_ICON, useDescribeHit } from "./searchHitRow";

/**
 * The command palette's search modes (#224): a leading `@` searches
 * contacts, `#` notes and `!` tasks, through each product's own search (as
 * the global search's groups do), and lists the hits as the global search
 * does. `/` (mail) is the palette's own (CommandPalette).
 */
export type PrefixKind = "contacts" | "notes" | "tasks";

/** The prefixes, in the order the hint names them. */
export const PALETTE_PREFIXES: readonly { prefix: string; kind: PrefixKind }[] = [
  { prefix: "@", kind: "contacts" },
  { prefix: "#", kind: "notes" },
  { prefix: "!", kind: "tasks" },
];

/** The palette command that goes to each product: there only when the product is on. */
export const PREFIX_GO_TO: Record<PrefixKind, string> = {
  contacts: "goToContacts",
  notes: "goToNotes",
  tasks: "goToTasks",
};

/** A search mode and its text, from what is typed ("@ alex" → contacts, "alex"); null without a prefix. */
export function parsePrefix(search: string): { kind: PrefixKind; query: string } | null {
  const s = search.trimStart();
  const found = PALETTE_PREFIXES.find((p) => s.startsWith(p.prefix));
  return found ? { kind: found.kind, query: s.slice(found.prefix.length).trim() } : null;
}

/** Hits listed at most. */
export const PREFIX_LIMIT = 8;
/** A search needs this much text (as the global search). */
export const PREFIX_MIN_CHARS = 2;

/**
 * The hits of one product's search: contacts as `GET /contacts?q=` (one row
 * per person), notes as `GET /notebook/search`, tasks as `GET /tasks?q=`
 * over every list, open ones first and a title match before a notes match
 * (as the global search orders them).
 */
export async function fetchPrefixHits(kind: PrefixKind, q: string, signal?: AbortSignal): Promise<GlobalHit[]> {
  const query = encodeURIComponent(q);
  switch (kind) {
    case "contacts": {
      // A few more than shown: a person's other contacts are left out.
      const r = await apiGet<{ contacts: Contact[] }>(`/contacts?limit=${PREFIX_LIMIT * 3}&q=${query}`, signal);
      return r.contacts
        .filter((c) => c.person?.primary !== false)
        .slice(0, PREFIX_LIMIT)
        .map((item) => ({ kind: "contacts", item }));
    }
    case "notes": {
      const r = await apiGet<NoteListResponse>(`/notebook/search?q=${query}&limit=${PREFIX_LIMIT}`, signal);
      return r.items.map((item) => ({ kind: "notes", item }));
    }
    case "tasks": {
      const r = await apiGet<{ tasks: Task[] }>(`/tasks?status=all&q=${query}`, signal);
      const rank = (t: Task) => (t.completed ? 2 : 0) + (nameMatches(t.title, q) ? 0 : 1);
      return r.tasks
        .map((t, i) => ({ t, i }))
        .sort((a, b) => rank(a.t) - rank(b.t) || a.i - b.i)
        .slice(0, PREFIX_LIMIT)
        .map(({ t }) => ({ kind: "tasks", item: t }));
    }
  }
}

interface Props {
  kind: PrefixKind;
  query: string;
  /** The palette's group class (CommandPalette). */
  groupClass: string;
  /** The palette's entry for the product (Go to Contacts, …), shown until there is text to search. */
  fallback: ReactNode;
  /** Close the palette, then run. */
  onRun: (run: () => void) => void;
}

/** The hits of a search mode, as palette entries; "Show all in …" opens the product's own search. */
export function PrefixResults({ kind, query, groupClass, fallback, onRun }: Props) {
  const t = useTranslations("commandPalette");
  const tg = useTranslations("globalSearch");
  const tn = useTranslations("nav");
  const q = useDebouncedValue(query, 200);
  const enabled = q.length >= PREFIX_MIN_CHARS;
  const { data, isFetching, isError } = useQuery({
    queryKey: ["palettePrefix", kind, q],
    queryFn: ({ signal }) => fetchPrefixHits(kind, q, signal),
    enabled,
    retry: false,
    staleTime: 30_000,
    placeholderData: keepPreviousData,
  });
  // The lists name a task's list: only the tasks search needs them.
  const { data: lists } = useTaskLists(kind === "tasks");
  const describe = useDescribeHit(query);
  const heading = tn(kind);

  if (query.length < PREFIX_MIN_CHARS) {
    return (
      <Command.Group heading={t(`prefixes.${kind}`)} className={groupClass}>
        {fallback}
      </Command.Group>
    );
  }
  const hits = enabled && query.length >= PREFIX_MIN_CHARS ? (data ?? []) : [];
  const listName = (id: number) => lists?.lists.find((l) => l.id === id)?.name ?? null;
  const Icon = KIND_ICON[kind];
  const status = isFetching ? tg("searching") : isError ? tg("error") : hits.length === 0 && data ? tg("noResults", { query }) : null;

  return (
    <Command.Group heading={heading} className={groupClass}>
      {hits.map((h, i) => {
        const hit: GlobalHit = h.kind === "tasks" ? { kind: "tasks", item: { ...h.item, list_name: listName(h.item.list_id) } } : h;
        const text = describe(hit);
        return (
          <Command.Item
            key={`${kind}-${i}`}
            value={`${kind}-${i}`}
            onSelect={() => onRun(() => openHit(hit))}
            data-testid={`command-hit-${kind}`}
            className="flex cursor-pointer items-center gap-3 rounded-lg px-3 py-2 text-sm text-foreground aria-selected:bg-accent aria-selected:text-accent-foreground"
          >
            <span className="text-muted-foreground">
              <Icon className="size-4" />
            </span>
            <span className="min-w-0 flex-1">
              <span className="block truncate">{text.primary}</span>
              {text.secondary && <span className="block truncate text-xs text-muted-foreground">{text.secondary}</span>}
            </span>
            {text.aside && <span className="shrink-0 text-xs text-muted-foreground">{text.aside}</span>}
          </Command.Item>
        );
      })}
      {status && (
        <div className="px-3 py-2 text-sm text-muted-foreground" data-testid="command-prefix-status">
          {status}
        </div>
      )}
      <Command.Item
        value={`${kind}-all`}
        onSelect={() => onRun(() => showAllIn(kind, query))}
        data-testid={`command-showAll-${kind}`}
        className="flex cursor-pointer items-center gap-3 rounded-lg px-3 py-2 text-sm text-foreground aria-selected:bg-accent aria-selected:text-accent-foreground"
      >
        <span className="text-muted-foreground">
          <Search className="size-4" />
        </span>
        <span className="min-w-0 flex-1 truncate text-primary">{tg("showAll", { product: heading })}</span>
      </Command.Item>
    </Command.Group>
  );
}
