"use client";

import { useEffect, useState } from "react";
import { Command } from "cmdk";
import { Search, TextSearch } from "lucide-react";
import { useUiStore } from "@/stores/useUiStore";
import { useUpdateDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { runThemeSpreadTransition } from "@/lib/motion/theme-spread";
import { Dialog } from "@/components/ui/Dialog";
import { useTranslations } from "@/lib/i18n";
import { isDialogKey, shortcutHint, useShortcutBindings } from "@/lib/shortcuts/useShortcutBindings";
import { showAllIn } from "@/lib/globalSearch";
import { clearPaletteRunners, setPaletteRunners } from "@/lib/shortcuts/paletteActions";
import { currentPaletteContext, type PaletteContext } from "@/lib/paletteContext";
import { whenFound } from "@/lib/crossView";
import { EN_MESSAGES } from "@/lib/i18n/messages";
import { isShortcutAction, type ShortcutAction } from "@/lib/shortcuts/presets";
import { usePaletteCommands, type PaletteCommand, type PaletteGroup } from "./paletteCommands";
import { rankPalette } from "./paletteMatch";
import { parsePrefix, PALETTE_PREFIXES, PREFIX_GO_TO, PrefixResults } from "./palettePrefix";
import { loadRecent, noteRecent } from "./paletteRecent";

function useResolvedTheme() {
  const theme = useUiStore((s) => s.theme);
  if (theme === "system") {
    if (typeof window === "undefined") return "light";
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  return theme;
}

const THEME_STORAGE_KEY = "rav-theme";

const GROUPS: PaletteGroup[] = ["create", "actions", "navigate", "folders", "settings"];
/** The search fallbacks: run with the text typed, so not kept as recently used. */
const SEARCH_IDS: ReadonlySet<string> = new Set(["searchMailFor", "searchEverythingFor"]);
/** Shown only once something is typed: the list stays short. */
const ON_SEARCH: ReadonlySet<PaletteGroup> = new Set(["folders", "settings"]);

/** A search needs this much text (as the mail search and the global search do). */
const SEARCH_MIN_CHARS = 2;
/** Fuzzy-only matches shown at most, under the search fallbacks. */
const MAX_WEAK = 5;

/** What each prefix searches, by its name in the navigation (the hint under an empty palette). */
const PREFIX_HINT: Record<string, "mail" | "contacts" | "notes" | "tasks"> = { "/": "mail", "@": "contacts", "#": "notes", "!": "tasks" };

const PALETTE_TEST_ID = "command-palette-content-transition";
const CONTEXT_PREFIX = "context:";

/** A heading and its entries, in the order shown. */
interface Section {
  key: string;
  heading: string;
  items: PaletteCommand[];
}

/**
 * Entries by group, the groups in the order their first entry comes (best
 * first), but the context actions always first.
 */
function byGroup(items: PaletteCommand[], heading: (group: PaletteGroup) => string): Section[] {
  const sections = new Map<PaletteGroup, Section>();
  for (const item of items) {
    let section = sections.get(item.group);
    if (!section) {
      section = { key: item.group, heading: heading(item.group), items: [] };
      sections.set(item.group, section);
    }
    section.items.push(item);
  }
  return [...sections.values()].sort((a, b) => Number(b.key === "context") - Number(a.key === "context"));
}

/**
 * The context's actions as palette entries. Found by their label, the words
 * given, and their action's name in the shortcut list, in the language shown
 * and in English ("Report spam" finds Mark as junk).
 */
function contextEntries(context: PaletteContext | null, actionName: (action: ShortcutAction) => string): PaletteCommand[] {
  if (!context) return [];
  const en = EN_MESSAGES.shortcuts.actions as Record<string, string>;
  return context.commands.map((c) => {
    const names = c.shortcut && isShortcutAction(c.shortcut) ? [actionName(c.shortcut), en[c.shortcut]] : [];
    return {
      id: `${CONTEXT_PREFIX}${c.id}`,
      group: "context",
      label: c.label,
      keywords: [...(c.keywords ?? []), ...names],
      icon: c.icon,
      shortcut: c.shortcut,
      keys: c.keys,
      run: c.run,
    };
  });
}

const GROUP_CLASS =
  "[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:py-1.5 [&_[cmdk-group-heading]]:text-xs [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:text-muted-foreground";

/**
 * The command palette (Ctrl/⌘+P, Ctrl/⌘+Shift+P): every command works from
 * any view (see paletteCommands), with its key in the shortcut set in use.
 * Mail folders, the accounts' inboxes and the Settings sections show up
 * once something is typed. Typed text always offers *Search mail for …*
 * and *Search everything for …*: after the commands that match it well, or
 * first when none does (paletteMatch). A leading `/` makes it a mail search
 * (operators included) that Enter runs; a leading `@` searches contacts,
 * `#` notes and `!` tasks (palettePrefix), each product's hits listed as
 * the global search lists them. With nothing typed, a line under the list
 * names the prefixes.
 * With nothing typed, the last few entries used come first (paletteRecent).
 * Before all of them, the actions of the open message, the selection or the
 * open task (lib/paletteContext).
 */
export function CommandPalette() {
  const t = useTranslations("commandPalette");
  const open = useUiStore((s) => s.commandPaletteOpen);
  const setOpen = useUiStore((s) => s.setCommandPaletteOpen);
  const setTheme = useUiStore((s) => s.setTheme);
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const updatePrefs = useUpdateDisplayPreferences();
  const resolvedTheme = useResolvedTheme();
  const bindings = useShortcutBindings();
  const ts = useTranslations("shortcuts");
  const tn = useTranslations("nav");
  const viewMode = useUiStore((s) => s.viewMode);
  const shortcutsOff = useUiStore((s) => s.shortcutPreset === "off");
  const [search, setSearch] = useState("");
  // Opened from the global search with its key: starts with what was typed there.
  const seed = useUiStore((s) => s.commandPaletteSeed);
  const [wasOpen, setWasOpen] = useState(open);
  const [recent, setRecent] = useState<string[]>(loadRecent);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setSearch(seed);
      setRecent(loadRecent());
    }
  }

  const toggleTheme = () => {
    const next = resolvedTheme === "dark" ? "light" : "dark";
    runThemeSpreadTransition({
      mode: effectiveAnimationMode,
      trigger: "explicit",
      applyTheme: () => setTheme(next),
      nextTheme: next,
    });
    localStorage.setItem(THEME_STORAGE_KEY, next);
    updatePrefs.mutate({ theme: next });
  };

  const { commands, mailBadge } = usePaletteCommands({ toggleTheme, dark: resolvedTheme === "dark" });
  // The commands the user gave keys of their own run from here (lib/shortcuts/paletteActions).
  useEffect(() => setPaletteRunners(commands));
  useEffect(() => clearPaletteRunners, []);

  const typed = search.trim();
  // "/is:unread": a mail search, the rest of the text.
  const mailMode = search.trimStart().startsWith("/");
  const mailQuery = mailMode ? search.trimStart().slice(1).trim() : "";
  // "@alex", "#recipes", "!invoice": a product's search, while the product is on.
  const parsed = mailMode ? null : parsePrefix(search);
  const prefixMode = parsed && commands.some((c) => c.id === PREFIX_GO_TO[parsed.kind]) ? parsed : null;
  const prefixes = [
    "/",
    ...PALETTE_PREFIXES.filter((p) => commands.some((c) => c.id === PREFIX_GO_TO[p.kind])).map((p) => p.prefix),
  ];

  const searchMailFor = (q: string): PaletteCommand => ({
    id: "searchMailFor",
    group: "actions",
    label: t("searchMailFor", { query: q }),
    keywords: [],
    icon: <TextSearch className="size-4" />,
    run: () => showAllIn("mail", q),
  });
  const searchEverythingFor = (q: string): PaletteCommand => ({
    id: "searchEverythingFor",
    group: "actions",
    label: t("searchEverythingFor", { query: q }),
    keywords: [],
    icon: <Search className="size-4" />,
    run: () => useUiStore.getState().setGlobalSearchOpen(true, q),
  });

  // What the open message, the selection or the open task offers (lib/paletteContext).
  const context = open ? currentPaletteContext(viewMode) : null;
  const contextCommands = contextEntries(context, (action) => ts(`actions.${action}`));
  const heading = (group: PaletteGroup) => (group === "context" ? (context?.heading ?? "") : t(`groups.${group}`));
  let sections: Section[];
  if (prefixMode) {
    sections = [];
  } else if (mailMode) {
    // Too short to search yet: Search mail, which puts the cursor in Mail's search field.
    const searchMail = commands.filter((c) => c.id === "searchMail");
    sections = [{ key: "search", heading: t("groups.search"), items: mailQuery.length >= SEARCH_MIN_CHARS ? [searchMailFor(mailQuery)] : searchMail }];
  } else if (!typed) {
    // The recently used first (folders included), then the rest of the commands.
    const used = recent.flatMap((id) => commands.filter((c) => c.id === id));
    const usedIds = new Set(used.map((c) => c.id));
    sections = [
      ...(contextCommands.length > 0 ? [{ key: "context", heading: heading("context"), items: contextCommands }] : []),
      ...(used.length > 0 ? [{ key: "recent", heading: t("groups.recent"), items: used }] : []),
      ...GROUPS.filter((g) => !ON_SEARCH.has(g)).flatMap((group) => {
        const items = commands.filter((c) => c.group === group && !usedIds.has(c.id));
        return items.length > 0 ? [{ key: group, heading: heading(group), items }] : [];
      }),
    ];
  } else {
    const { strong, weak } = rankPalette(typed, [...contextCommands, ...commands]);
    const fallback: Section[] =
      typed.length >= SEARCH_MIN_CHARS ? [{ key: "search", heading: t("groups.search"), items: [searchMailFor(typed), searchEverythingFor(typed)] }] : [];
    sections = strong.length > 0 ? [...byGroup(strong, heading), ...fallback] : [...fallback, ...byGroup(weak.slice(0, MAX_WEAK), heading)];
  }

  const close = () => {
    setOpen(false);
    setSearch("");
  };

  // Closed first: a command may open a dialog of its own or put the focus in a field.
  // A context action waits until the palette is gone: it may open a menu by
  // the message or the task, which the closing dialog would take as a click
  // outside it (and the focus it gives back would close).
  const run = (command: PaletteCommand) => {
    const inContext = command.id.startsWith(CONTEXT_PREFIX);
    if (!SEARCH_IDS.has(command.id) && !inContext) setRecent(noteRecent(command.id));
    close();
    if (inContext) void whenFound(() => !document.querySelector(`[data-testid="${PALETTE_TEST_ID}"]`), () => command.run(), 2000);
    else command.run();
  };

  return (
    <>
      <Dialog
        open={open}
        onClose={close}
        title={t("title")}
        hideTitle
        mobile="center"
        // Top-aligned, so the list grows downwards under the search field.
        className="top-[20%] translate-y-0 overflow-hidden md:top-[20%] md:max-w-lg md:translate-y-0"
        bodyClassName="overflow-visible p-0"
        testId={PALETTE_TEST_ID}
      >
        <Command
          className="flex flex-col"
          label={t("title")}
          // Matched and ordered here (paletteMatch); cmdk picks the first entry shown.
          shouldFilter={false}
          onKeyDown={(e) => {
            if (isDialogKey(bindings, "commandPalette", e.nativeEvent)) {
              // Its own key closes it (and does not print the page).
              e.preventDefault();
              close();
            } else if (isDialogKey(bindings, "globalSearch", e.nativeEvent)) {
              // The global search's key goes on to it, with what was typed.
              e.preventDefault();
              const text = mailMode ? mailQuery : prefixMode ? prefixMode.query : typed;
              close();
              useUiStore.getState().setGlobalSearchOpen(true, text);
            }
          }}
        >
          <div className="flex items-center border-b border-border px-3">
            <Search className="mr-2 size-4 shrink-0 text-muted-foreground" />
            <Command.Input
              value={search}
              onValueChange={setSearch}
              placeholder={t("placeholder")}
              className="flex-1 bg-transparent py-3 text-sm outline-none placeholder:text-muted-foreground/50"
            />
          </div>
          <Command.List className="max-h-[min(480px,55vh)] overflow-y-auto p-2">
            <Command.Empty className="px-3 py-6 text-center text-sm text-muted-foreground">{t("noResults")}</Command.Empty>

            {sections.map((section) => (
              <Command.Group key={section.key} heading={section.heading} className={GROUP_CLASS}>
                {section.items.map((command) => (
                  <CommandItem
                    key={command.id}
                    command={command}
                    shortcut={command.shortcut ? shortcutHint(bindings, command.shortcut) : command.keys && !shortcutsOff ? command.keys : null}
                    onSelect={() => run(command)}
                  />
                ))}
              </Command.Group>
            ))}
            {prefixMode && (
              <PrefixResults
                kind={prefixMode.kind}
                query={prefixMode.query}
                groupClass={GROUP_CLASS}
                fallback={commands
                  .filter((c) => c.id === PREFIX_GO_TO[prefixMode.kind])
                  .map((command) => (
                    <CommandItem key={command.id} command={command} shortcut={command.shortcut ? shortcutHint(bindings, command.shortcut) : null} onSelect={() => run(command)} />
                  ))}
                onRun={(action) => {
                  close();
                  action();
                }}
              />
            )}
          </Command.List>
          {mailMode && (
            <p className="border-t border-border px-3 py-2 text-xs text-muted-foreground" data-testid="command-palette-mail-hint">
              {t("mailSearchHint")}
            </p>
          )}
          {!typed && (
            <p className="border-t border-border px-3 py-2 text-xs text-muted-foreground" data-testid="command-palette-prefix-hint">
              <span className="mr-2">{t("prefixHint")}</span>
              {prefixes.map((p) => (
                <span key={p} className="mr-3 inline-block">
                  <kbd className="mr-1 rounded border border-border bg-muted px-1 font-sans text-[11px]">{p}</kbd>
                  {tn(PREFIX_HINT[p])}
                </span>
              ))}
            </p>
          )}
        </Command>
      </Dialog>
      {mailBadge.dialog}
    </>
  );
}

function CommandItem({ command, shortcut, onSelect }: { command: PaletteCommand; shortcut: string | null; onSelect: () => void }) {
  return (
    <Command.Item
      value={command.id}
      onSelect={onSelect}
      data-testid={`command-${command.id}`}
      className="flex cursor-pointer items-center gap-3 rounded-lg px-3 py-2 text-sm text-foreground aria-selected:bg-accent aria-selected:text-accent-foreground"
    >
      <span className="text-muted-foreground">{command.icon}</span>
      <span className="min-w-0 flex-1 truncate">{command.label}</span>
      {shortcut && (
        <kbd className="shrink-0 rounded border border-border bg-muted px-1.5 py-0.5 font-sans text-[11px] text-muted-foreground" aria-hidden>
          {shortcut}
        </kbd>
      )}
    </Command.Item>
  );
}
