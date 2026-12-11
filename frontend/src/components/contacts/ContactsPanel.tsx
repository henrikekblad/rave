"use client";

import { useState, useCallback, useMemo, useRef, useEffect } from "react";
import {
  Search,
  UserPlus,
  Users,
  Loader2,
  FolderPlus,
  Upload,
  Download,
  Pencil,
  Trash2,
  ChevronLeft,
  Star,
  X,
  GitMerge,
} from "lucide-react";
import { useIsMobile } from "@/hooks/useIsMobile";
import { useVirtualizer } from "@tanstack/react-virtual";
import { INDEX_LETTERS, displayName, filterContacts, indexContacts, secondLine, useAllContacts } from "@/hooks/useAllContacts";
import { LetterBubble, LetterRail } from "@/components/contacts/LetterRail";
import { ContactMasonry } from "@/components/contacts/ContactMasonry";
import { DemoLocked, LOCKED_CLASS } from "@/components/shared/DemoLocked";
import { Button } from "@/components/ui/button";
import { Chip } from "@/components/ui/Chip";
import { apiDownload } from "@/lib/api";
import {
  useCreateContact,
  useDeleteContact,
  useImportContacts,
  useContactBooks,
} from "@/hooks/useContacts";
import {
  BookIcon,
  SourceBadge,
  bookLabel,
  inSource,
  readGroupFilter,
  readSourceFilter,
  storeGroupFilter,
  storeSourceFilter,
  useBookTitle,
  type GroupFilter,
  type SourceFilter,
} from "@/components/contacts/ContactSource";
import {
  useContactGroups,
  useCreateGroup,
  useDeleteGroup,
  useUpdateGroup,
  useGroupMembers,
} from "@/hooks/useContactGroups";
import { ContactCard, InitialsAvatar, photoOf } from "@/components/contacts/ContactCard";
import { ContactDialog } from "@/components/contacts/ContactDialog";
import { GroupDialog } from "@/components/contacts/GroupDialog";
import { DuplicatesView } from "@/components/contacts/DuplicatesView";
import { ContactMenu, ManualMerge, MergeWithPicker, isCard } from "@/components/contacts/ManualMerge";
import { useDuplicateCount } from "@/hooks/useContactMerge";
import { useUiStore } from "@/stores/useUiStore";
import { createFadeSlideVariants } from "@/lib/motion/variants";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import type { Contact, ContactBook } from "@/types/contact";
import { useTranslations } from "@/lib/i18n";
import { useServerCapability } from "@/hooks/usePgp";
import { TabDrawer } from "@/components/shared/TabDrawer";

export function ContactsPanel() {
  const t = useTranslations("contacts");
  const tc = useTranslations("common");
  const ts = useTranslations("search");
  const [search, setSearch] = useState("");
  const searchRef = useRef<HTMLInputElement>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [groupDialogOpen, setGroupDialogOpen] = useState(false);
  const [editingGroup, setEditingGroup] = useState<{
    id: string;
    name: string;
  } | null>(null);
  const [selectedContact, setSelectedContact] = useState<Contact | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const panelTransition = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "x"), [effectiveAnimationMode]);
  const isMobile = useIsMobile();

  const { data: everyone, isLoading, error } = useAllContacts();
  const createContact = useCreateContact();
  const deleteContact = useDeleteContact();
  const importContacts = useImportContacts();

  const { data: groupsData } = useContactGroups();
  const groups = useMemo(() => groupsData?.groups ?? [], [groupsData]);
  const createGroup = useCreateGroup();
  const updateGroup = useUpdateGroup();
  const deleteGroup = useDeleteGroup();
  // The group filter (everyone, the starred, or a group), remembered on this
  // device as the source is; a group that is gone shows everyone.
  const [storedGroup, setStoredGroup] = useState<GroupFilter>(readGroupFilter);
  const chooseGroup = useCallback((next: GroupFilter) => {
    setStoredGroup(next);
    storeGroupFilter(next);
  }, []);
  const setActiveGroupId = useCallback((id: string | null) => chooseGroup(id ? { group: id } : null), [chooseGroup]);
  const storedGroupId = storedGroup && storedGroup !== "favorites" ? storedGroup.group : null;
  const activeGroupId = storedGroupId && (!groupsData || groups.some((g) => g.id === storedGroupId)) ? storedGroupId : null;
  const { data: groupMembersData } = useGroupMembers(activeGroupId);

  // Where contacts are kept: Rave itself or an address book. The choice is
  // remembered on this device; a book that is gone shows everyone.
  const { data: booksData } = useContactBooks();
  const books = useMemo(() => booksData ?? [], [booksData]);
  const bookById = useMemo(() => new Map<number, ContactBook>(books.map((b) => [b.id, b])), [books]);
  const bookTitle = useBookTitle();
  const [storedSource, setStoredSource] = useState<SourceFilter>(readSourceFilter);
  const source: SourceFilter =
    booksData && (books.length === 0 || (typeof storedSource === "number" && !bookById.has(storedSource))) ? "all" : storedSource;
  const chooseSource = useCallback((next: SourceFilter) => {
    setStoredSource(next);
    storeSourceFilter(next);
  }, []);

  // Sorted and indexed once per load; the search and the group only filter.
  const indexed = useMemo(() => indexContacts(everyone ?? []), [everyone]);
  const totalCount = indexed.length;
  // Starred contacts: the Favourites filter is offered while there are any.
  const favoriteCount = useMemo(() => indexed.filter((r) => r.contact.is_favorite).length, [indexed]);
  const favoritesOnly = storedGroup === "favorites" && (!everyone || favoriteCount > 0);
  const byId = useMemo(() => new Map(indexed.map((r) => [r.contact.id, r.contact])), [indexed]);
  // Contacts per source: Rave's own under "rave", each book under its id.
  const sourceCounts = useMemo(() => {
    const m = new Map<number | "rave", number>();
    for (const r of indexed) {
      const k = r.contact.book_id ?? "rave";
      m.set(k, (m.get(k) ?? 0) + 1);
    }
    return m;
  }, [indexed]);
  const rows = useMemo(() => {
    const found = filterContacts(indexed, search).filter((r) => inSource(r.contact.book_id, source) && (!favoritesOnly || r.contact.is_favorite));
    // When a group is selected, only its members.
    if (activeGroupId && groupMembersData) {
      const memberIds = new Set(groupMembersData.members.map((m) => m.id));
      return found.filter((r) => memberIds.has(r.contact.id));
    }
    return found;
  }, [indexed, search, source, favoritesOnly, activeGroupId, groupMembersData]);
  const contacts = useMemo(() => rows.map((r) => r.contact), [rows]);
  const letterOf = useMemo(() => rows.map((r) => r.letter), [rows]);

  // The selected contact from the live data, so edits show without selecting
  // it again; gone once it is deleted (here or in its address book). It stays
  // selected while a search or group hides it.
  const liveSelectedContact = useMemo(
    () => (selectedContact ? (byId.get(selectedContact.id) ?? (everyone ? null : selectedContact)) : null),
    [byId, everyone, selectedContact],
  );

  // The list: virtual rows, an index letter per row, the A–Ö rail.
  const listRef = useRef<HTMLDivElement>(null);
  const presentLetters = useMemo(() => new Set(letterOf), [letterOf]);
  const firstIndexOf = useMemo(() => {
    const m = new Map<string, number>();
    letterOf.forEach((l, i) => { if (!m.has(l)) m.set(l, i); });
    return m;
  }, [letterOf]);
  // eslint-disable-next-line react-hooks/incompatible-library -- useVirtualizer is designed for this usage
  const virtualizer = useVirtualizer({
    count: contacts.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => 56,
    overscan: 8,
  });
  // A new search or group starts at the top of its list.
  useEffect(() => {
    listRef.current?.scrollTo?.({ top: 0 });
  }, [search, source, favoritesOnly, activeGroupId]);
  const [bubble, setBubble] = useState<string | null>(null);
  const bubbleTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const flash = useCallback((l: string) => {
    setBubble(l);
    if (bubbleTimer.current) clearTimeout(bubbleTimer.current);
    bubbleTimer.current = setTimeout(() => setBubble(null), 700);
  }, []);
  const jumpTo = useCallback(
    (l: string) => {
      const i = firstIndexOf.get(l);
      if (i === undefined) return;
      virtualizer.scrollToIndex(i, { align: "start" });
      flash(l);
    },
    [firstIndexOf, virtualizer, flash],
  );
  // The letter at the top while scrolling fast.
  const lastScroll = useRef({ top: 0, t: 0 });
  useEffect(() => {
    const el = listRef.current;
    if (!el) return;
    const onScroll = () => {
      const now = performance.now();
      const speed = Math.abs(el.scrollTop - lastScroll.current.top) / Math.max(1, now - lastScroll.current.t);
      lastScroll.current = { top: el.scrollTop, t: now };
      if (speed > 2) {
        const first = virtualizer.getVirtualItems().find((v) => v.end > el.scrollTop);
        if (first) flash(letterOf[first.index]);
      }
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, [virtualizer, letterOf, flash]);
  // The cards on the right start at the list's first row in view.
  const topIndex = virtualizer.range?.startIndex ?? 0;
  const topLetter = letterOf[topIndex] ?? null;

  const handleCreate = useCallback(
    (formData: {
      name: string;
      email: string;
      company?: string;
      notes?: string;
    }) => {
      createContact.mutate(
        { ...formData },
        {
          onSuccess: () => {
            setDialogOpen(false);
          },
        },
      );
    },
    [createContact],
  );

  const handleDelete = useCallback(
    (id: string) => {
      deleteContact.mutate(id, {
        onSuccess: () => setSelectedContact((s) => (s?.id === id ? null : s)),
      });
    },
    [deleteContact],
  );

  const handleCreateGroup = useCallback(
    (name: string) => {
      createGroup.mutate(name, {
        onSuccess: () => setGroupDialogOpen(false),
      });
    },
    [createGroup],
  );

  const handleUpdateGroup = useCallback(
    (name: string) => {
      if (!editingGroup) return;
      updateGroup.mutate(
        { id: editingGroup.id, name },
        {
          onSuccess: () => setEditingGroup(null),
        },
      );
    },
    [updateGroup, editingGroup],
  );

  // The public demo refuses imports: the button is shown disabled with why.
  const demo = useServerCapability("demo", false);
  const handleImport = useCallback(() => {
    fileInputRef.current?.click();
  }, []);

  const handleFileChange = useCallback(
    (e: React.ChangeEvent<HTMLInputElement>) => {
      const file = e.target.files?.[0];
      if (file) {
        importContacts.mutate(file);
        e.target.value = "";
      }
    },
    [importContacts],
  );

  const handleExport = useCallback(() => {
    apiDownload("/contacts/export", "contacts.vcf").catch(() => {});
  }, []);

  // Contacts → Duplicates: shown in place of the list and the cards.
  const [showDuplicates, setShowDuplicates] = useState(false);

  // Merging two contacts the user chose: one dragged onto another in the
  // list (that one kept), or Merge with… in a contact's menu (right-click,
  // press and hold, the card's button) and the contact picked.
  const [mergePair, setMergePair] = useState<{ survivor: string; other: string } | null>(null);
  const [pickFor, setPickFor] = useState<Contact | null>(null);
  const [menu, setMenu] = useState<{ contact: Contact; x: number; y: number } | null>(null);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dropId, setDropId] = useState<string | null>(null);
  // Dragging an address book's contact: another one is no target (said why on it).
  const [dragCard, setDragCard] = useState(false);
  const [blockedId, setBlockedId] = useState<string | null>(null);
  const pressTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pressed = useRef(false);
  const endDrag = useCallback(() => {
    setDragId(null);
    setDropId(null);
    setBlockedId(null);
  }, []);
  const cancelPress = useCallback(() => {
    if (pressTimer.current) clearTimeout(pressTimer.current);
    pressTimer.current = null;
  }, []);
  useEffect(() => {
    if (!dragId) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") endDrag();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dragId, endDrag]);
  const closeMerge = useCallback(() => setMergePair(null), []);
  const closePicker = useCallback(() => setPickFor(null), []);
  const closeMenu = useCallback(() => setMenu(null), []);
  const { data: dupCount } = useDuplicateCount();
  const duplicates = (dupCount?.likely ?? 0) + (dupCount?.possible ?? 0) + (dupCount?.chat ?? 0);

  const showList = !isMobile || !liveSelectedContact;
  const showDetail = !isMobile || !!liveSelectedContact;

  return (
    <AnimatedDiv
      data-testid="contacts-panel-transition"
      variants={panelTransition}
      initial={panelTransition.initial}
      animate={panelTransition.animate}
      exit={panelTransition.exit}
      className="flex h-full min-w-0 flex-1"
    >
      {showDuplicates && <DuplicatesView onBack={() => setShowDuplicates(false)} />}
      {mergePair && <ManualMerge key={`${mergePair.survivor}|${mergePair.other}`} survivor={mergePair.survivor} other={mergePair.other} onClose={closeMerge} />}
      {pickFor && (
        <MergeWithPicker
          contact={pickFor}
          onPick={(other) => {
            setPickFor(null);
            // The contact whose menu it was goes into the one picked (as if dragged onto it).
            setMergePair({ survivor: other.id, other: pickFor.id });
          }}
          onClose={closePicker}
        />
      )}
      {menu && <ContactMenu contact={menu.contact} x={menu.x} y={menu.y} onMergeWith={() => setPickFor(menu.contact)} onClose={closeMenu} />}

      {/* Contact list */}
      {!showDuplicates && showList && <div className="flex w-full shrink-0 flex-col border-r border-border md:w-[360px] md:shrink-0">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-border px-4 py-3">
          <div className="flex items-center gap-2">
            {/* Where the nav rail is hidden the ☰ takes the icon's place. */}
            <TabDrawer title={t("title")} className="-my-2 -ml-3" />
            <Users className="hidden size-5 text-primary lg:block" />
            <h1 className="text-base font-semibold text-foreground">{t("title")}</h1>
          </div>
          <div className="flex items-center gap-1">
            {duplicates > 0 && (
              <Button
                variant="ghost"
                size="icon-sm"
                onClick={() => setShowDuplicates(true)}
                title={t("duplicates.button", { count: duplicates })}
                aria-label={t("duplicates.button", { count: duplicates })}
                className="relative"
              >
                <GitMerge className="size-4" />
                <span aria-hidden="true" className="absolute -right-0.5 -top-0.5 min-w-4 rounded-full bg-primary px-1 text-[10px] font-semibold leading-4 text-primary-foreground">
                  {duplicates > 99 ? "99+" : duplicates}
                </span>
              </Button>
            )}
            {demo ? (
              <DemoLocked reason="lockedUploads" note="popover" align="start">
                {(locked) => (
                  <Button variant="ghost" size="icon-sm" aria-label={t("importVcf")} className={LOCKED_CLASS} {...locked}>
                    <Upload className="size-4" />
                  </Button>
                )}
              </DemoLocked>
            ) : (
              <Button
                variant="ghost"
                size="icon-sm"
                onClick={handleImport}
                title={t("importVcf")}
                aria-label={t("importVcf")}
                disabled={importContacts.isPending}
              >
                <Upload className="size-4" />
              </Button>
            )}
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={handleExport}
              title={t("exportVcf")}
              aria-label={t("exportVcf")}
            >
              <Download className="size-4" />
            </Button>
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={() => setGroupDialogOpen(true)}
              title={t("newGroup")}
              aria-label={t("newGroup")}
            >
              <FolderPlus className="size-4" />
            </Button>
            <Button
              size="sm"
              onClick={() => setDialogOpen(true)}
              className="gap-1.5"
              title={t("newContact")}
            >
              <UserPlus className="size-4" />
              {t("new")}
            </Button>
          </div>
        </div>

        {/* Hidden file input for import */}
        <input
          ref={fileInputRef}
          type="file"
          accept=".vcf,.vcard,text/vcard"
          className="hidden"
          onChange={handleFileChange}
        />

        {/* Import status */}
        {importContacts.isSuccess && (
          <div className="border-b border-border bg-emerald-500/10 px-4 py-2 text-xs text-emerald-600 dark:text-emerald-400">
            {t("imported", {
              created: importContacts.data.created,
              updated: importContacts.data.updated,
              skipped: importContacts.data.skipped,
            })}
          </div>
        )}

        {/* Source filter: chips for a few, a menu for more; only with address books. */}
        {books.length > 0 && (
          <div role="group" aria-label={t("source.label")} data-testid="contacts-source-filter" className="flex flex-wrap items-center gap-1 border-b border-border px-3 py-2">
            {books.length + 1 <= 4 ? (
              <>
                <Chip variant="muted" onClick={() => chooseSource("all")} active={source === "all"}>
                  {tc("all")}
                </Chip>
                <Chip variant="muted" onClick={() => chooseSource(source === "rave" ? "all" : "rave")} active={source === "rave"}>
                  <span title={t("source.raveHint")}>Rave</span>
                  <span className="opacity-60 shrink-0">({sourceCounts.get("rave") ?? 0})</span>
                </Chip>
                {books.map((b) => (
                  <Chip
                    key={b.id}
                    variant="muted"
                    onClick={() => chooseSource(source === b.id ? "all" : b.id)}
                    active={source === b.id}
                    icon={<BookIcon book={b} className="size-3 text-current" />}
                  >
                    <span className="max-w-[160px] truncate" title={bookTitle(b)}>{bookLabel(b)}</span>
                    <span className="opacity-60 shrink-0">({sourceCounts.get(b.id) ?? 0})</span>
                  </Chip>
                ))}
              </>
            ) : (
              <select
                aria-label={t("source.label")}
                value={typeof source === "number" ? `book:${source}` : source}
                onChange={(e) => {
                  const v = e.target.value;
                  chooseSource(v === "all" || v === "rave" ? v : Number(v.slice(5)));
                }}
                className="h-7 max-w-full rounded-md border border-input bg-transparent px-2 text-xs text-foreground outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30"
              >
                <option value="all">{tc("all")}</option>
                <option value="rave">{`Rave (${sourceCounts.get("rave") ?? 0})`}</option>
                {books.map((b) => (
                  <option key={b.id} value={`book:${b.id}`}>
                    {`${bookLabel(b)} (${sourceCounts.get(b.id) ?? 0})`}
                  </option>
                ))}
              </select>
            )}
          </div>
        )}

        {/* Group filter tabs: everyone, the starred (while there are any), the groups */}
        {(groups.length > 0 || favoriteCount > 0) && (
          <div data-testid="contacts-group-filter" className="flex flex-wrap gap-1 border-b border-border px-3 py-2">
            <Chip
              variant="muted"
              onClick={() => chooseGroup(null)}
              active={activeGroupId === null && !favoritesOnly}
            >
              {totalCount > 0
                ? t.rich("allCount", { count: totalCount, dim: (c) => <span className="opacity-60">{c}</span> })
                : tc("all")}
            </Chip>
            {favoriteCount > 0 && (
              <Chip
                variant="muted"
                onClick={() => chooseGroup(favoritesOnly ? null : "favorites")}
                active={favoritesOnly}
                icon={<Star className={favoritesOnly ? "size-3 shrink-0 fill-current" : "size-3 shrink-0 fill-amber-400 text-amber-400"} aria-hidden="true" />}
              >
                {t.rich("favoritesCount", { count: favoriteCount, dim: (c) => <span className="opacity-60">{c}</span> })}
              </Chip>
            )}
            {groups.map((g) => (
              <div key={g.id} className="group relative flex items-center">
                <Chip
                  variant="muted"
                  onClick={() => setActiveGroupId(activeGroupId === g.id ? null : g.id)}
                  active={activeGroupId === g.id}
                >
                  <span className="max-w-[120px] truncate">{g.name}</span>
                  <span className="opacity-60 shrink-0">({g.member_count})</span>
                </Chip>
                <div className="ml-0.5 hidden items-center gap-0.5 group-hover:flex">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      setEditingGroup({ id: g.id, name: g.name });
                    }}
                    className="rounded p-0.5 text-muted-foreground hover:text-foreground"
                    title={t("renameGroup")}
                    aria-label={t("renameGroup")}
                  >
                    <Pencil className="size-3" />
                  </button>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      if (activeGroupId === g.id) setActiveGroupId(null);
                      deleteGroup.mutate(g.id);
                    }}
                    className="rounded p-0.5 text-muted-foreground hover:text-destructive"
                    title={t("deleteGroup")}
                    aria-label={t("deleteGroup")}
                  >
                    <Trash2 className="size-3" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}

        {/* Search */}
        <div className="border-b border-border px-3 py-2">
          <div className="relative">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
            <input
              ref={searchRef}
              type="text"
              placeholder={t("searchPlaceholder")}
              aria-label={t("searchPlaceholder")}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              onKeyDown={(e) => {
                // Escape clears the search; handled here so the app's Escape shortcut does not run too.
                if (e.key === "Escape" && search) {
                  e.preventDefault();
                  e.stopPropagation();
                  setSearch("");
                }
              }}
              className="h-8 w-full rounded-md border border-input bg-transparent pl-8 pr-8 text-sm placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-ring/50 focus-visible:ring-[3px] outline-none dark:bg-input/30"
            />
            {search && (
              <button
                type="button"
                onClick={() => {
                  setSearch("");
                  searchRef.current?.focus();
                }}
                aria-label={ts("clear")}
                title={ts("clear")}
                className="touch-expand absolute right-2.5 top-1/2 flex size-4 -translate-y-1/2 items-center justify-center rounded-sm text-muted-foreground hover:text-foreground"
              >
                <X className="size-3.5" />
              </button>
            )}
          </div>
        </div>

        {/* Contact list */}
        <div className="relative min-h-0 flex-1">
        {contacts.length > 0 && <LetterRail letters={INDEX_LETTERS} present={presentLetters} onLetter={jumpTo} />}
        <LetterBubble letter={bubble} />
        {topLetter && contacts.length > 0 && (
          <div aria-hidden="true" className="pointer-events-none absolute left-0 right-5 top-0 z-10 bg-muted/90 px-4 py-1 text-xs font-semibold text-muted-foreground backdrop-blur-sm">
            {topLetter}
          </div>
        )}
        <div ref={listRef} data-testid="contacts-list" className="h-full overflow-y-auto">
          {isLoading && (
            <div className="flex items-center justify-center py-12">
              <Loader2 className="size-5 animate-spin text-muted-foreground" />
            </div>
          )}

          {error && (
            <div className="px-4 py-8 text-center text-sm text-destructive">
              {t("loadFailed")}
            </div>
          )}

          {!isLoading && !error && contacts.length === 0 && (
            <div className="flex flex-col items-center justify-center gap-2 px-4 py-12">
              <Users className="size-10 text-muted-foreground/40" />
              <p className="text-sm text-muted-foreground">
                {search || source !== "all" || favoritesOnly
                  ? t("noResults")
                  : activeGroupId
                    ? t("emptyGroup")
                    : t("empty")}
              </p>
              {!search && !activeGroupId && !favoritesOnly && source === "all" && (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => setDialogOpen(true)}
                  className="mt-2 gap-1.5"
                >
                  <UserPlus className="size-4" />
                  {t("addFirst")}
                </Button>
              )}
            </div>
          )}

          <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
            {virtualizer.getVirtualItems().map((item) => {
              const contact = contacts[item.index];
              const first = item.index === 0 || letterOf[item.index] !== letterOf[item.index - 1];
              return (
                <div
                  key={contact.id}
                  data-index={item.index}
                  ref={virtualizer.measureElement}
                  style={{ position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${item.start}px)` }}
                >
                  {first && (
                    <div className="bg-muted/50 px-4 py-1 text-xs font-semibold text-muted-foreground">
                      {letterOf[item.index]}
                    </div>
                  )}
                  <button
                    type="button"
                    data-testid="contact-row"
                    onClick={() => {
                      // A press and hold opened the menu: not a selection.
                      if (pressed.current) {
                        pressed.current = false;
                        return;
                      }
                      setSelectedContact(contact);
                    }}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      cancelPress();
                      setMenu({ contact, x: e.clientX, y: e.clientY });
                    }}
                    onTouchStart={(e) => {
                      pressed.current = false;
                      const { clientX: x, clientY: y } = e.touches[0];
                      pressTimer.current = setTimeout(() => {
                        pressed.current = true;
                        setMenu({ contact, x, y });
                      }, 500);
                    }}
                    onTouchMove={cancelPress}
                    onTouchEnd={cancelPress}
                    // Drag a contact onto another to merge them (Rave's own into an address
                    // book's contact whichever way; two of address books not yet).
                    draggable
                    onDragStart={(e) => {
                      e.dataTransfer.setData("application/x-rave-contact", contact.id);
                      e.dataTransfer.effectAllowed = "move";
                      setDragId(contact.id);
                      setDragCard(isCard(contact));
                    }}
                    onDragEnd={endDrag}
                    onDragOver={(e) => {
                      if (!dragId || dragId === contact.id) return;
                      if (dragCard && isCard(contact)) {
                        if (blockedId !== contact.id) setBlockedId(contact.id);
                        return;
                      }
                      if (blockedId) setBlockedId(null);
                      e.preventDefault();
                      e.dataTransfer.dropEffect = "move";
                      if (dropId !== contact.id) setDropId(contact.id);
                    }}
                    onDragLeave={(e) => {
                      if (dropId === contact.id && !e.currentTarget.contains(e.relatedTarget as Node | null)) setDropId(null);
                    }}
                    onDrop={(e) => {
                      e.preventDefault();
                      const from = dragId;
                      endDrag();
                      if (from && from !== contact.id && !(dragCard && isCard(contact))) setMergePair({ survivor: contact.id, other: from });
                    }}
                    aria-dropeffect={dragId && dragId !== contact.id && !(dragCard && isCard(contact)) ? "move" : undefined}
                    className={`flex w-full items-center gap-3 py-2.5 pl-4 pr-7 text-left transition-colors hover:bg-accent ${
                      liveSelectedContact?.id === contact.id ? "bg-primary/15 shadow-[inset_3px_0_0_var(--primary)]" : ""
                    } ${dropId === contact.id ? "bg-primary/10 ring-2 ring-inset ring-primary" : ""} ${dragId === contact.id ? "opacity-50" : ""}`}
                  >
                    <InitialsAvatar name={displayName(contact)} email={contact.email} size="sm" photo={photoOf(contact)} />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate text-sm font-medium text-foreground">{displayName(contact)}</span>
                        {contact.is_favorite && <Star className="size-3 shrink-0 fill-amber-400 text-amber-400" />}
                      </div>
                      {secondLine(contact) && <div className="truncate text-xs text-muted-foreground">{secondLine(contact)}</div>}
                      {blockedId === contact.id && <div role="status" className="text-xs text-destructive">{t("mergeWith.notOwn")}</div>}
                    </div>
                    {contact.book_id != null && bookById.has(contact.book_id) && <SourceBadge book={bookById.get(contact.book_id)!} />}
                  </button>
                </div>
              );
            })}
          </div>
        </div>
        </div>
      </div>}

      {/* Detail pane */}
      {!showDuplicates && showDetail && <div className="flex min-w-0 flex-1 flex-col">
        {/* Mobile back button */}
        {isMobile && liveSelectedContact && (
          <div className="flex shrink-0 items-center gap-2 border-b border-border px-2 py-2">
            <button
              type="button"
              aria-label={t("backToContacts")}
              onClick={() => setSelectedContact(null)}
              className="flex size-8 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
            >
              <ChevronLeft className="size-5" />
            </button>
            <span className="truncate text-sm font-semibold">{displayName(liveSelectedContact)}</span>
          </div>
        )}
        {!isMobile ? (
          <div className="min-h-0 flex-1">
            <ContactMasonry
              contacts={contacts}
              start={topIndex}
              selectedId={liveSelectedContact?.id ?? null}
              onSelect={(c) => {
                setSelectedContact(c);
                const i = contacts.findIndex((x) => x.id === c.id);
                if (i >= 0) virtualizer.scrollToIndex(i, { align: "auto" });
              }}
              onDelete={handleDelete}
              isDeleting={deleteContact.isPending}
              groups={groups}
              onMergeWith={setPickFor}
              books={bookById}
              animationMode={effectiveAnimationMode}
            />
          </div>
        ) : (
        <div className="flex min-w-0 flex-1 items-center justify-center overflow-y-auto">
          {/* On a phone the detail is shown only with a contact selected. */}
          {liveSelectedContact && (
            <AnimatedDiv
              key={`contact-detail-${liveSelectedContact.id}`}
              data-testid="contacts-detail-transition"
              variants={panelTransition}
              initial={panelTransition.initial}
              animate={panelTransition.animate}
              exit={panelTransition.exit}
              className="w-full max-w-lg p-6"
            >
              <ContactCard
                contact={liveSelectedContact}
                onDelete={handleDelete}
                isDeleting={deleteContact.isPending}
                groups={groups}
                onMergeWith={setPickFor}
              />
            </AnimatedDiv>
          )}
        </div>
        )}
      </div>}

      {/* Create contact dialog */}
      <ContactDialog
        open={dialogOpen}
        onClose={() => setDialogOpen(false)}
        onSubmit={handleCreate}
        isPending={createContact.isPending}
      />

      {/* Create group dialog */}
      <GroupDialog
        open={groupDialogOpen}
        onClose={() => setGroupDialogOpen(false)}
        onSubmit={handleCreateGroup}
        isPending={createGroup.isPending}
        title={t("newGroup")}
      />

      {/* Rename group dialog */}
      <GroupDialog
        open={editingGroup !== null}
        onClose={() => setEditingGroup(null)}
        onSubmit={handleUpdateGroup}
        isPending={updateGroup.isPending}
        initialName={editingGroup?.name ?? ""}
        title={t("renameGroup")}
      />
    </AnimatedDiv>
  );
}
