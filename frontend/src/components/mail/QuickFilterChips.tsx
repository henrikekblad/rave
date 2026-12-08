"use client";

import { useId, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Mail, Paperclip, Star, X } from "lucide-react";

import { useUiStore } from "@/stores/useUiStore";
import { useShownQuickFilters } from "@/hooks/useShownQuickFilters";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { QUICK_FILTERS, QUICK_FILTER_OPERATORS, type QuickFilter } from "@/lib/quickFilters";
import { isValidCommittedSearch, normalizeSearchQuery } from "@/lib/search-parser";
import { quickFiltersInQuery, removeQuickFilterFromQuery, toggleQuickFilterInQuery } from "@/lib/quickFilterSearch";

const ICONS: Record<QuickFilter, typeof Mail> = { unread: Mail, flagged: Star, attachments: Paperclip };
const LABELS = { unread: "filterUnread", flagged: "filterStarred", attachments: "filterAttachments" } as const;

/** Stands for the operator in the translated hint, so it can be set as code. */
const OPERATOR_SLOT = "\u0000";

interface ChipRowProps {
  /** The filters on. A chip that is on is shown even when the settings hide it. */
  active: readonly QuickFilter[];
  onToggle: (filter: QuickFilter) => void;
  onClear: () => void;
  /** Shown at the row's right end (e.g. "Empty trash"); keeps the row when no chip is shown. */
  trailing?: ReactNode;
}

/**
 * The row of chips: the ones chosen in Settings → Reading (all by default),
 * plus any that is on. Nothing to show: no row at all. One compact row; on a
 * narrow screen it scrolls sideways instead of wrapping. Each chip's hint
 * names the search operator it stands for.
 */
function QuickFilterChipRow({ active, onToggle, onClear, trailing }: ChipRowProps) {
  const t = useTranslations("mailList");
  const shown = useShownQuickFilters();
  const hintId = useId();
  const [hint, setHint] = useState<{ filter: QuickFilter; left: number; top: number } | null>(null);
  const visible = QUICK_FILTERS.filter((f) => shown.includes(f) || active.includes(f));
  if (visible.length === 0 && !trailing) return null;

  const showHint = (filter: QuickFilter, el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    setHint({ filter, left: r.left, top: r.bottom + 4 });
  };

  return (
    <div
      role="toolbar"
      aria-label={t("quickFilters")}
      className="flex shrink-0 items-center gap-1.5 overflow-x-auto border-b border-border px-3 py-1.5 [scrollbar-width:none] md:px-4"
    >
      {visible.map((f) => {
        const Icon = ICONS[f];
        const on = active.includes(f);
        return (
          <button
            key={f}
            type="button"
            aria-pressed={on}
            aria-describedby={`${hintId}-${f}`}
            data-filter={f}
            onClick={() => onToggle(f)}
            onMouseEnter={(e) => showHint(f, e.currentTarget)}
            onMouseLeave={() => setHint(null)}
            onFocus={(e) => showHint(f, e.currentTarget)}
            onBlur={() => setHint(null)}
            className={cn(
              "inline-flex shrink-0 items-center gap-1 rounded-full border px-2.5 py-0.5 text-xs font-medium transition-colors",
              on
                ? "border-primary bg-primary/10 text-primary"
                : "border-border text-muted-foreground hover:bg-accent hover:text-foreground",
            )}
          >
            <Icon className={cn("size-3", on && f === "flagged" && "fill-current")} aria-hidden />
            {t(LABELS[f])}
            <span id={`${hintId}-${f}`} hidden>
              {t("filterHint", { operator: QUICK_FILTER_OPERATORS[f] })}
            </span>
          </button>
        );
      })}
      {active.length > 0 && (
        <button
          type="button"
          onClick={onClear}
          aria-label={t("clearFilters")}
          title={t("clearFilters")}
          className="inline-flex size-6 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <X className="size-3.5" aria-hidden />
        </button>
      )}
      {trailing && <div className="ml-auto flex shrink-0 items-center pl-2">{trailing}</div>}
      {hint &&
        typeof document !== "undefined" &&
        createPortal(<ChipHint {...hint} label={t("filterHint", { operator: OPERATOR_SLOT })} />, document.body)}
    </div>
  );
}

/** The hint under a chip, with the operator set as code (outside the row, which clips). */
function ChipHint({ filter, left, top, label }: { filter: QuickFilter; left: number; top: number; label: string }) {
  const at = label.indexOf(OPERATOR_SLOT);
  return (
    <div
      aria-hidden
      data-testid="quick-filter-hint"
      style={{ position: "fixed", left, top }}
      className="pointer-events-none z-50 rounded-md border border-border bg-popover px-2 py-1 text-xs text-popover-foreground shadow-md"
    >
      {at < 0 ? (
        label
      ) : (
        <>
          {label.slice(0, at)}
          <code className="rounded bg-muted px-1 py-0.5 font-mono text-[11px] text-primary">{QUICK_FILTER_OPERATORS[filter]}</code>
          {label.slice(at + OPERATOR_SLOT.length)}
        </>
      )}
    </div>
  );
}

/**
 * Quick filters above the message list: Unread, Starred, Attachments. Each
 * is a toggle; they combine, and apply to the folder, year or account shown
 * (filtered by the server, so paging and counts follow).
 */
export function QuickFilterChips({ trailing }: { trailing?: ReactNode } = {}) {
  const filters = useUiStore((s) => s.listFilters);
  const toggle = useUiStore((s) => s.toggleListFilter);
  const setFilters = useUiStore((s) => s.setListFilters);
  return <QuickFilterChipRow active={filters} onToggle={toggle} onClear={() => setFilters([])} trailing={trailing} />;
}

/**
 * The same chips over search results: a chip is on while its operator is in
 * the query, and toggling it writes the operator into the query (so the
 * search field shows it) and searches again.
 */
export function SearchQuickFilterChips() {
  const searchQuery = useUiStore((s) => s.searchQuery);
  const setSearchQuery = useUiStore((s) => s.setSearchQuery);
  const setSearchActive = useUiStore((s) => s.setSearchActive);
  const commit = (query: string) => {
    const next = normalizeSearchQuery(query);
    const valid = isValidCommittedSearch(next);
    setSearchQuery(valid ? next : "");
    setSearchActive(valid);
  };
  const active = quickFiltersInQuery(searchQuery);
  return (
    <QuickFilterChipRow
      active={active}
      onToggle={(f) => commit(toggleQuickFilterInQuery(searchQuery, f))}
      onClear={() => commit(active.reduce((q, f) => removeQuickFilterFromQuery(q, f), searchQuery))}
    />
  );
}
