"use client";

import { Inbox, PanelBottom, PanelRight, PenLine, RefreshCw, Tag } from "lucide-react";
import { useUiStore } from "@/stores/useUiStore";
import { useLayoutPrefs } from "@/hooks/useLayoutPrefs";
import { useComposeStore } from "@/stores/useComposeStore";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { BulkActionBar } from "./BulkActionBar";
import { SelectAllCheckbox } from "./SelectAllCheckbox";

/** Grey rows shown while a list loads for the first time. */
export function SkeletonRows({ count, height, compact }: { count: number; height: number; compact: boolean }) {
  return (
    <div className="flex flex-col">
      {Array.from({ length: count }).map((_, i) => (
        <div
          key={i}
          className="flex items-center gap-3 border-b border-border px-3"
          style={{ height }}
        >
          <div className="h-2 w-2 animate-pulse rounded-full bg-muted shrink-0" />
          {compact ? (
            <>
              <div className="h-2.5 w-20 animate-pulse rounded bg-muted shrink-0" />
              <div className="h-2.5 flex-1 animate-pulse rounded bg-muted" />
              <div className="h-2.5 w-10 animate-pulse rounded bg-muted shrink-0" />
            </>
          ) : (
            <div className="flex flex-1 flex-col gap-1.5">
              <div className="flex items-center gap-2">
                <div className="h-2.5 w-24 animate-pulse rounded bg-muted" />
                <div className="h-2.5 flex-1 animate-pulse rounded bg-muted" />
                <div className="h-2.5 w-10 animate-pulse rounded bg-muted" />
              </div>
              <div className="h-2 w-3/4 animate-pulse rounded bg-muted/60" />
            </div>
          )}
        </div>
      ))}
    </div>
  );
}

/** Turns the reading pane off, or back on where it was (Settings → Reading). */
function ToggleReadingPaneButton() {
  const position = useUiStore((s) => s.readingPane);
  const last = useUiStore((s) => s.lastReadingPane);
  const { setReadingPane } = useLayoutPrefs();
  const t = useTranslations("mailList");
  const visible = position !== "off";
  const Icon = (visible ? position : last) === "bottom" ? PanelBottom : PanelRight;

  return (
    <button
      type="button"
      aria-label={visible ? t("hideReadingPane") : t("showReadingPane")}
      onClick={() => {
        if (!visible) {
          setReadingPane(last);
          return;
        }
        // Hiding the pane closes the open message, so the list takes the width
        // (with the pane off, an open message would fill the view instead).
        useUiStore.getState().closeMessage();
        setReadingPane("off");
      }}
      className={cn(
        "hidden md:flex size-6 items-center justify-center rounded transition-colors hover:bg-accent active:bg-accent/70",
        !visible && "text-primary",
      )}
    >
      <Icon className="size-3.5" />
    </button>
  );
}

/**
 * The list's header bar (phones show the folder name and count in the top
 * bar instead). While messages are selected it is the selection bar, at the
 * same height, so nothing below it moves.
 */
export function MessageListHeader({
  selecting,
  showSelectAll,
  allSelected,
  someSelected,
  empty,
  selectAllDisabled,
  onToggleSelectAll,
  title,
  countLabel,
  isFetching,
  isSyncing,
  onRefresh,
}: {
  selecting: boolean;
  showSelectAll: boolean;
  allSelected: boolean;
  someSelected: boolean;
  empty: boolean;
  selectAllDisabled: boolean;
  onToggleSelectAll: () => void;
  title: string;
  countLabel: string;
  isFetching: boolean;
  isSyncing: boolean;
  onRefresh: () => void;
}) {
  const tc = useTranslations("common");
  return (
    <div
      data-testid="list-header"
      data-selecting={selecting ? "true" : undefined}
      className={cn(
        "hidden h-10 shrink-0 items-center justify-between gap-2 border-b border-border px-4 md:flex",
        selecting && "bg-muted/50",
      )}
    >
      <div className={cn("flex items-center gap-2", selecting && "min-w-0 flex-1")}>
        {/* Select all checkbox */}
        {showSelectAll && (
          <SelectAllCheckbox
            allSelected={allSelected}
            someSelected={someSelected}
            empty={empty}
            disabled={selectAllDisabled}
            onToggle={onToggleSelectAll}
          />
        )}
        {selecting ? (
          <BulkActionBar />
        ) : (
          <h2 className="truncate text-sm font-semibold">{title}</h2>
        )}
      </div>
      {!selecting && (
      <div className="flex shrink-0 items-center gap-1.5">
        <span className="text-xs text-muted-foreground">{countLabel}</span>
        <button
          type="button"
          aria-label={tc("refresh")}
          onClick={onRefresh}
          disabled={isFetching}
          className="hidden md:flex size-6 items-center justify-center rounded transition-colors hover:bg-accent disabled:opacity-50"
        >
          <RefreshCw className={cn("size-3.5", (isFetching || isSyncing) && "animate-spin", isSyncing && "text-primary")} />
        </button>
        <ToggleReadingPaneButton />
      </div>
      )}
    </div>
  );
}

/** The list could not be loaded. */
export function ListErrorState({ onRetry }: { onRetry: () => void }) {
  const t = useTranslations("mailList");
  const tc = useTranslations("common");
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 px-4 py-8 text-center">
      <p className="text-sm text-muted-foreground">
        {t("loadFailed")}
      </p>
      <Button variant="outline" size="sm" onClick={onRetry}>
        {tc("retry")}
      </Button>
    </div>
  );
}

/** No rows: a tag without mail, filters that leave nothing, or an empty folder. */
export function ListEmptyState({ isTagView, filtered, inInbox }: { isTagView: boolean; filtered: boolean; inInbox: boolean }) {
  const t = useTranslations("mailList");
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 text-center">
      {isTagView ? (
        <Tag className="size-10 text-muted-foreground/40" strokeWidth={1.25} />
      ) : (
        <Inbox className="size-10 text-muted-foreground/40" strokeWidth={1.25} />
      )}
      <p className="text-sm font-medium text-muted-foreground">
        {isTagView ? t("emptyTag") : filtered ? t("emptyFiltered") : t("emptyFolder")}
      </p>
      {!isTagView && filtered ? (
        <Button
          variant="outline"
          size="sm"
          onClick={() => {
            useUiStore.getState().setListFilters([]);
            useUiStore.getState().setListAssigned(null);
          }}
        >
          {t("clearFilters")}
        </Button>
      ) : (isTagView || inInbox) && (
        <button
          type="button"
          onClick={() => useComposeStore.getState().openCompose()}
          className="inline-flex items-center gap-2 rounded-lg bg-primary px-4 py-2 text-sm font-medium text-primary-foreground hover:bg-primary/90"
        >
          <PenLine className="size-4" />
          {t("compose")}
        </button>
      )}
    </div>
  );
}
