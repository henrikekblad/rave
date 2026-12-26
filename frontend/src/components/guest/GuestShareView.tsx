"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { Archive, ArrowLeft, Check, ChevronRight, Download, Eye, EyeOff, FolderOpen, Info, LayoutGrid, List, Loader2, Search, SlidersHorizontal, Sparkles, Tag, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Sheet } from "@/components/ui/Sheet";
import { ResizeHandle } from "@/components/shared/ResizeHandle";
import { FileTable, type FileAction, type RowMenu } from "@/components/files/FileTable";
import { FileGrid } from "@/components/files/FileGrid";
import { FilePreviewPane } from "@/components/files/FilePreviewPane";
import { FileViewer } from "@/components/files/FilePreview";
import { useFileNav } from "@/components/files/DetailsNav";
import { DETAIL_MIN, DetailsButton, PANE_LIST_MIN, PreviewPaneButton, useFilesPanes } from "@/components/files/panes";
import { SelectionBar } from "@/components/files/SelectionBar";
import { SortMenu } from "@/components/files/SortMenu";
import { sharedContentUrl } from "@/hooks/useFileSharing";
import { useNewInShare, useSetSeen, useShareMarks, useToggleShareTag } from "@/hooks/useExternalPeople";
import { checkGuestZip, guestFileUrls, guestZipPath, guestZipUrl, searching, useGuestFilters, useGuestItems, useGuestSearch } from "@/hooks/useGuestShare";
import { useIsMobile } from "@/hooks/useIsMobile";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { FileEntry, SharedEntry, SharedWithMeEntry } from "@/types/files";
import type { MessageTag } from "@/types/generated/MessageTag";
import { EMPTY_SEARCH, type GuestItem, type GuestSearch, type GuestSort } from "@/types/guestShare";
import { GuestFileDetails } from "./GuestFileDetails";
import { saveLink, toFileEntry } from "./guestEntry";
import { useGuestViewPrefs } from "./guestPrefs";

/**
 * Inside a share, as a person outside Rave sees it: Files itself, read
 * only. The Files list or grid with thumbnails (sorting, selecting, the ⋯
 * and right-click menus), the Files preview pane beside it and the Files
 * viewer over it (← → through the list), the Files details (with the
 * document fields the share shows and the file's text), search across the
 * whole share with its filters, and downloads of a file, a selection or a
 * folder (a zip). Nothing of the owner's Files changes but the tags the
 * share lets them set.
 */
export function GuestShareView({
  entry,
  folder,
  onFolder,
  onBack,
  backLabel,
  prefsKey,
  startNew,
}: {
  entry: SharedWithMeEntry;
  folder: number | null;
  onFolder: (id: number | null) => void;
  onBack: () => void;
  backLabel: string;
  /** Whose list and sort choices these are (their address). */
  prefsKey: string;
  /** Open on *New since last visit* (the daily mail's link). */
  startNew?: boolean;
}) {
  const t = useTranslations("guest");
  const tv = useTranslations("guest.view");
  const tf = useTranslations("files");
  const tc = useTranslations("common");
  const isMobile = useIsMobile();
  const share = entry.id;
  const isFolder = entry.item.kind === "folder";
  const urls = useMemo(() => guestFileUrls(share), [share]);
  const [prefs, setPrefs] = useGuestViewPrefs(prefsKey);
  // The details and the preview pane as in Files (the same settings in this browser).
  const { wide, detailWidth, getDetailWidth, resizeDetail, previewPane, togglePreviewPane, paneListWidth, getPaneListWidth, resizePaneList, showDetails, setShowDetails, listRef, detailRef } = useFilesPanes();
  const paneOn = previewPane && wide && !isMobile;
  const [onlyNew, setOnlyNew] = useState(!!startNew && entry.item.kind === "folder");
  const [search, setSearch] = useState<GuestSearch>(EMPTY_SEARCH);
  const [typed, setTyped] = useState("");
  const [showFilters, setShowFilters] = useState(false);
  const [searchSort, setSearchSort] = useState<{ sort: GuestSort; order: "asc" | "desc" } | null>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [preview, setPreview] = useState<number | null>(null);
  // A phone's details sheet.
  const [detailsId, setDetailsId] = useState<number | null>(null);
  const [zipping, setZipping] = useState(false);

  const listing = useGuestItems(share, folder, prefs.sort, prefs.order);
  const marks = useShareMarks(share, isFolder ? folder : null);
  const fresh = useNewInShare(share, onlyNew);
  const inSearch = searching(search);
  const found = useGuestSearch(share, search, searchSort?.sort ?? null, searchSort?.order ?? "asc");
  const filters = useGuestFilters(share);
  const setSeen = useSetSeen();
  const toggleTag = useToggleShareTag();

  // Typing searches after a pause.
  useEffect(() => {
    const id = setTimeout(() => setSearch((s) => (s.q === typed ? s : { ...s, q: typed })), 300);
    return () => clearTimeout(id);
  }, [typed]);
  // A new place starts without a selection.
  const place = `${share}:${folder}:${onlyNew}:${inSearch}`;
  const [selectionPlace, setSelectionPlace] = useState(place);
  if (selectionPlace !== place) {
    setSelectionPlace(place);
    setSelected(new Set());
  }

  const allowedTags: MessageTag[] = useMemo(() => (marks.data?.allowed_tags ?? []).map((x) => ({ ...x, keyword: "" })), [marks.data]);
  const tagsOf = useCallback(
    (id: number) => {
      const on = new Set(marks.data?.tags[String(id)] ?? []);
      return allowedTags.filter((x) => on.has(x.id));
    },
    [marks.data, allowedTags],
  );
  const rows: (SharedEntry & Partial<GuestItem>)[] = useMemo(
    () => (inSearch ? (found.data?.items ?? []) : onlyNew ? (fresh.data?.items ?? []) : (listing.data?.items ?? [])),
    [inSearch, onlyNew, found.data, fresh.data, listing.data],
  );
  const loading = inSearch ? found.isLoading : onlyNew ? fresh.isLoading : listing.isLoading;
  const items = useMemo(() => rows.map((r) => toFileEntry(r, tagsOf(r.id))), [rows, tagsOf]);
  const newIds = new Set(onlyNew ? rows.map((r) => r.id) : (marks.data?.new ?? []));
  const seenIds = new Set(marks.data?.seen ?? []);
  const fieldsShown = listing.data?.fields ?? filters.data?.fields ?? false;
  const files = items.filter((i) => i.kind === "file");
  const selectedItems = items.filter((i) => selected.has(i.id));
  const crumbs = listing.data?.path ?? [];
  const markSeen = (ids: number[], seen = true) => {
    if (ids.length > 0) setSeen.mutate({ share, fileIds: ids, seen });
  };
  const seenOnShow = (id: number) => {
    if (newIds.has(id)) markSeen([id]);
  };

  const open = (item: FileEntry) => {
    if (item.kind === "folder") {
      setSearch(EMPTY_SEARCH);
      setTyped("");
      setOnlyNew(false);
      onFolder(item.id);
    } else setPreview(item.id);
  };

  const download = (item: FileEntry) => {
    saveLink(sharedContentUrl(share, item.id), item.name);
    if (newIds.has(item.id)) markSeen([item.id]);
  };

  /** A zip of these items (or a folder): asked first, so a refusal is said here, then saved. */
  const downloadZip = async (pick: { files: number[] } | { folder: number | null }) => {
    const path = guestZipPath(share, pick);
    setZipping(true);
    try {
      const check = await checkGuestZip(path);
      saveLink(guestZipUrl(path), check.name);
      if ("files" in pick) markSeen(pick.files.filter((id) => newIds.has(id) && items.find((i) => i.id === id)?.kind === "file"));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setZipping(false);
    }
  };

  const setTag = (file: number) => (x: MessageTag, on: boolean) =>
    toggleTag.mutate({ share, tag: x.id, file, on }, { onError: (e) => toast.error(errorMessage(e)) });

  /** A file's details instead of the one shown (the row selected, scrolled to; on a phone the sheet). */
  const showFile = (id: number) => {
    if (isMobile) {
      setDetailsId(id);
      return;
    }
    setSelected((s) => (s.size === 1 && s.has(id) ? s : new Set([id])));
    requestAnimationFrame(() => document.querySelector(`[data-file-id="${id}"]`)?.scrollIntoView?.({ block: "nearest" }));
  };

  const showInfo = (item: FileEntry) => {
    if (isMobile) setDetailsId(item.id);
    else {
      setSelected(new Set([item.id]));
      setShowDetails(true);
    }
  };

  const actionsFor = (item: FileEntry): FileAction[] => {
    const info = { key: "details", label: tf("details.title"), icon: <Info className="size-4" />, onSelect: () => showInfo(item) };
    if (item.kind === "folder") {
      return [
        { key: "open", label: tv("open"), icon: <FolderOpen className="size-4" />, onSelect: () => open(item) },
        { key: "zip", label: tv("downloadZip"), icon: <Archive className="size-4" />, onSelect: () => void downloadZip({ files: [item.id] }) },
        info,
      ];
    }
    const seen = seenIds.has(item.id);
    const has = new Set(item.tags.map((x) => x.id));
    return [
      { key: "preview", label: tf("preview"), icon: <Eye className="size-4" />, onSelect: () => setPreview(item.id) },
      { key: "download", label: t("download"), icon: <Download className="size-4" />, onSelect: () => download(item) },
      info,
      {
        key: "seen",
        label: seen ? t("markUnseen") : t("markSeen"),
        icon: seen ? <EyeOff className="size-4" /> : <Check className="size-4" />,
        onSelect: () => markSeen([item.id], !seen),
      },
      ...allowedTags.map((x) => ({
        key: `tag-${x.id}`,
        label: has.has(x.id) ? t("removeTag", { tag: x.name }) : t("addTag", { tag: x.name }),
        icon: <Tag className="size-4" style={{ color: x.color }} />,
        onSelect: () => setTag(item.id)(x, !has.has(x.id)),
      })),
    ];
  };

  const selectedFiles = () => selectedItems.filter((i) => i.kind === "file").map((i) => i.id);
  const selectionActions = (): FileAction[] => [
    { key: "zip", label: tv("downloadZip"), icon: <Archive className="size-4" />, onSelect: () => void downloadZip({ files: [...selected] }) },
    { key: "seen", label: t("markSeen"), icon: <Check className="size-4" />, onSelect: () => markSeen(selectedFiles()) },
  ];

  const menuFor = (item: FileEntry): RowMenu =>
    selected.has(item.id) && selected.size > 1
      ? { label: tf("selectionActions"), heading: tf("selected", { count: selected.size }), actions: selectionActions() }
      : { label: tf("actionsFor", { name: item.name }), actions: actionsFor(item) };

  const badge = (item: FileEntry) =>
    newIds.has(item.id) && item.kind === "file" ? (
      <span className="shrink-0 rounded bg-primary px-1.5 py-0.5 text-[10px] font-semibold uppercase text-primary-foreground" data-testid="guest-new-badge">
        {t("new")}
      </span>
    ) : null;

  const sortProps = inSearch
    ? { sort: searchSort?.sort, order: searchSort?.order, onSort: (sort: GuestSort, order: "asc" | "desc") => setSearchSort({ sort, order }) }
    : onlyNew
      ? {}
      : { sort: prefs.sort, order: prefs.order, onSort: (sort: GuestSort, order: "asc" | "desc") => setPrefs({ ...prefs, sort, order }) };

  const thumbUrl = urls.thumb;
  const common = {
    items,
    isMobile,
    selected,
    onSelect: (ids: Set<number>) => setSelected(ids),
    onOpen: open,
    actionsFor,
    label: entry.item.name,
    dropOnFolders: false,
    menuFor,
    badge,
    thumbUrl,
  };

  const single = selected.size === 1 ? [...selected][0] : null;
  // The folder open (not in search or New, which span the share): its details when nothing is selected.
  const here = inSearch || onlyNew ? null : (folder ?? entry.item.id);
  const detailsFor = showDetails && !isMobile ? (single ?? here) : null;
  const nav = useFileNav({
    items,
    // With the preview pane, j and k step without the details too.
    current: isMobile ? detailsId : (detailsFor ?? (paneOn ? single : null)),
    go: showFile,
    keys: preview === null,
  });
  /** Where an item is, from the share's item down. */
  const whereOf = (id: number): string => {
    const row = rows.find((r) => r.id === id);
    if (row) {
      if (inSearch) return [entry.item.name, ...(row.path ? row.path.split("/") : [])].join(" / ");
      if (onlyNew) return entry.item.name;
      return crumbs.length ? crumbs.map((c) => c.name).join(" / ") : entry.item.name;
    }
    // The folder open: the folders above it, or who shared it.
    const above = crumbs.slice(0, -1).map((c) => c.name);
    return above.length ? above.join(" / ") : t("sharedBy", { who: entry.owner });
  };
  const details = (id: number, more: { onClose?: () => void; className?: string }) => (
    <GuestFileDetails
      key={id}
      share={share}
      id={id}
      where={whereOf(id)}
      tags={tagsOf(id)}
      allowedTags={allowedTags}
      onTag={setTag(id)}
      onDownload={download}
      nav={nav}
      {...more}
    />
  );
  const filtered = search.from || search.to || search.correspondent || search.type || search.tag;
  // The selection's actions as icons where the list is narrow (a phone, beside the preview pane).
  const narrowBar = isMobile || paneOn;

  return (
    <div className="flex min-h-0 flex-1" data-testid="guest-share">
      <section
        ref={listRef}
        // Beside the preview pane: its kept width, narrower when the window has no room for the preview pane's narrowest.
        className={cn("relative flex min-h-0 flex-col", paneOn ? "shrink" : "min-w-0 flex-1")}
        style={paneOn ? { width: paneListWidth, minWidth: PANE_LIST_MIN } : undefined}
        aria-label={entry.item.name}
      >
        <header className="flex min-h-14 flex-wrap items-center gap-1 border-b border-border px-2 py-2 sm:px-4">
          <Button variant="ghost" size={isMobile ? "icon" : "sm"} onClick={onBack} aria-label={isMobile ? backLabel : undefined} data-testid="guest-back">
            <ArrowLeft className="size-4" />
            {!isMobile && backLabel}
          </Button>
          <nav className="flex min-w-0 flex-1 items-center gap-1 text-sm" aria-label={t("path")} data-testid="guest-path">
            <button type="button" className="truncate font-medium hover:underline" onClick={() => onFolder(null)}>
              {entry.item.name}
            </button>
            {!onlyNew &&
              !inSearch &&
              crumbs.slice(1).map((c) => (
                <span key={c.id} className="flex min-w-0 items-center gap-1">
                  <ChevronRight className="size-3 shrink-0 text-muted-foreground" />
                  <button type="button" className="truncate hover:underline" onClick={() => onFolder(c.id)}>
                    {c.name}
                  </button>
                </span>
              ))}
          </nav>
          {!onlyNew && (
            <SortMenu
              sort={inSearch ? (searchSort?.sort ?? null) : prefs.sort}
              order={inSearch ? (searchSort?.order ?? "asc") : prefs.order}
              sorts={fieldsShown ? ["name", "modified", "date", "size", "type"] : ["name", "modified", "size", "type"]}
              unsorted={tv("bestMatch")}
              onSort={(sort, order) => (inSearch ? setSearchSort({ sort, order }) : setPrefs({ ...prefs, sort, order }))}
            />
          )}
          <div className="flex items-center gap-1" role="group" aria-label={tf("view.label")}>
            <Button
              variant={prefs.view === "list" ? "secondary" : "ghost"}
              size="icon-sm"
              aria-pressed={prefs.view === "list"}
              aria-label={tf("view.list")}
              title={tf("view.list")}
              onClick={() => setPrefs({ ...prefs, view: "list" })}
              data-testid="guest-view-list"
            >
              <List className="size-4" />
            </Button>
            <Button
              variant={prefs.view === "grid" ? "secondary" : "ghost"}
              size="icon-sm"
              aria-pressed={prefs.view === "grid"}
              aria-label={tf("view.grid")}
              title={tf("view.grid")}
              onClick={() => setPrefs({ ...prefs, view: "grid" })}
              data-testid="guest-view-grid"
            >
              <LayoutGrid className="size-4" />
            </Button>
          </div>
          {wide && !isMobile && <PreviewPaneButton on={previewPane} onToggle={togglePreviewPane} />}
          {!isMobile && <DetailsButton on={showDetails} onToggle={() => setShowDetails((v) => !v)} />}
        </header>

        {/* The selection bar lies over the search row, so the list does not move when a row is selected. */}
        <div className="relative border-b border-border px-2 py-2 sm:px-4">
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative min-w-40 flex-1">
              <Search className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden />
              <Input
                type="search"
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                placeholder={tv("searchIn", { name: entry.item.name })}
                aria-label={tv("search")}
                className="pl-8"
                data-testid="guest-search"
              />
            </div>
            <Button
              variant={showFilters || filtered ? "secondary" : "outline"}
              size="sm"
              aria-expanded={showFilters}
              aria-label={narrowBar ? tv("filters") : undefined}
              title={narrowBar ? tv("filters") : undefined}
              onClick={() => setShowFilters((v) => !v)}
              data-testid="guest-filters-toggle"
            >
              <SlidersHorizontal className="size-4" />
              {!narrowBar && tv("filters")}
            </Button>
            {isFolder && !inSearch && (
              <Button
                variant={onlyNew ? "default" : "outline"}
                size="sm"
                aria-pressed={onlyNew}
                aria-label={narrowBar ? t("newSinceLastVisit") : undefined}
                title={narrowBar ? t("newSinceLastVisit") : undefined}
                onClick={() => setOnlyNew((v) => !v)}
                data-testid="guest-only-new"
              >
                <Sparkles className="size-4" />
                {!narrowBar && t("newSinceLastVisit")}
              </Button>
            )}
            {newIds.size > 0 && !inSearch && (
              <Button
                variant="ghost"
                size="sm"
                aria-label={narrowBar ? t("markAllSeen") : undefined}
                title={narrowBar ? t("markAllSeen") : undefined}
                disabled={setSeen.isPending}
                onClick={() => markSeen([...newIds])}
              >
                <Check className="size-4" />
                {!narrowBar && t("markAllSeen")}
              </Button>
            )}
            {isFolder && !inSearch && !onlyNew && (
              <Button
                variant="ghost"
                size="sm"
                aria-label={narrowBar ? tv("downloadFolder") : undefined}
                title={narrowBar ? tv("downloadFolder") : undefined}
                disabled={zipping}
                onClick={() => void downloadZip({ folder })}
                data-testid="guest-download-folder"
              >
                {zipping ? <Loader2 className="size-4 animate-spin" /> : <Archive className="size-4" />}
                {!narrowBar && tv("downloadFolder")}
              </Button>
            )}
          </div>
          {showFilters && (
            <SearchFilters
              value={search}
              onChange={setSearch}
              fields={filters.data?.fields ?? false}
              correspondents={filters.data?.correspondents ?? []}
              types={filters.data?.types ?? []}
              tags={allowedTags}
            />
          )}
          {selected.size > 0 && (
            <SelectionBar
              testId="guest-selection-bar"
              count={selected.size}
              total={items.length}
              narrow={narrowBar}
              onClear={() => setSelected(new Set())}
              onSelectAll={() => setSelected(new Set(items.map((i) => i.id)))}
            >
              {selectedFiles().length > 0 && (
                <Button variant="ghost" size={narrowBar ? "icon-sm" : "sm"} aria-label={t("markSeen")} title={narrowBar ? t("markSeen") : undefined} onClick={() => markSeen(selectedFiles())}>
                  <Check className="size-4" />
                  {!narrowBar && t("markSeen")}
                </Button>
              )}
              <Button
                variant="ghost"
                size={narrowBar ? "icon-sm" : "sm"}
                disabled={zipping}
                aria-label={tv("downloadZip")}
                title={narrowBar ? tv("downloadZip") : undefined}
                onClick={() => void downloadZip({ files: [...selected] })}
                data-testid="guest-download-zip"
              >
                {zipping ? <Loader2 className="size-4 animate-spin" /> : <Download className="size-4" />}
                {!narrowBar && tv("downloadZip")}
              </Button>
            </SelectionBar>
          )}
        </div>

        {inSearch && found.data && (
          <p className="px-2 pt-2 text-xs text-muted-foreground sm:px-4" data-testid="guest-search-count">
            {found.data.total > found.data.items.length ? tv("resultsCut", { shown: found.data.items.length, total: found.data.total }) : tv("results", { count: found.data.total })}
          </p>
        )}

        <div className="min-h-0 flex-1 overflow-y-auto" data-testid="guest-files">
          {loading ? (
            <Loader2 className="mx-auto mt-8 size-6 animate-spin text-muted-foreground" />
          ) : items.length === 0 ? (
            <p className="p-4 text-sm text-muted-foreground">{inSearch ? tf("noResults") : onlyNew ? t("nothingNew") : t("emptyFolder")}</p>
          ) : prefs.view === "grid" ? (
            <FileGrid {...common} />
          ) : (
            <FileTable {...common} {...sortProps} showPath={inSearch} />
          )}
        </div>
      </section>

      {paneOn && (
        <>
          <ResizeHandle getSize={getPaneListWidth} setSize={resizePaneList} />
          <FilePreviewPane selection={selectedItems} detailsShown={detailsFor !== null} suspended={preview !== null} urls={urls} onShow={seenOnShow} onExpand={(file) => setPreview(file.id)} />
        </>
      )}
      {showDetails && !isMobile && (
        <>
          <ResizeHandle reverse getSize={getDetailWidth} setSize={resizeDetail} />
          <aside
            ref={detailRef}
            className={cn("min-w-0 border-l border-border bg-background", paneOn ? "shrink" : "shrink-0")}
            style={{ width: detailWidth, minWidth: paneOn ? DETAIL_MIN : undefined }}
            aria-label={tf("details.title")}
            data-testid="files-details-pane"
          >
            {detailsFor !== null ? (
              details(detailsFor, { onClose: () => setShowDetails(false), className: "h-full" })
            ) : (
              <div className="p-4">
                <div className="flex items-center justify-between gap-2">
                  <h2 className="text-sm font-semibold">{tf("details.title")}</h2>
                  <Button variant="ghost" size="icon-sm" aria-label={tc("close")} onClick={() => setShowDetails(false)}>
                    <X className="size-4" />
                  </Button>
                </div>
                <p className="mt-3 text-sm text-muted-foreground">{tf("details.pick")}</p>
              </div>
            )}
          </aside>
        </>
      )}
      {isMobile && detailsId !== null && (
        <Sheet open onClose={() => setDetailsId(null)} title={tf("details.title")} testId="file-details-sheet" className="max-h-[85dvh]">
          {details(detailsId, {})}
        </Sheet>
      )}

      {preview !== null && files.length > 0 && (
        <FileViewer
          files={files}
          initial={preview}
          urls={urls}
          onClose={() => setPreview(null)}
          onShow={(id) => {
            seenOnShow(id);
            // The details follow the file shown (desktop), so they are on it when the viewer closes.
            if (!isMobile) showFile(id);
          }}
        />
      )}
    </div>
  );
}

/** Search filters: the date (the document date where the share shows it), correspondent and type, and its tags. */
function SearchFilters({
  value,
  onChange,
  fields,
  correspondents,
  types,
  tags,
}: {
  value: GuestSearch;
  onChange: (s: GuestSearch) => void;
  fields: boolean;
  correspondents: string[];
  types: string[];
  tags: MessageTag[];
}) {
  const tv = useTranslations("guest.view");
  const td = useTranslations("files.document");
  const set = (k: keyof GuestSearch) => (v: string) => onChange({ ...value, [k]: v });
  const select = "block h-8 rounded-md border bg-background px-2 text-sm";
  return (
    <div className="mt-2 flex flex-wrap items-end gap-3 rounded-md border border-border p-2 text-sm" data-testid="guest-filters">
      <label className="space-y-0.5">
        <span className="block text-xs text-muted-foreground">{fields ? tv("dateFrom") : tv("modifiedFrom")}</span>
        <Input type="date" className="h-8" value={value.from} onChange={(e) => set("from")(e.target.value)} data-testid="guest-filter-from" />
      </label>
      <label className="space-y-0.5">
        <span className="block text-xs text-muted-foreground">{fields ? tv("dateTo") : tv("modifiedTo")}</span>
        <Input type="date" className="h-8" value={value.to} onChange={(e) => set("to")(e.target.value)} data-testid="guest-filter-to" />
      </label>
      {fields && correspondents.length > 0 && (
        <label className="space-y-0.5">
          <span className="block text-xs text-muted-foreground">{td("correspondent")}</span>
          <select className={select} value={value.correspondent} onChange={(e) => set("correspondent")(e.target.value)} data-testid="guest-filter-correspondent">
            <option value="">{tv("any")}</option>
            {correspondents.map((c) => (
              <option key={c} value={c}>
                {c}
              </option>
            ))}
          </select>
        </label>
      )}
      {fields && types.length > 0 && (
        <label className="space-y-0.5">
          <span className="block text-xs text-muted-foreground">{td("type")}</span>
          <select className={select} value={value.type} onChange={(e) => set("type")(e.target.value)} data-testid="guest-filter-type">
            <option value="">{tv("any")}</option>
            {types.map((c) => (
              <option key={c} value={c}>
                {c}
              </option>
            ))}
          </select>
        </label>
      )}
      {tags.length > 0 && (
        <label className="space-y-0.5">
          <span className="block text-xs text-muted-foreground">{tv("tag")}</span>
          <select className={select} value={value.tag} onChange={(e) => set("tag")(e.target.value)} data-testid="guest-filter-tag">
            <option value="">{tv("any")}</option>
            {tags.map((x) => (
              <option key={x.id} value={x.id}>
                {x.name}
              </option>
            ))}
          </select>
        </label>
      )}
      {(value.from || value.to || value.correspondent || value.type || value.tag) && (
        <Button variant="ghost" size="sm" onClick={() => onChange({ ...value, from: "", to: "", correspondent: "", type: "", tag: "" })}>
          <X className="size-4" />
          {tv("clearFilters")}
        </Button>
      )}
    </div>
  );
}
