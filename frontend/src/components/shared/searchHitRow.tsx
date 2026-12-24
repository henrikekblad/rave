"use client";

import { useMemo, type ReactNode } from "react";
import { Calendar, FileText, ListTodo, Mail, MessageCircle, NotebookPen, User } from "lucide-react";
import { Highlighted } from "@/components/mail/Highlighted";
import type { GlobalHit, GlobalSearchKind } from "@/lib/globalSearch";
import { matchRanges, searchTermPattern } from "@/lib/highlight";
import { formatDate, formatDateTime, formatListDate } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/**
 * How a search hit is shown, the same in the global search and in the
 * command palette's @ # ! modes: an icon by its product and a row of a name,
 * a line under it and something to the right (a date).
 */
export const KIND_ICON: Record<GlobalSearchKind, typeof Mail> = {
  mail: Mail,
  chat: MessageCircle,
  files: FileText,
  notes: NotebookPen,
  contacts: User,
  calendar: Calendar,
  tasks: ListTodo,
};

/** What a hit's row shows. */
export interface HitText {
  primary: ReactNode;
  secondary?: ReactNode;
  aside?: ReactNode;
}

/** A text with the search terms marked (names, titles: the server marks only mail and chat). */
export function Marked({ text, pattern }: { text: string; pattern: RegExp | null }) {
  return <Highlighted text={text} ranges={matchRanges(text, pattern)} />;
}

/** A function that says what a hit's row shows, with the words of `typed` marked. */
export function useDescribeHit(typed: string): (hit: GlobalHit) => HitText {
  const t = useTranslations("globalSearch");
  const pattern = useMemo(() => searchTermPattern(typed), [typed]);
  const mark = (text: string) => <Marked text={text} pattern={pattern} />;

  return (hit: GlobalHit): HitText => {
    switch (hit.kind) {
      case "mail": {
        const m = hit.item;
        return {
          primary: <Highlighted text={m.subject || t("noSubject")} ranges={m.highlights.subject} />,
          secondary: <Highlighted text={m.from_name || m.from_address} ranges={m.from_name ? m.highlights.from_name : m.highlights.from_address} />,
          aside: formatListDate(new Date(m.date_epoch * 1000)),
        };
      }
      case "chat": {
        const c = hit.item;
        const who = c.own ? t("you") : c.sender_name || c.sender;
        return {
          primary: <Highlighted text={c.file_snippet || c.snippet || c.filename || ""} ranges={c.file_snippet ? c.file_highlights : c.snippet ? c.snippet_highlights : c.filename_highlights} />,
          secondary: c.room_name && c.room_name !== who ? `${c.room_name} · ${who}` : who,
          aside: formatListDate(new Date(c.ts)),
        };
      }
      case "files": {
        const f = hit.item;
        // A match in the file's text: the words around it, as mail shows an attachment's.
        const secondary = f.snippet ? <Highlighted text={f.snippet} ranges={f.snippet_highlights ?? []} /> : f.path || undefined;
        return { primary: mark(f.name), secondary, aside: formatListDate(new Date(f.modified_at * 1000)) };
      }
      case "notes": {
        const n = hit.item;
        // A match in the text: the words around it; else where the note is.
        const secondary = n.snippet ? <Highlighted text={n.snippet} ranges={n.snippet_highlights ?? []} /> : n.path || undefined;
        const primary = n.icon ? (
          <>
            <span className="mr-1" aria-hidden>
              {n.icon}
            </span>
            {mark(n.title)}
          </>
        ) : (
          mark(n.title)
        );
        return { primary, secondary, aside: formatListDate(new Date(n.modified_at * 1000)) };
      }
      case "contacts": {
        const c = hit.item;
        return { primary: mark(c.name || c.email), secondary: c.name ? mark(c.email) : c.company || undefined };
      }
      case "calendar": {
        const e = hit.item;
        const when = e.recurrence_rule ? t("repeats") : e.all_day ? formatDate(`${e.start_time.slice(0, 10)}T00:00:00`) : formatDateTime(e.start_time);
        return { primary: mark(e.title), secondary: e.location ? mark(e.location) : undefined, aside: when };
      }
      case "tasks": {
        const x = hit.item;
        return {
          primary: <span className={cn(x.completed && "text-muted-foreground line-through")}>{mark(x.title)}</span>,
          secondary: [x.list_name, x.completed ? t("done") : null].filter(Boolean).join(" · ") || undefined,
          aside: x.due ? formatDate(x.due_all_day ? `${x.due}T00:00:00` : x.due) : undefined,
        };
      }
    }
  };
}
