"use client";

import { useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ContextMenu, DropdownMenu } from "radix-ui";
import { toast } from "sonner";
import {
  Check,
  File as FileIcon,
  Loader2,
  FileImage,
  FileSpreadsheet,
  FileText,
  Folder,
  Plus,
  Presentation,
  Tag,
} from "lucide-react";
import { Dialog } from "@/components/ui/Dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Chip } from "@/components/ui/Chip";
import { useCreateTag, useTags } from "@/hooks/useTags";
import { useMediaQuery } from "@/hooks/useMediaQuery";
import { filterTags, offersCreate, TOUCH_QUERY } from "@/components/mail/TagFilterMenu";
import { errorMessage } from "@/lib/apiErrors";
import { tagsForArea, type TagArea } from "@/lib/tagScope";
import { formatFileSize, formatListDate } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { MessageTag } from "@/types/generated/MessageTag";

const TYPE_COLOUR: Record<string, string> = {
  folder: "text-primary",
  docs: "text-blue-600 dark:text-blue-400",
  sheets: "text-emerald-600 dark:text-emerald-400",
  slides: "text-orange-600 dark:text-orange-400",
  pdf: "text-red-600 dark:text-red-400",
  images: "text-violet-600 dark:text-violet-400",
};

export function FileTypeIcon({ type, className }: { type: string; className?: string }) {
  const props = { className: cn("size-4 shrink-0", TYPE_COLOUR[type] ?? "text-muted-foreground", className), "aria-hidden": true };
  switch (type) {
    case "folder":
      return <Folder {...props} />;
    case "docs":
    case "pdf":
      return <FileText {...props} />;
    case "sheets":
      return <FileSpreadsheet {...props} />;
    case "slides":
      return <Presentation {...props} />;
    case "images":
      return <FileImage {...props} />;
    default:
      return <FileIcon {...props} />;
  }
}

/** Bytes as "512 kB", "3.4 MB". */
export function fileSize(n: number): string {
  return formatFileSize(n, [0, 1, 1, 2]);
}

/** Seconds since the epoch as a list date ("14:05", "Mon 14:05", "3 Dec 14:05"). */
export function fileDate(seconds: number): string {
  return formatListDate(new Date(seconds * 1000));
}

/** A name to type: a new folder, or a new name for an item. */
export function NameDialog({
  title,
  label,
  initial = "",
  confirmLabel,
  onSubmit,
  onClose,
  pending = false,
}: {
  title: string;
  label: string;
  initial?: string;
  confirmLabel: string;
  onSubmit: (name: string) => void;
  onClose: () => void;
  pending?: boolean;
}) {
  const tc = useTranslations("common");
  const [name, setName] = useState(initial);
  const submit = (e?: FormEvent) => {
    e?.preventDefault();
    const n = name.trim();
    if (n) onSubmit(n);
  };
  return (
    <Dialog
      title={title}
      onClose={onClose}
      size="sm"
      testId="files-name-dialog"
      footer={
        <>
          <Button variant="outline" onClick={onClose}>
            {tc("cancel")}
          </Button>
          <Button onClick={() => submit()} disabled={!name.trim() || pending}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      <form onSubmit={submit}>
        <label className="text-sm font-medium" htmlFor="files-name-input">
          {label}
        </label>
        <Input
          id="files-name-input"
          className="mt-1.5"
          value={name}
          maxLength={255}
          autoFocus
          onFocus={(e) => {
            // The name without its extension is what one usually changes.
            const dot = e.currentTarget.value.lastIndexOf(".");
            if (dot > 0) e.currentTarget.setSelectionRange(0, dot);
            else e.currentTarget.select();
          }}
          onChange={(e) => setName(e.target.value)}
        />
      </form>
    </Dialog>
  );
}

/**
 * The tag rows of the Files and Notes tag menus, checked when on all the
 * items (`applied`) or some (`partly`). With nothing typed they list the tags
 * used in `area`, tags used nowhere yet and those on the items; typing in the
 * field at the top finds every tag, whichever part of Rave uses it; a name no
 * tag has yet offers "Create tag …", which makes the tag and puts it on the
 * items (unless `allowCreate` is off).
 */
export function TagChecklist({
  area,
  applied,
  partly = new Set<string>(),
  onToggle,
  menu,
  autoFocus = true,
  allowCreate = true,
  choices,
}: {
  area: TagArea;
  applied: Set<string>;
  partly?: Set<string>;
  onToggle: (tag: MessageTag, on: boolean) => void;
  /** The Radix menu the rows are in. */
  menu: "dropdown" | "context";
  /** The field takes the focus when the menu opens (not on touch screens). */
  autoFocus?: boolean;
  /** "Create tag …" for a name no tag has yet. */
  allowCreate?: boolean;
  /** Only these tags, none created (the tags a share lets its recipient set); the user's own are not loaded. */
  choices?: MessageTag[];
}) {
  const tr = useTranslations("tags");
  const { data } = useTags({ enabled: !choices });
  const own = useMemo(() => data?.tags ?? [], [data]);
  const all: MessageTag[] = choices ?? own;
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const touch = useMediaQuery(TOUCH_QUERY);
  const keep = useMemo(() => new Set([...applied, ...partly]), [applied, partly]);
  const needle = query.trim().toLowerCase();
  const shown: MessageTag[] = choices ? choices.filter((x) => x.name.toLowerCase().includes(needle)) : filterTags(tagsForArea(own, area, keep, query), query);
  // Tags used only elsewhere, left out until something is typed.
  const elsewhere = query.trim() || choices ? 0 : all.length - shown.length;
  const createTag = useCreateTag();
  const canCreate = allowCreate && !choices && !!data && offersCreate(own, query);
  const Item = menu === "dropdown" ? DropdownMenu.CheckboxItem : ContextMenu.CheckboxItem;
  const PlainItem = menu === "dropdown" ? DropdownMenu.Item : ContextMenu.Item;
  const Indicator = menu === "dropdown" ? DropdownMenu.ItemIndicator : ContextMenu.ItemIndicator;

  /** Makes the tag typed and puts it on the items; the menu stays open. */
  const create = () => {
    const name = query.trim();
    if (!name || createTag.isPending) return;
    createTag.mutate(
      { name },
      {
        onSuccess: (tag) => {
          setQuery("");
          onToggle(tag, true);
        },
        onError: (err) => toast.error(errorMessage(err)),
      },
    );
  };

  useEffect(() => {
    if (!autoFocus || touch) return;
    // After the menu has put the focus on itself.
    const raf = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(raf);
  }, [autoFocus, touch]);

  return (
    <>
      {(data || choices) && all.length === 0 && !canCreate && (
        <div className="px-2 py-1.5 text-sm text-muted-foreground">{tr("noTagsYet")}</div>
      )}
      {(all.length > 0 || (data && allowCreate)) && (
        <div className="px-1 pb-1">
          <input
            ref={inputRef}
            type="text"
            aria-label={allowCreate ? tr("filterLabel") : tr("findLabel")}
            placeholder={allowCreate ? tr("filterPlaceholder") : tr("findPlaceholder")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") {
                // Into the list.
                e.preventDefault();
                e.stopPropagation();
                e.currentTarget
                  .closest("[role=menu]")
                  ?.querySelector<HTMLElement>("[role=menuitemcheckbox],[role=menuitem]")
                  ?.focus();
              } else if (e.key === "Enter") {
                // The first row: the first tag found, or "Create tag …".
                e.preventDefault();
                e.stopPropagation();
                if (!query.trim()) return;
                if (shown.length > 0) onToggle(shown[0], !applied.has(shown[0].id));
                else if (canCreate) create();
              } else if (e.key !== "Escape" && e.key !== "Tab") {
                // Letters are typed here, not the menu's jump-to-item.
                e.stopPropagation();
              }
            }}
            autoComplete="off"
            spellCheck={false}
            className="h-7 w-full rounded-sm border border-input bg-transparent px-2 text-sm outline-none placeholder:text-muted-foreground focus-visible:ring-1 focus-visible:ring-ring"
            data-testid="tag-menu-find"
          />
        </div>
      )}
      {all.length > 0 && shown.length === 0 && elsewhere === 0 && !canCreate && (
        <div className="px-2 py-1.5 text-sm text-muted-foreground">{tr("noMatches")}</div>
      )}
      {shown.map((tag) => {
        const on = applied.has(tag.id);
        return (
          <Item
            key={tag.id}
            checked={on ? true : partly.has(tag.id) ? "indeterminate" : false}
            onSelect={(e) => {
              e.preventDefault();
              onToggle(tag, !on);
            }}
            className="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-sm outline-none data-[highlighted]:bg-accent"
          >
            <span className="size-2.5 shrink-0 rounded-full" style={{ backgroundColor: tag.color }} aria-hidden />
            <span className="min-w-0 flex-1 truncate">{tag.name}</span>
            <Indicator>
              <Check className="size-3.5 text-primary" />
            </Indicator>
          </Item>
        );
      })}
      {canCreate && (
        <PlainItem
          disabled={createTag.isPending}
          onSelect={(e) => {
            e.preventDefault();
            create();
          }}
          className="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-sm outline-none data-[disabled]:opacity-50 data-[highlighted]:bg-accent"
          data-testid="tag-menu-create"
        >
          <Plus className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
          <span className="min-w-0 flex-1 truncate">{tr("createNamed", { name: query.trim() })}</span>
        </PlainItem>
      )}
      {elsewhere > 0 && (
        <div className="px-2 py-1.5 text-xs text-muted-foreground" data-testid="tags-elsewhere">
          {tr("moreElsewhere", { count: elsewhere })}
        </div>
      )}
    </>
  );
}

/**
 * The tags to put on files or notes or take off (the same list and colours
 * as mail). `applied`: on all the items; `partly`: on some of them.
 */
export function TagMenu({
  area,
  applied,
  partly = new Set<string>(),
  onToggle,
  trigger,
  align = "start",
  choices,
}: {
  area: TagArea;
  applied: Set<string>;
  partly?: Set<string>;
  onToggle: (tag: MessageTag, on: boolean) => void;
  trigger: ReactNode;
  align?: "start" | "end";
  /** Only these tags (`TagChecklist`'s `choices`). */
  choices?: MessageTag[];
}) {
  // Loaded before the menu opens.
  useTags({ enabled: !choices });
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>{trigger}</DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align={align}
          sideOffset={4}
          className="z-50 max-h-72 min-w-48 overflow-y-auto rounded-md border border-border bg-popover p-1 shadow-md"
          data-testid="files-tag-menu"
        >
          <TagChecklist area={area} applied={applied} partly={partly} onToggle={onToggle} menu="dropdown" choices={choices} />
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

/** A file's tags as chips; `onRemove` gives each an ×, `inherited` marks them as the message's. */
export function FileTags({
  tags,
  onRemove,
  onPick,
  inherited = false,
  wide = false,
  className,
}: {
  tags: MessageTag[];
  onRemove?: (tag: MessageTag) => void;
  /** A click on a tag's name (the Files search for it). */
  onPick?: (tag: MessageTag) => void;
  inherited?: boolean;
  /** Where there is room (details, a note): a long name grows to the line's width instead of 8rem. */
  wide?: boolean;
  className?: string;
}) {
  const t = useTranslations("files");
  if (tags.length === 0) return null;
  return (
    <span className={cn("flex min-w-0 flex-wrap items-center gap-1", className)}>
      {tags.map((tag) => (
        <Chip
          key={tag.id}
          variant="muted"
          className={cn(wide ? "min-w-0 max-w-full" : "max-w-32", "text-foreground", inherited && "border border-dashed border-muted-foreground/40 bg-transparent")}
          icon={<Tag className="size-3 shrink-0" style={{ color: tag.color }} aria-hidden />}
          onRemove={onRemove ? () => onRemove(tag) : undefined}
          removeLabel={onRemove ? t("removeTag", { tag: tag.name }) : undefined}
        >
          {onPick ? (
            <button
              type="button"
              className="truncate hover:underline"
              title={t("filterTag", { tag: tag.name })}
              onClick={(e) => {
                e.stopPropagation();
                onPick(tag);
              }}
            >
              {tag.name}
            </button>
          ) : (
            <span className="truncate" title={inherited ? t("inheritedTag", { tag: tag.name }) : tag.name}>
              {tag.name}
            </span>
          )}
        </Chip>
      ))}
      {inherited && <span className="sr-only">{t("inheritedTags")}</span>}
    </span>
  );
}

const KINDS = ["folder", "docs", "sheets", "slides", "pdf", "images", "other"] as const;

/** "Document", "Spreadsheet" … for a `file_type`. */
export function useFileTypeLabel(): (type: string) => string {
  const t = useTranslations("files.types");
  return (type: string) => t((KINDS as readonly string[]).includes(type) ? (type as (typeof KINDS)[number]) : "other");
}

/**
 * Under a list that came a page at a time: how many of how many are shown,
 * and the next page (by the button, or by itself once it scrolls into view).
 */
export function LoadMore({
  shown,
  total,
  hasMore,
  loading,
  onMore,
}: {
  shown: number;
  total: number;
  hasMore: boolean;
  loading: boolean;
  onMore: () => void;
}) {
  const t = useTranslations("files");
  const [sentinel, setSentinel] = useState<HTMLDivElement | null>(null);
  useEffect(() => {
    if (!sentinel || !hasMore || loading || typeof IntersectionObserver === "undefined") return;
    const io = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && onMore());
    io.observe(sentinel);
    return () => io.disconnect();
  }, [sentinel, hasMore, loading, onMore]);
  if (total <= shown && !hasMore) return null;
  return (
    <div ref={setSentinel} className="flex items-center justify-center gap-3 p-3 text-sm text-muted-foreground" data-testid="files-load-more">
      <span aria-live="polite">{t("shownOf", { shown, total })}</span>
      {hasMore && (
        <Button variant="outline" size="sm" onClick={onMore} disabled={loading}>
          {loading && <Loader2 className="size-4 animate-spin" aria-hidden />}
          {t("loadMore")}
        </Button>
      )}
    </div>
  );
}
