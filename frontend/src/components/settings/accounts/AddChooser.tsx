"use client";

import { useEffect, type ReactNode } from "react";
import { AtSign, CalendarPlus, CalendarSync, Images, Inbox, Mail, MailPlus, Send } from "lucide-react";
import { Dialog } from "@/components/ui/Dialog";
import { addTargetId } from "@/lib/addSources";
import { cn } from "@/lib/utils";

/** The groups of Accounts' chooser, by what an account brings. */
export type ChoiceGroup = "mail" | "calendar" | "chat" | "photos" | "rave";

/** Accounts' groups, in their order. */
export const ACCOUNT_GROUPS: ChoiceGroup[] = ["mail", "calendar", "chat", "photos", "rave"];

/** A group of a chooser: its id and heading. */
export interface ChooserGroup<G extends string = ChoiceGroup> {
  id: G;
  label: string;
}

export interface AddChoice<G extends string = ChoiceGroup> {
  id: string;
  group: G;
  icon: ReactNode;
  label: string;
  /** What it brings, in a few words. */
  hint: string;
  onPick: () => void;
  /** Shown, but cannot be picked here (with why, in `hint`). */
  disabled?: boolean;
}

/** Icons for the choices that have no logo of their own. */
export const CHOICE_ICONS = {
  imap: <Mail className="size-5" />,
  jmap: <MailPlus className="size-5" />,
  address: <AtSign className="size-5" />,
  smtp: <Send className="size-5" />,
  caldav: <CalendarPlus className="size-5" />,
  subscription: <CalendarSync className="size-5" />,
  immich: <Images className="size-5" />,
  rave: <Inbox className="size-5" />,
} as const;

/**
 * One chooser for adding things, grouped: "+ Add" on Settings → Accounts
 * (any account, grouped by what it brings: mail; calendar & contacts; chat;
 * photos; another Rave mailbox) and "Give access…" on Apps & access (AI
 * agents, apps for calendars and files, the unread count, webhooks). A group
 * with nothing to offer on this server is left out; `notes` adds a line under
 * a group (chat that is off, networks the server has not set up). Each
 * choice's button has the id `targetId(choice)`, so a search result can
 * open the chooser at it.
 */
export function AddChooser<G extends string = ChoiceGroup>({
  title,
  description,
  groups,
  choices,
  notes,
  intro,
  focus,
  targetId = addTargetId,
  testId = "add-chooser",
  onClose,
}: {
  title: string;
  description?: string;
  groups: ChooserGroup<G>[];
  choices: AddChoice<G>[];
  notes?: Partial<Record<G, ReactNode>>;
  /** A line on top (the demo saying it cannot connect anywhere). */
  intro?: ReactNode;
  /** A choice to start at (from the settings search or a shortcut): focused once drawn. */
  focus?: string | null;
  /** The element id of a choice ("setting-add-gmail"), and with none of the whole chooser. */
  targetId?: (choice?: string) => string;
  testId?: string;
  onClose: () => void;
}) {
  useEffect(() => {
    if (!focus) return;
    // After the dialog has put its own first focus.
    // A group ("group-chat"): its first choice. Chat choices may still be loading: tried for about two seconds.
    let tries = 0;
    let timer: ReturnType<typeof setTimeout>;
    const find = () => {
      const el = document.getElementById(targetId(focus));
      const target = el && (el.matches("button, li") ? el : el.querySelector<HTMLElement>("button"));
      if (target) target.focus();
      else if (++tries < 40) timer = setTimeout(find, 50);
    };
    timer = setTimeout(find, 50);
    return () => clearTimeout(timer);
  }, [focus, targetId]);
  return (
    <Dialog title={title} description={description} size="lg" onClose={onClose} testId={testId}>
      <div className="space-y-5" id={targetId()}>
        {intro}
        {groups.map(({ id: g, label }) => {
          const items = choices.filter((c) => c.group === g);
          const note = notes?.[g];
          if (items.length === 0 && !note) return null;
          return (
            <section key={g} id={targetId(`group-${g}`)} aria-labelledby={`${testId}-group-${g}`} data-testid="add-group" data-group={g} className="space-y-2">
              <h3 id={`${testId}-group-${g}`} className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                {label}
              </h3>
              {items.length > 0 && (
                <ul className="grid gap-2 sm:grid-cols-2">
                  {items.map((c) => (
                    <li key={c.id}>
                      <button
                        type="button"
                        // Focusable when it cannot be picked, so a search that lands on it shows why.
                        aria-disabled={c.disabled || undefined}
                        id={targetId(c.id)}
                        data-testid="add-choice"
                        data-choice={c.id}
                        onClick={() => {
                          if (c.disabled) return;
                          onClose();
                          c.onPick();
                        }}
                        className={cn(
                          "flex h-full w-full items-start gap-3 rounded-lg border border-border bg-card/40 p-3 text-left transition-colors",
                          c.disabled ? "cursor-not-allowed opacity-50" : "hover:border-primary/50 hover:bg-accent/40 focus-visible:outline-2 focus-visible:outline-ring",
                        )}
                      >
                        <span aria-hidden className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-full bg-primary/10 text-primary">
                          {c.icon}
                        </span>
                        <span className="min-w-0">
                          <span className="block text-sm font-medium">{c.label}</span>
                          <span className="block text-xs text-muted-foreground">{c.hint}</span>
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              {note && <div className="text-xs text-muted-foreground">{note}</div>}
            </section>
          );
        })}
      </div>
    </Dialog>
  );
}
