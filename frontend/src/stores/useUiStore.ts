"use client";

import { create, type UseBoundStore, type StoreApi } from "zustand";

import type { MessageSelectionKey } from "@/lib/messageSelection";
import type { AnimationMode } from "@/lib/motion/config";
import { isPhoneLayout } from "@/lib/layout";
import { QUICK_FILTERS, type QuickFilter } from "@/lib/quickFilters";
import type { AssignedFilter } from "@/lib/sharedConversations";
import { isInboxTab, type InboxTab } from "@/lib/inboxTabs";
import { inboxViewOf, type InboxView } from "@/lib/inboxSections";
import { DEFAULT_LONG_PRESS, type LongPressAction } from "@/lib/rowMenu";
import { DEFAULT_SHORTCUT_PRESET, type ShortcutOverridesBySet, type ShortcutPresetId } from "@/lib/shortcuts/presets";
import type { SharedContacts } from "@/lib/vcardShare";
import type { FileSort } from "@/types/files";

const STORAGE_KEY = "rav-ui-settings";


export type ReadingPanePosition = "right" | "bottom" | "off";

/** How the Files view shows a place: the list or the grid. */
export type FilesViewMode = "list" | "grid";

/** The Files places with a List/Grid choice of their own (My files and its folders share `filesView`). */
export type FilesViewPlace = "mail" | "chat";

/** What a view (not mail) says it shows, for the window title. */
export interface WindowPlace {
  view: "contacts" | "calendar" | "tasks" | "chat" | "files" | "notes";
  label: string;
}

/** What the reader shows after Delete or Junk (Settings → Reading). */
export type AfterDelete = "next" | "list";

/** How the open message was reached; see UiState.openedBy. */
export type OpenedBy = "step" | "open";

interface PersistedSettings {
  sidebarWidth: number;
  messageListWidth: number;
  /** Width of the chat list beside the open chat (wider layouts). */
  chatListWidth: number;
  /** Width of the thread panel beside a chat (wider layouts). */
  chatThreadWidth: number;
  /** Tasks view: width of the lists column and of the open task (wider layouts). */
  taskListsWidth: number;
  taskDetailWidth: number;
  filesSidebarWidth: number;
  filesDetailWidth: number;
  filesShowDetails: boolean;
  /** Files: the preview pane between the list and the details (wide windows), and the list's width beside it. */
  filesPreviewPane: boolean;
  filesPaneListWidth: number;
  /** Files: the order of a folder (the Sort menu and the list's headers), the same in the grid. */
  filesSort: FileSort;
  filesOrder: "asc" | "desc";
  /** Notes view: width of the tree and of the details panel (wider layouts). */
  notesSidebarWidth: number;
  notesInfoWidth: number;
  /** Notes: the note's text across the whole pane instead of a readable column. */
  /** Notes: the side panel (the day-note calendar) shown beside the note. */
  notesSidePanel: boolean;
  /** Task notes edited as Markdown text instead of formatted. */
  taskNotesRaw: boolean;
  /** Files view: the compact list (default) or tiles with thumbnails. */
  filesView: FilesViewMode;
  /** The same for Mail attachments and Chat files, each its own. */
  filesPlaceViews: Record<FilesViewPlace, FilesViewMode>;
  /** Height of the message list when the reading pane is below it. */
  messageListHeight: number;
  /** The account's layout settings as last seen here, so a reload draws the
   *  right layout before the preferences have loaded from the server. */
  readingPane: ReadingPanePosition;
  /** Where the pane goes when it is shown again (the list's pane button). */
  lastReadingPane: "right" | "bottom";
  conversationView: boolean;
  /** The split inbox's tabs as last seen here (null: off), so a reload lists the right tab at once. */
  inboxTabs: InboxTab[] | null;
  /** Whose tabs those are (the login, lower case): another account signing in on this browser does not use them. */
  inboxTabsFor: string | null;
  /** The inbox type as last seen here (null: Default), so a reload lists the inbox's sections at once; same owner as the tabs. */
  inboxView: InboxView | null;
  /** The inbox sections folded on this device (lib/inboxSections sectionKey). */
  collapsedSections: string[];
}

const DEFAULT_SETTINGS: PersistedSettings = {
  sidebarWidth: 200,
  messageListWidth: 420,
  chatListWidth: 320,
  chatThreadWidth: 380,
  taskListsWidth: 240,
  taskDetailWidth: 360,
  filesSidebarWidth: 240,
  filesDetailWidth: 320,
  filesShowDetails: false,
  filesPreviewPane: false,
  filesPaneListWidth: 360,
  filesSort: "name",
  filesOrder: "asc",
  notesSidebarWidth: 256,
  notesInfoWidth: 288,
  notesSidePanel: true,
  taskNotesRaw: false,
  filesView: "list",
  filesPlaceViews: { mail: "list", chat: "list" },
  messageListHeight: 320,
  readingPane: "right",
  lastReadingPane: "right",
  conversationView: true,
  inboxTabs: null,
  inboxTabsFor: null,
  inboxView: null,
  collapsedSections: [],
};

function loadSettings(): PersistedSettings {
  if (typeof window === "undefined") return DEFAULT_SETTINGS;
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      const pane = parsed.readingPane;
      return {
        sidebarWidth: parsed.sidebarWidth ?? DEFAULT_SETTINGS.sidebarWidth,
        messageListWidth: parsed.messageListWidth ?? DEFAULT_SETTINGS.messageListWidth,
        messageListHeight: parsed.messageListHeight ?? DEFAULT_SETTINGS.messageListHeight,
        chatListWidth: typeof parsed.chatListWidth === "number" ? parsed.chatListWidth : DEFAULT_SETTINGS.chatListWidth,
        chatThreadWidth:
          typeof parsed.chatThreadWidth === "number" ? parsed.chatThreadWidth : DEFAULT_SETTINGS.chatThreadWidth,
        taskListsWidth: typeof parsed.taskListsWidth === "number" ? parsed.taskListsWidth : DEFAULT_SETTINGS.taskListsWidth,
        taskDetailWidth: typeof parsed.taskDetailWidth === "number" ? parsed.taskDetailWidth : DEFAULT_SETTINGS.taskDetailWidth,
        filesSidebarWidth: typeof parsed.filesSidebarWidth === "number" ? parsed.filesSidebarWidth : DEFAULT_SETTINGS.filesSidebarWidth,
        filesDetailWidth: typeof parsed.filesDetailWidth === "number" ? parsed.filesDetailWidth : DEFAULT_SETTINGS.filesDetailWidth,
        filesShowDetails: typeof parsed.filesShowDetails === "boolean" ? parsed.filesShowDetails : DEFAULT_SETTINGS.filesShowDetails,
        filesPreviewPane: parsed.filesPreviewPane === true,
        filesPaneListWidth: typeof parsed.filesPaneListWidth === "number" ? parsed.filesPaneListWidth : DEFAULT_SETTINGS.filesPaneListWidth,
        filesSort: (["name", "modified", "size", "type", "date"] as const).includes(parsed.filesSort) ? parsed.filesSort : DEFAULT_SETTINGS.filesSort,
        filesOrder: parsed.filesOrder === "desc" ? "desc" : "asc",
        notesSidebarWidth: typeof parsed.notesSidebarWidth === "number" ? parsed.notesSidebarWidth : DEFAULT_SETTINGS.notesSidebarWidth,
        notesInfoWidth: typeof parsed.notesInfoWidth === "number" ? parsed.notesInfoWidth : DEFAULT_SETTINGS.notesInfoWidth,
        notesSidePanel: parsed.notesSidePanel !== false,
        taskNotesRaw: parsed.taskNotesRaw === true,
        filesView: parsed.filesView === "grid" ? "grid" : "list",
        filesPlaceViews: {
          mail: parsed.filesPlaceViews?.mail === "grid" ? "grid" : "list",
          chat: parsed.filesPlaceViews?.chat === "grid" ? "grid" : "list",
        },
        readingPane: pane === "bottom" || pane === "off" ? pane : "right",
        lastReadingPane: parsed.lastReadingPane === "bottom" ? "bottom" : "right",
        conversationView: parsed.conversationView !== false,
        inboxTabs: Array.isArray(parsed.inboxTabs) ? parsed.inboxTabs.filter(isInboxTab) : null,
        inboxTabsFor: typeof parsed.inboxTabsFor === "string" ? parsed.inboxTabsFor : null,
        inboxView: parsed.inboxView ? inboxViewOf(parsed.inboxView.type, parsed.inboxView.sections) : null,
        collapsedSections: Array.isArray(parsed.collapsedSections)
          ? parsed.collapsedSections.filter((k: unknown): k is string => typeof k === "string")
          : [],
      };
    }
  } catch {
    // ignore
  }
  return DEFAULT_SETTINGS;
}

function saveSettings(settings: Partial<PersistedSettings>) {
  try {
    const current = loadSettings();
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ ...current, ...settings }),
    );
  } catch {
    // ignore
  }
}

/** The message a task is made from ("Make task"). `folder` is the raw IMAP name. */
export interface MakeTaskTarget {
  folder: string;
  uid: number;
  subject: string;
}

export type ThemeMode = "light" | "dark" | "system";

const DEFAULT_EFFECTIVE_ANIMATION_MODE: AnimationMode = "medium";

export interface AnimationModeState {
  storedMode: AnimationMode | null;
  effectiveMode: AnimationMode;
}

export interface UiState {
  activeFolder: string;
  /** The year of the archive shown (archive by year), or null for the whole folder. */
  activeYear: number | null;
  /** One connected account's mail shown (its id, or "direct" for mail that arrived in the mailbox itself), or null. */
  activeSource: string | null;
  /** Quick filters on the list (Unread, Starred, Attachments), in QUICK_FILTERS order. */
  listFilters: QuickFilter[];
  /** In a shared mailbox: only the conversations assigned to the user ("me") or to nobody ("none"), or null for all. */
  listAssigned: AssignedFilter | null;
  /** The inbox tab picked (split inbox), or null for Primary (see lib/inboxTabs listTab). */
  activeTab: InboxTab | null;
  /** Folders besides the inbox that have tabs (a connected account's own inbox), as the server said. */
  tabFolders: string[];
  selectedMessageUid: number | null;
  /** The list's keyboard cursor while no message is open: j/k move it without
   *  opening (Gmail's list), o/Enter open its row, x selects it and the actions
   *  take it when nothing is selected. Closing a message (Escape / u) leaves it on
   *  that row. Null while a message is open (the open message is the cursor) or
   *  after another folder is opened. */
  listCursorUid: number | null;
  /** The list entered next (page load, another folder or tag, a g-jump) puts its
   *  cursor on its first row once the rows are there, as Gmail does, so x, o and
   *  e act at once (useFirstRowCursor). Cleared when a list takes it.
   *  "withSelection": the folder shown again with its selection kept (backToListTop). */
  listCursorToFirst: boolean | "withSelection";
  /** The selected message was opened automatically (newest on folder open), not by the user. */
  selectedAutoOpened: boolean;
  /** How the open message was reached: "step" by moving through the list with the
   *  keyboard (j/k, arrows), the next one after a delete or archive, or shown
   *  automatically; "open" picked on purpose (click, Enter, search, link). With
   *  "On open" a stepped-to message waits a moment before it is marked read. */
  openedBy: OpenedBy;
  sidebarWidth: number;
  messageListWidth: number;
  chatListWidth: number;
  chatThreadWidth: number;
  taskListsWidth: number;
  taskDetailWidth: number;
  filesSidebarWidth: number;
  filesDetailWidth: number;
  filesShowDetails: boolean;
  filesPreviewPane: boolean;
  filesPaneListWidth: number;
  filesSort: FileSort;
  filesOrder: "asc" | "desc";
  notesSidebarWidth: number;
  notesInfoWidth: number;
  notesSidePanel: boolean;
  taskNotesRaw: boolean;
  filesView: FilesViewMode;
  filesPlaceViews: Record<FilesViewPlace, FilesViewMode>;
  messageListHeight: number;
  /** Reading pane right of the list, below it, or off (a message opens in place of the list). */
  readingPane: ReadingPanePosition;
  lastReadingPane: "right" | "bottom";
  /** The list groups messages into conversations (else one row per message). */
  conversationView: boolean;
  /** The split inbox's tabs (Settings → Reading, the optional ones), or null while it is off. */
  inboxTabs: InboxTab[] | null;
  /** The inbox type other than Default (Settings → Reading), or null for Default. */
  inboxView: InboxView | null;
  /** The inbox sections folded here (lib/inboxSections sectionKey). */
  collapsedSections: string[];
  /** Seconds before an opened message is marked read: 0 = when opened, -1 = never. */
  markReadDelay: number;
  /** After Delete or Junk in the reader (account setting): open the next message or go back to the list. */
  afterDelete: AfterDelete;
  /** Press and hold on a message row (account setting, issue #166): its menu or select it. */
  longPress: LongPressAction;
  /**
   * The one-time phone hint "Tap the circle to select" was dismissed (account
   * setting, issue #166); null until the settings are loaded. PreferencesLoader
   * fills it in and saves it when it turns true.
   */
  selectHintSeen: boolean | null;
  /** Sender circles in the message list (account setting): phones, wider layouts. */
  listAvatarsPhone: boolean;
  listAvatarsWide: boolean;
  density: "compact" | "comfortable";
  theme: ThemeMode;
  searchQuery: string;
  searchActive: boolean;
  viewMode: "mail" | "contacts" | "settings" | "calendar" | "tasks" | "chat" | "files" | "notes";
  /** Tasks view: the open list (null: the default one) and task (mirrored in the URL). */
  taskListId: number | null;
  taskId: string | null;
  /** Chat view: the open room. */
  chatRoomId: string | null;
  /** A message of the open room to show (a link to it, a saved message), until the room has shown it. */
  chatFocusEventId: string | null;
  /** A calendar of the quick list to show and point at once (`share:<id>`, `rave:<id>`; #/calendar?calendar=). */
  calendarFocus: string | null;
  /** Contacts view: the open contact (mirrored in the URL, so Back returns to the list). */
  contactId: string | null;
  /**
   * Files view: the place open (lib/filesPlace: a folder's id, "recent",
   * "trash", "mail", "search:<query>"); null: the top of My files.
   */
  filesPlace: string | null;
  /** Notes view: the note open (its id), "trash" or "search:<query>"; null: none chosen. */
  notesPlace: string | null;
  /**
   * Where the open view is, as it names it (the chat's name, the folder, the
   * board, the contact group), for the window title; set by the view itself.
   */
  windowPlace: WindowPlace | null;
  /** Contacts shared to Rave (a vCard from the share sheet), waiting for Contacts to offer them. */
  sharedContacts: SharedContacts | null;
  /** A board invite (its room) to show under Tasks (from the chat list's hint), until Tasks has shown it. */
  boardInviteFocus: string | null;
  /** A shared board (its list) to open with only its changed cards shown (the Tasks icon), until the board has read it. */
  boardChangedFocus: number | null;
  /** Chat view: what is typed in the chat list's search field (also filled by "Show all in Chat" in global search). */
  chatSearchQuery: string;
  /** Global search (issue #116): the overlay is open. */
  globalSearchOpen: boolean;
  /** What the global search's field starts with when it opens (the command palette's text, when it switches over). */
  globalSearchSeed: string;
  /**
   * "Show all in Contacts / Tasks" from global search: the query their own
   * search field starts with; the view takes it and clears it. For Mail the
   * text the mail search field is focused with (Gmail's g l: `label:`).
   */
  searchSeed: { view: "contacts" | "tasks" | "mail"; query: string } | null;
  /** Files view: a file to show (selected, its preview open) once its folder has loaded; from global search. */
  filesFocus: number | null;
  /** The "Make task" dialog for this message (null: closed). */
  makeTaskFor: MakeTaskTarget | null;
  /** Active tab of the settings view (mirrored in the URL); "" is the list of
   *  tabs on a phone (a wide screen shows the first tab). */
  settingsTab: string;
  /** The open tab's own state in the URL (#/settings/<tab>?<query>), e.g. the
   *  Activity log's filters; cleared when another tab opens. */
  settingsQuery: string;
  selectedMessageUids: MessageSelectionKey[];
  /**
   * "Select all N matching": the selection it was turned on for. It holds
   * while that very selection does (any change of the selection makes a new
   * array, which ends it); see `selectsAllMatching`.
   */
  selectAllMatchingFor: MessageSelectionKey[] | null;
  bulkSelectMode: boolean;
  activeTagId: string | null;
  shortcutsOpen: boolean;
  /** The reading pane's Snooze picker is open (the snooze shortcut opens it). */
  snoozeMenuOpen: boolean;
  /** The reading pane's Move to and Tags menus are open (their shortcuts open them). */
  moveMenuOpen: boolean;
  tagMenuOpen: boolean;
  /** The keyboard shortcut set (Settings → Reading, saved with the account). */
  shortcutPreset: ShortcutPresetId;
  /** Gmail's advanced keys (ADVANCED_ACTIONS) are on (the ? list's switch, saved with the account). */
  shortcutAdvanced: boolean;
  /** The user's own keys per set (Settings → Reading → Customize keys, saved with the account). */
  shortcutOverrides: ShortcutOverridesBySet;
  /** The sidebar's Outbox panel is open (also opened by clicking a scheduled draft). */
  outboxOpen: boolean;
  commandPaletteOpen: boolean;
  /** What the command palette's field starts with when it opens (the global search's text, when it switches over). */
  commandPaletteSeed: string;
  keyboardNav: boolean;
  composeFormat: "html" | "text";
  storedAnimationMode: AnimationMode | null;
  effectiveAnimationMode: AnimationMode;
  searchSortOrder: "date_desc" | "date_asc";
  searchResultCount: number | null;
  /** Phones: the search field is open in place of the folder title. */
  mobileSearchOpen: boolean;
  mobilePanelView: "sidebar" | "list" | "reading";
  /** Whether to render the message body as plain text instead of HTML. Persists across messages. */
  readingBodyMode: "html" | "plain";
  /** Whether to show raw email headers. Resets when navigating to a new message. */
  readingShowHeaders: boolean;

  setActiveTag: (tagId: string | null) => void;
  setActiveFolder: (folder: string) => void;
  /** Open one year of a folder (null: the whole folder). */
  setActiveYear: (folder: string, year: number | null) => void;
  /** Open one connected account's mail in a folder (null: the whole folder). */
  setActiveSource: (folder: string, source: string | null) => void;
  /** Switch a quick filter on or off. */
  toggleListFilter: (filter: QuickFilter) => void;
  setActiveTab: (tab: InboxTab | null) => void;
  /** The account's split inbox tabs, as its preferences say (`login`: whose they are). */
  setInboxTabs: (tabs: InboxTab[] | null, login?: string | null) => void;
  /**
   * `login` signed in: tabs cached here for another account are dropped
   * until this one's preferences have loaded, so its list never asks for a
   * tab it does not have.
   */
  claimInboxTabs: (login: string) => void;
  /** The account's inbox type, as its preferences say (null: Default; `login`: whose it is). */
  setInboxView: (view: InboxView | null, login?: string | null) => void;
  /** Fold an inbox section or unfold it (kept on this device). */
  toggleSectionCollapsed: (key: string) => void;
  setTabFolder: (folder: string, hasTabs: boolean) => void;
  setListFilters: (filters: readonly QuickFilter[]) => void;
  /** A shared mailbox's Assigned to me / Unassigned (null: all). */
  setListAssigned: (assigned: AssignedFilter | null) => void;
  /** Open a message (null: none). `openedBy` "step" when the list was stepped through (see openedBy). */
  selectMessage: (uid: number | null, folder?: string, openedBy?: OpenedBy) => void;
  /** Close the open message and leave the list's cursor on its row. */
  closeMessage: () => void;
  /** Put the list's cursor on a row (a message in `folder`, by default the folder shown) without opening it. */
  setListCursor: (uid: number | null, folder?: string) => void;
  setListCursorToFirst: (pending: boolean) => void;
  /**
   * The folder's list shown already, asked for again (g i in the Inbox): the
   * open message closes and the cursor goes to the first row, while the
   * selection stays (Gmail). See showFolder (lib/showFolder).
   */
  backToListTop: () => void;
  /** Show a message without the user picking it; it is not marked read until they do. */
  autoOpenMessage: (uid: number) => void;
  setSidebarWidth: (width: number) => void;
  setMessageListWidth: (width: number) => void;
  setChatListWidth: (width: number) => void;
  setChatThreadWidth: (width: number) => void;
  setTaskListsWidth: (width: number) => void;
  setFilesSidebarWidth: (width: number) => void;
  setFilesDetailWidth: (width: number) => void;
  setFilesShowDetails: (show: boolean) => void;
  setFilesPreviewPane: (on: boolean) => void;
  setFilesPaneListWidth: (width: number) => void;
  setFilesSort: (sort: FileSort, order: "asc" | "desc") => void;
  setNotesSidebarWidth: (width: number) => void;
  setNotesInfoWidth: (width: number) => void;
  setNotesSidePanel: (open: boolean) => void;
  setTaskDetailWidth: (width: number) => void;
  setTaskNotesRaw: (raw: boolean) => void;
  setFilesView: (view: FilesViewMode) => void;
  setFilesPlaceView: (place: FilesViewPlace, view: FilesViewMode) => void;
  setMessageListHeight: (height: number) => void;
  setReadingPane: (position: ReadingPanePosition) => void;
  setConversationView: (on: boolean) => void;
  setMarkReadDelay: (seconds: number) => void;
  setAfterDelete: (choice: AfterDelete) => void;
  setLongPress: (action: LongPressAction) => void;
  setSelectHintSeen: (seen: boolean) => void;
  setListAvatars: (phone: boolean, wide: boolean) => void;
  setDensity: (density: "compact" | "comfortable") => void;
  setTheme: (theme: ThemeMode) => void;
  setSearchQuery: (query: string) => void;
  setSearchActive: (active: boolean) => void;
  setMobileSearchOpen: (open: boolean) => void;
  clearSearch: () => void;
  setViewMode: (mode: "mail" | "contacts" | "settings" | "calendar" | "tasks" | "chat" | "files" | "notes") => void;
  setSettingsTab: (tab: string) => void;
  /** Open a settings tab with its own state (`settingsQuery`). */
  setSettingsTabQuery: (tab: string, query: string) => void;
  /** Open a list (and a task in it) in the Tasks view. */
  setTaskSelection: (listId: number | null, taskId: string | null) => void;
  setChatRoom: (roomId: string | null) => void;
  setChatFocus: (eventId: string | null) => void;
  setCalendarFocus: (key: string | null) => void;
  setBoardInviteFocus: (room: string | null) => void;
  setBoardChangedFocus: (listId: number | null) => void;
  /** Open a contact (null: the list); `show` also goes to the Contacts view. */
  setContact: (id: string | null, show?: boolean) => void;
  setSharedContacts: (shared: SharedContacts | null) => void;
  /** Open a place of Files; `show` also goes to the Files view. */
  setFilesPlace: (place: string | null, show?: boolean) => void;
  /** Open a note (or the trash, a search) in Notes; `show` also goes to the Notes view. */
  setNotesPlace: (place: string | null, show?: boolean) => void;
  setWindowPlace: (place: WindowPlace | null) => void;
  setChatSearchQuery: (query: string) => void;
  /** Open (with `query` in its field) or close the global search. */
  setGlobalSearchOpen: (open: boolean, query?: string) => void;
  setSearchSeed: (seed: { view: "contacts" | "tasks" | "mail"; query: string } | null) => void;
  setFilesFocus: (id: number | null) => void;
  setMakeTaskFor: (target: MakeTaskTarget | null) => void;
  toggleBulkSelect: (uid: MessageSelectionKey) => void;
  selectAllMessages: (uids: MessageSelectionKey[]) => void;
  clearBulkSelection: () => void;
  /** Turn "Select all N matching" on (for the selection now) or off. */
  setSelectAllMatching: (on: boolean) => void;
  setBulkSelectMode: (mode: boolean) => void;
  setShortcutsOpen: (open: boolean) => void;
  setSnoozeMenuOpen: (open: boolean) => void;
  setMoveMenuOpen: (open: boolean) => void;
  setTagMenuOpen: (open: boolean) => void;
  setShortcutPreset: (preset: ShortcutPresetId) => void;
  setShortcutOverrides: (overrides: ShortcutOverridesBySet) => void;
  setShortcutAdvanced: (on: boolean) => void;
  setOutboxOpen: (open: boolean) => void;
  /** Open (with `query` in its field) or close the command palette. */
  setCommandPaletteOpen: (open: boolean, query?: string) => void;
  setKeyboardNav: (active: boolean) => void;
  setComposeFormat: (format: "html" | "text") => void;
  setAnimationModeState: (state: AnimationModeState) => void;
  isAnimationOff: () => boolean;
  setSearchSortOrder: (order: "date_desc" | "date_asc") => void;
  setSearchResultCount: (count: number | null) => void;
  setMobilePanelView: (view: "sidebar" | "list" | "reading") => void;
  setReadingBodyMode: (mode: "html" | "plain") => void;
  toggleReadingBodyMode: () => void;
  toggleReadingShowHeaders: () => void;
}

const initial = loadSettings();


// The task list or board open in Tasks, so a reload opens it again (this browser only).
const OPEN_TASK_LIST_KEY = "rave.tasks.openList";
function readOpenTaskList(): number | null {
  try {
    if (typeof localStorage === "undefined") return null;
    const v = Number(localStorage.getItem(OPEN_TASK_LIST_KEY));
    return Number.isInteger(v) && v > 0 ? v : null;
  } catch {
    return null;
  }
}
function rememberOpenTaskList(id: number | null) {
  try {
    if (id === null) localStorage.removeItem(OPEN_TASK_LIST_KEY);
    else localStorage.setItem(OPEN_TASK_LIST_KEY, String(id));
  } catch {
    // No storage: the first list next time.
  }
}

export const useUiStore: UseBoundStore<StoreApi<UiState>> = create<UiState>((set, get) => ({
  activeFolder: "INBOX",
  activeYear: null,
  activeSource: null,
  listFilters: [],
  listAssigned: null,
  activeTab: null,
  tabFolders: [],
  selectedMessageUid: null,
  listCursorUid: null,
  listCursorToFirst: true,
  selectedAutoOpened: false,
  openedBy: "open",
  sidebarWidth: initial.sidebarWidth,
  messageListWidth: initial.messageListWidth,
  chatListWidth: initial.chatListWidth,
  chatThreadWidth: initial.chatThreadWidth,
  taskListsWidth: initial.taskListsWidth,
  taskDetailWidth: initial.taskDetailWidth,
  filesSidebarWidth: initial.filesSidebarWidth,
  filesDetailWidth: initial.filesDetailWidth,
  filesShowDetails: initial.filesShowDetails,
  filesPreviewPane: initial.filesPreviewPane,
  filesPaneListWidth: initial.filesPaneListWidth,
  filesSort: initial.filesSort,
  filesOrder: initial.filesOrder,
  notesSidebarWidth: initial.notesSidebarWidth,
  notesInfoWidth: initial.notesInfoWidth,
  notesSidePanel: initial.notesSidePanel,
  taskNotesRaw: initial.taskNotesRaw,
  filesView: initial.filesView,
  filesPlaceViews: initial.filesPlaceViews,
  messageListHeight: initial.messageListHeight,
  readingPane: initial.readingPane,
  lastReadingPane: initial.lastReadingPane,
  conversationView: initial.conversationView,
  inboxTabs: initial.inboxTabs,
  inboxView: initial.inboxView,
  collapsedSections: initial.collapsedSections,
  markReadDelay: 0,
  afterDelete: "next",
  longPress: DEFAULT_LONG_PRESS,
  selectHintSeen: null,
  listAvatarsPhone: true,
  listAvatarsWide: false,
  density: "comfortable",
  theme: "system",
  searchQuery: "",
  searchActive: false,
  viewMode: "mail",
  settingsTab: "",
  settingsQuery: "",
  selectedMessageUids: [],
  selectAllMatchingFor: null,
  bulkSelectMode: false,
  activeTagId: null,
  shortcutsOpen: false,
  snoozeMenuOpen: false,
  moveMenuOpen: false,
  tagMenuOpen: false,
  shortcutPreset: DEFAULT_SHORTCUT_PRESET,
  shortcutOverrides: {},
  shortcutAdvanced: true,
  outboxOpen: false,
  commandPaletteOpen: false,
  commandPaletteSeed: "",
  keyboardNav: false,
  composeFormat: "html",
  storedAnimationMode: null,
  effectiveAnimationMode: DEFAULT_EFFECTIVE_ANIMATION_MODE,
  searchSortOrder: "date_desc",
  searchResultCount: null,
  mobileSearchOpen: false,
  mobilePanelView: "list",
  readingBodyMode: "html",
  readingShowHeaders: false,

  setActiveTag: (tagId) =>
    set({ activeTagId: tagId, activeYear: null, activeSource: null, listFilters: [], listAssigned: null, activeTab: null, selectedMessageUid: null, listCursorUid: null, listCursorToFirst: true, selectedMessageUids: [], bulkSelectMode: false, mobilePanelView: "list" }),
  setActiveFolder: (folder) =>
    set({ activeFolder: folder, activeYear: null, activeSource: null, listFilters: [], listAssigned: null, activeTab: null, activeTagId: null, selectedMessageUid: null, listCursorUid: null, listCursorToFirst: true, selectedMessageUids: [], bulkSelectMode: false, mobilePanelView: "list" }),
  setActiveYear: (folder, year) =>
    set({ activeFolder: folder, activeYear: year, activeSource: null, listFilters: [], listAssigned: null, activeTab: null, activeTagId: null, selectedMessageUid: null, listCursorUid: null, listCursorToFirst: true, selectedMessageUids: [], bulkSelectMode: false, mobilePanelView: "list" }),
  setActiveSource: (folder, source) =>
    set({ activeFolder: folder, activeYear: null, activeSource: source, listFilters: [], listAssigned: null, activeTab: null, activeTagId: null, selectedMessageUid: null, listCursorUid: null, listCursorToFirst: true, selectedMessageUids: [], bulkSelectMode: false, mobilePanelView: "list" }),
  setActiveTab: (tab) => set({ activeTab: tab === "primary" ? null : tab, selectedMessageUid: null, listCursorUid: null, listCursorToFirst: true, selectedMessageUids: [], bulkSelectMode: false }),
  setInboxTabs: (tabs, login) => {
    const owner = login ? login.trim().toLowerCase() : null;
    if (owner && loadSettings().inboxTabsFor !== owner) saveSettings({ inboxTabsFor: owner });
    const now = useUiStore.getState().inboxTabs;
    if (JSON.stringify(now) === JSON.stringify(tabs)) return;
    saveSettings({ inboxTabs: tabs });
    set({ inboxTabs: tabs });
  },
  claimInboxTabs: (login) => {
    const owner = login.trim().toLowerCase();
    const ui = useUiStore.getState();
    if (loadSettings().inboxTabsFor === owner || (ui.inboxTabs === null && ui.inboxView === null)) return;
    saveSettings({ inboxTabs: null, inboxView: null, inboxTabsFor: null });
    set({ inboxTabs: null, inboxView: null });
  },
  setInboxView: (view, login) => {
    const owner = login ? login.trim().toLowerCase() : null;
    if (owner && loadSettings().inboxTabsFor !== owner) saveSettings({ inboxTabsFor: owner });
    if (JSON.stringify(useUiStore.getState().inboxView) === JSON.stringify(view)) return;
    saveSettings({ inboxView: view });
    set({ inboxView: view, selectedMessageUids: [], bulkSelectMode: false });
  },
  toggleSectionCollapsed: (key) => {
    const now = useUiStore.getState().collapsedSections;
    const next = now.includes(key) ? now.filter((k) => k !== key) : [...now, key];
    saveSettings({ collapsedSections: next });
    set({ collapsedSections: next });
  },
  setTabFolder: (folder, hasTabs) =>
    set((s) => {
      if (folder === "INBOX" || s.tabFolders.includes(folder) === hasTabs) return s;
      return { tabFolders: hasTabs ? [...s.tabFolders, folder] : s.tabFolders.filter((f) => f !== folder) };
    }),
  toggleListFilter: (filter) =>
    set((s) => {
      const on = s.listFilters.includes(filter);
      const next = QUICK_FILTERS.filter((f) => (f === filter ? !on : s.listFilters.includes(f)));
      return { listFilters: next, selectedMessageUids: [], bulkSelectMode: false };
    }),
  setListFilters: (filters) =>
    set({ listFilters: QUICK_FILTERS.filter((f) => filters.includes(f)), selectedMessageUids: [], bulkSelectMode: false }),
  setListAssigned: (assigned) => set({ listAssigned: assigned, selectedMessageUids: [], bulkSelectMode: false }),
  selectMessage: (uid, folder, openedBy = "open") => set({ ...(folder === undefined ? {} : { activeFolder: folder }), selectedMessageUid: uid, listCursorUid: null, selectedAutoOpened: false, openedBy, mobilePanelView: uid !== null ? "reading" : "list", readingShowHeaders: false, moveMenuOpen: false, tagMenuOpen: false }),
  closeMessage: () =>
    set((s) => ({
      selectedMessageUid: null,
      listCursorUid: s.selectedMessageUid ?? s.listCursorUid,
      selectedAutoOpened: false,
      mobilePanelView: "list",
      readingShowHeaders: false,
      moveMenuOpen: false,
      tagMenuOpen: false,
    })),
  setListCursor: (uid, folder) =>
    set({ ...(folder === undefined ? {} : { activeFolder: folder }), selectedMessageUid: null, listCursorUid: uid, selectedAutoOpened: false }),
  setListCursorToFirst: (pending) => set({ listCursorToFirst: pending }),
  backToListTop: () =>
    set({ selectedMessageUid: null, listCursorUid: null, listCursorToFirst: "withSelection", selectedAutoOpened: false, mobilePanelView: "list", readingShowHeaders: false, moveMenuOpen: false, tagMenuOpen: false }),
  autoOpenMessage: (uid) => set({ selectedMessageUid: uid, listCursorUid: null, selectedAutoOpened: true, openedBy: "step", readingShowHeaders: false }),
  setSidebarWidth: (width) => {
    saveSettings({ sidebarWidth: width });
    set({ sidebarWidth: width });
  },
  setMessageListWidth: (width) => {
    saveSettings({ messageListWidth: width });
    set({ messageListWidth: width });
  },
  setChatListWidth: (width) => {
    saveSettings({ chatListWidth: width });
    set({ chatListWidth: width });
  },
  setChatThreadWidth: (width) => {
    saveSettings({ chatThreadWidth: width });
    set({ chatThreadWidth: width });
  },
  setTaskListsWidth: (width) => {
    saveSettings({ taskListsWidth: width });
    set({ taskListsWidth: width });
  },
  setFilesSidebarWidth: (width) => {
    saveSettings({ filesSidebarWidth: width });
    set({ filesSidebarWidth: width });
  },
  setFilesDetailWidth: (width) => {
    saveSettings({ filesDetailWidth: width });
    set({ filesDetailWidth: width });
  },
  setFilesShowDetails: (show) => {
    saveSettings({ filesShowDetails: show });
    set({ filesShowDetails: show });
  },
  setFilesPreviewPane: (on) => {
    saveSettings({ filesPreviewPane: on });
    set({ filesPreviewPane: on });
  },
  setFilesPaneListWidth: (width) => {
    saveSettings({ filesPaneListWidth: width });
    set({ filesPaneListWidth: width });
  },
  setFilesSort: (sort, order) => {
    saveSettings({ filesSort: sort, filesOrder: order });
    set({ filesSort: sort, filesOrder: order });
  },
  setNotesSidebarWidth: (width) => {
    saveSettings({ notesSidebarWidth: width });
    set({ notesSidebarWidth: width });
  },
  setNotesInfoWidth: (width) => {
    saveSettings({ notesInfoWidth: width });
    set({ notesInfoWidth: width });
  },
  setNotesSidePanel: (open) => {
    saveSettings({ notesSidePanel: open });
    set({ notesSidePanel: open });
  },
  setTaskDetailWidth: (width) => {
    saveSettings({ taskDetailWidth: width });
    set({ taskDetailWidth: width });
  },
  setFilesView: (view) => {
    saveSettings({ filesView: view });
    set({ filesView: view });
  },
  setFilesPlaceView: (place, view) => {
    const views = { ...get().filesPlaceViews, [place]: view };
    saveSettings({ filesPlaceViews: views });
    set({ filesPlaceViews: views });
  },
  setTaskNotesRaw: (raw) => {
    saveSettings({ taskNotesRaw: raw });
    set({ taskNotesRaw: raw });
  },
  setMessageListHeight: (height) => {
    saveSettings({ messageListHeight: height });
    set({ messageListHeight: height });
  },
  setReadingPane: (position) => {
    const last = position === "off" ? undefined : position;
    saveSettings({ readingPane: position, ...(last ? { lastReadingPane: last } : {}) });
    set({ readingPane: position, ...(last ? { lastReadingPane: last } : {}) });
  },
  setConversationView: (on) => {
    saveSettings({ conversationView: on });
    set({ conversationView: on });
  },
  setMarkReadDelay: (seconds) => set({ markReadDelay: seconds }),
  setAfterDelete: (choice) => set({ afterDelete: choice }),
  setLongPress: (action) => set({ longPress: action }),
  setSelectHintSeen: (seen) => set({ selectHintSeen: seen }),
  setListAvatars: (phone, wide) => set({ listAvatarsPhone: phone, listAvatarsWide: wide }),
  setDensity: (density) => set({ density }),
  setTheme: (theme) => set({ theme }),
  // A selection belongs to the list it was made in: a new search, or going in
  // or out of the search results, ends it.
  setSearchQuery: (query) =>
    set((s) => (s.searchQuery === query ? {} : { searchQuery: query, selectedMessageUids: [], bulkSelectMode: false })),
  setSearchActive: (active) =>
    set((s) => (s.searchActive === active ? {} : { searchActive: active, selectedMessageUids: [], bulkSelectMode: false })),
  setMobileSearchOpen: (open) => set({ mobileSearchOpen: open }),
  clearSearch: () =>
    set((s) => ({
      searchQuery: "",
      searchActive: false,
      searchResultCount: null,
      ...(s.searchActive ? { selectedMessageUids: [], bulkSelectMode: false } : {}),
    })),
  // On a phone, Settings opens at its list of tabs.
  setViewMode: (mode) =>
    set((s) =>
      mode === "settings" && s.viewMode !== "settings" && isPhoneLayout()
        ? { viewMode: mode, settingsTab: "" }
        : { viewMode: mode },
    ),
  setSettingsTab: (tab) => set((s) => (tab === s.settingsTab ? { settingsTab: tab } : { settingsTab: tab, settingsQuery: "" })),
  setSettingsTabQuery: (tab, query) => set({ settingsTab: tab, settingsQuery: query }),
  taskListId: readOpenTaskList(),
  taskId: null,
  makeTaskFor: null,
  setTaskSelection: (listId, taskId) => {
    rememberOpenTaskList(listId);
    set({ taskListId: listId, taskId });
  },
  chatRoomId: null,
  setChatRoom: (roomId) => set({ chatRoomId: roomId }),
  chatFocusEventId: null,
  setChatFocus: (eventId) => set({ chatFocusEventId: eventId }),
  calendarFocus: null,
  setCalendarFocus: (key) => set({ calendarFocus: key }),
  boardInviteFocus: null,
  setBoardInviteFocus: (room) => set({ boardInviteFocus: room }),
  boardChangedFocus: null,
  setBoardChangedFocus: (listId) => set({ boardChangedFocus: listId }),
  contactId: null,
  setContact: (id, show = false) => set(show ? { contactId: id, viewMode: "contacts" } : { contactId: id }),
  sharedContacts: null,
  setSharedContacts: (shared) => set({ sharedContacts: shared }),
  filesPlace: null,
  setFilesPlace: (place, show = false) => set(show ? { filesPlace: place, viewMode: "files" } : { filesPlace: place }),
  notesPlace: null,
  setNotesPlace: (place, show = false) => set(show ? { notesPlace: place, viewMode: "notes" } : { notesPlace: place }),
  windowPlace: null,
  setWindowPlace: (place) =>
    set((s) =>
      s.windowPlace?.view === place?.view && s.windowPlace?.label === place?.label ? s : { windowPlace: place },
    ),
  chatSearchQuery: "",
  setChatSearchQuery: (query) => set({ chatSearchQuery: query }),
  globalSearchOpen: false,
  globalSearchSeed: "",
  setGlobalSearchOpen: (open, query = "") => set({ globalSearchOpen: open, globalSearchSeed: open ? query : "" }),
  searchSeed: null,
  setSearchSeed: (seed) => set({ searchSeed: seed }),
  filesFocus: null,
  setFilesFocus: (id) => set({ filesFocus: id }),
  setMakeTaskFor: (target) => set({ makeTaskFor: target }),
  toggleBulkSelect: (uid) =>
    set((state) => {
      const exists = state.selectedMessageUids.includes(uid);
      const next = exists
        ? state.selectedMessageUids.filter((id) => id !== uid)
        : [...state.selectedMessageUids, uid];
      return {
        selectedMessageUids: next,
        bulkSelectMode: next.length > 0 ? true : state.bulkSelectMode,
      };
    }),
  selectAllMessages: (uids) => set({ selectedMessageUids: uids, bulkSelectMode: true }),
  clearBulkSelection: () => set({ selectedMessageUids: [], bulkSelectMode: false }),
  setSelectAllMatching: (on) =>
    set((s) => ({ selectAllMatchingFor: on && s.selectedMessageUids.length > 0 ? s.selectedMessageUids : null })),
  setBulkSelectMode: (mode) =>
    set({ bulkSelectMode: mode, selectedMessageUids: mode ? [] : [] }),
  setShortcutsOpen: (open) => set({ shortcutsOpen: open }),
  setSnoozeMenuOpen: (open) => set({ snoozeMenuOpen: open }),
  setMoveMenuOpen: (open) => set({ moveMenuOpen: open }),
  setTagMenuOpen: (open) => set({ tagMenuOpen: open }),
  setShortcutPreset: (preset) => set({ shortcutPreset: preset }),
  setShortcutOverrides: (overrides) => set({ shortcutOverrides: overrides }),
  setShortcutAdvanced: (on) => set({ shortcutAdvanced: on }),
  setOutboxOpen: (open) => set({ outboxOpen: open }),
  setCommandPaletteOpen: (open, query = "") => set({ commandPaletteOpen: open, commandPaletteSeed: open ? query : "" }),
  setKeyboardNav: (active) => set({ keyboardNav: active }),
  setComposeFormat: (format) => set({ composeFormat: format }),
  setAnimationModeState: ({ storedMode, effectiveMode }) =>
    set({
      storedAnimationMode: storedMode,
      effectiveAnimationMode: effectiveMode,
    }),
  isAnimationOff: () => useUiStore.getState().effectiveAnimationMode === "off",
  setSearchSortOrder: (order) => set({ searchSortOrder: order }),
  setSearchResultCount: (count) => set({ searchResultCount: count }),
  setMobilePanelView: (view) => set({ mobilePanelView: view }),
  setReadingBodyMode: (mode) => set({ readingBodyMode: mode, readingShowHeaders: false }),
  toggleReadingBodyMode: () =>
    set((s) => ({ readingBodyMode: s.readingBodyMode === "html" ? "plain" : "html", readingShowHeaders: false })),
  toggleReadingShowHeaders: () =>
    set((s) => ({ readingShowHeaders: !s.readingShowHeaders })),
}));
