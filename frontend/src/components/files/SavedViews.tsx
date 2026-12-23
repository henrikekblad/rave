"use client";

import { useState, type FormEvent, type ReactNode } from "react";
import { ContextMenu, DropdownMenu } from "radix-ui";
import { toast } from "sonner";
import { Bookmark, BookmarkPlus, Loader2, MoreHorizontal, Pencil, RefreshCw, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/Dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { type SavedSearch, useDeleteSavedSearch, useSaveSearch, useSavedSearches, useUpdateSavedSearch } from "@/hooks/useSavedSearches";
import { errorMessage } from "@/lib/apiErrors";
import { FILES_SORTS, type FilesPlace, type FilesSort, sortOfQuery, withSort } from "@/lib/filesPlace";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { NameDialog } from "./parts";

/**
 * Save the Files search as a view: a name, and the order its results come
 * in (`sort:`, kept in the query with its `in:` folder and filters). Views
 * are saved searches of their own kind (`?kind=files`), on every device.
 */
export function SaveViewDialog({ query, onClose, onSaved }: { query: string; onClose: () => void; onSaved?: (query: string) => void }) {
  const t = useTranslations("files.views");
  const tc = useTranslations("common");
  const save = useSaveSearch("files");
  const [name, setName] = useState("");
  const [sort, setSort] = useState<FilesSort | "">(sortOfQuery(query) ?? "");
  const finalQuery = withSort(query, sort || null);
  const valid = name.trim() !== "" && finalQuery.trim() !== "";

  function submit(e?: FormEvent) {
    e?.preventDefault();
    if (!valid || save.isPending) return;
    save.mutate(
      { name: name.trim(), query: finalQuery },
      {
        onSuccess: () => {
          toast.success(t("saved", { name: name.trim() }));
          onSaved?.(finalQuery);
          onClose();
        },
        onError: (err) => toast.error(errorMessage(err)),
      },
    );
  }

  return (
    <Dialog
      title={t("saveTitle")}
      description={t("saveDescription")}
      onClose={onClose}
      size="sm"
      testId="save-view-dialog"
      footer={
        <>
          <Button type="button" variant="outline" size="sm" onClick={onClose}>
            {tc("cancel")}
          </Button>
          <Button type="submit" form="save-view-form" size="sm" disabled={!valid || save.isPending}>
            {save.isPending && <Loader2 className="size-3.5 animate-spin" />}
            {tc("save")}
          </Button>
        </>
      }
    >
      <form id="save-view-form" onSubmit={submit} className="space-y-3">
        <div className="space-y-1.5">
          <Label htmlFor="view-name">{t("name")}</Label>
          <Input id="view-name" value={name} maxLength={100} onChange={(e) => setName(e.target.value)} placeholder={t("namePlaceholder")} autoFocus />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="view-sort">{t("sort")}</Label>
          <select
            id="view-sort"
            value={sort}
            onChange={(e) => setSort(e.target.value as FilesSort | "")}
            className="h-8 w-full rounded-md border border-input bg-background px-2 text-sm"
          >
            <option value="">{t("sorts.relevance")}</option>
            {FILES_SORTS.map((s) => (
              <option key={s} value={s}>
                {t(`sorts.${s}`)}
              </option>
            ))}
          </select>
        </div>
        <p className="break-words text-xs text-muted-foreground">
          {t("search")} <code className="rounded bg-muted px-1 py-0.5 font-mono text-[11px]">{finalQuery}</code>
        </p>
        <p className="text-xs text-muted-foreground">{t("folderHint")}</p>
      </form>
    </Dialog>
  );
}

/** The *Save view* button beside the Files search (once there is a search). */
export function SaveViewButton({ query }: { query: string }) {
  const t = useTranslations("files.views");
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
        aria-label={t("save")}
        title={t("save")}
        data-testid="save-view"
      >
        <BookmarkPlus className="size-4" />
      </button>
      {open && <SaveViewDialog query={query} onClose={() => setOpen(false)} />}
    </>
  );
}

const MENU = "z-50 min-w-48 rounded-md border border-border bg-popover p-1 shadow-md";
const MENU_ITEM = "flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-sm outline-none data-[highlighted]:bg-accent data-[disabled]:pointer-events-none data-[disabled]:opacity-50";

type ViewAction = { key: string; label: string; icon: ReactNode; onSelect: () => void; disabled?: boolean; destructive?: boolean };

/**
 * One saved view of the sidebar: a click opens it; its actions (rename,
 * update to the search shown now, delete) are in the ⋯ menu (shown on
 * hover and focus), the context menu (right-click, a long press) and
 * Shift+F10.
 */
function SavedViewRow({
  view,
  active,
  actions,
  onOpen,
  itemClass,
  activeClass,
}: {
  view: SavedSearch;
  active: boolean;
  actions: ViewAction[];
  onOpen: () => void;
  itemClass: string;
  activeClass: string;
}) {
  const tf = useTranslations("files");
  const [menuOpen, setMenuOpen] = useState(false);
  const label = tf("actionsFor", { name: view.name });
  return (
    <li className="group relative">
      <ContextMenu.Root>
        <ContextMenu.Trigger asChild>
          <button
            type="button"
            onClick={onOpen}
            onKeyDown={(e) => {
              if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
                e.preventDefault();
                setMenuOpen(true);
              }
            }}
            aria-keyshortcuts="Shift+F10"
            className={cn(itemClass, "pr-8", active && activeClass)}
            aria-current={active ? "page" : undefined}
            title={view.query}
          >
            <Bookmark className="size-4 shrink-0 text-muted-foreground" aria-hidden />
            <span className="min-w-0 truncate">{view.name}</span>
          </button>
        </ContextMenu.Trigger>
        <ContextMenu.Portal>
          <ContextMenu.Content className={MENU} data-testid="files-view-context-menu">
            {actions.map((a) => (
              <ContextMenu.Item key={a.key} onSelect={a.onSelect} disabled={a.disabled} className={cn(MENU_ITEM, a.destructive && "text-destructive")}>
                {a.icon}
                {a.label}
              </ContextMenu.Item>
            ))}
          </ContextMenu.Content>
        </ContextMenu.Portal>
      </ContextMenu.Root>
      <DropdownMenu.Root open={menuOpen} onOpenChange={setMenuOpen}>
        <DropdownMenu.Trigger asChild>
          <button
            type="button"
            aria-label={label}
            title={label}
            className="absolute top-1/2 right-1 -translate-y-1/2 rounded p-0.5 text-muted-foreground opacity-0 group-hover:opacity-100 hover:bg-accent hover:text-foreground focus-visible:opacity-100 data-[state=open]:opacity-100 [@media(hover:none)]:opacity-100"
            data-testid="files-view-actions"
          >
            <MoreHorizontal className="size-3.5" />
          </button>
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content align="end" sideOffset={4} className={MENU}>
            {actions.map((a) => (
              <DropdownMenu.Item key={a.key} onSelect={a.onSelect} disabled={a.disabled} className={cn(MENU_ITEM, a.destructive && "text-destructive")}>
                {a.icon}
                {a.label}
              </DropdownMenu.Item>
            ))}
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
    </li>
  );
}

/**
 * The saved views in the Files sidebar: a click opens the search; each
 * view can be renamed, set to the search shown now (`place`, when it is a
 * search) or deleted.
 */
export function SavedViewsList({ place, onPlace, itemClass, activeClass }: { place: FilesPlace; onPlace: (p: FilesPlace) => void; itemClass: string; activeClass: string }) {
  const t = useTranslations("files.views");
  const tf = useTranslations("files");
  const tc = useTranslations("common");
  const { data } = useSavedSearches("files");
  const update = useUpdateSavedSearch("files");
  const remove = useDeleteSavedSearch("files");
  const [renaming, setRenaming] = useState<SavedSearch | null>(null);
  const views = data ?? [];
  if (views.length === 0) return null;
  const current = place.kind === "search" ? place.query.trim() : "";
  const onError = (err: unknown) => toast.error(errorMessage(err));
  const actionsOf = (v: SavedSearch): ViewAction[] => [
    { key: "rename", label: tc("rename"), icon: <Pencil className="size-4" />, onSelect: () => setRenaming(v) },
    {
      key: "update",
      label: t("updateQuery"),
      icon: <RefreshCw className="size-4" />,
      disabled: current === "" || current === v.query,
      onSelect: () => update.mutate({ id: v.id, query: current }, { onSuccess: () => toast.success(t("updated", { name: v.name })), onError }),
    },
    { key: "delete", label: tc("delete"), icon: <Trash2 className="size-4" />, destructive: true, onSelect: () => remove.mutate(v.id, { onError }) },
  ];
  return (
    <>
      <div aria-hidden className="my-2 h-px bg-border" />
      <p className="px-2 pb-1 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">{t("title")}</p>
      <ul className="space-y-0.5" aria-label={t("title")} data-testid="files-views">
        {views.map((v) => (
          <SavedViewRow
            key={v.id}
            view={v}
            active={place.kind === "search" && place.query === v.query}
            actions={actionsOf(v)}
            onOpen={() => onPlace({ kind: "search", query: v.query })}
            itemClass={itemClass}
            activeClass={activeClass}
          />
        ))}
      </ul>
      {renaming && (
        <NameDialog
          title={tf("renameTitle", { name: renaming.name })}
          label={t("name")}
          initial={renaming.name}
          confirmLabel={tc("rename")}
          pending={update.isPending}
          onClose={() => setRenaming(null)}
          onSubmit={(name) =>
            name === renaming.name ? setRenaming(null) : update.mutate({ id: renaming.id, name: name.slice(0, 100) }, { onSuccess: () => setRenaming(null), onError })
          }
        />
      )}
    </>
  );
}
