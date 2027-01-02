/**
 * The settings: their tabs (grouped as in the settings sidebar), the links that
 * moved, and a declarative index of the settings that the search in Settings
 * finds. Each indexed setting names the tab it lives on and the id of its row,
 * which the tab's component puts on that row so a search result can scroll to it.
 *
 * Labels, descriptions and search keywords are in the messages files
 * (settings.groups, settings.tabs, settings.index.<key>), read when asked for,
 * so they follow the language. Keep the index labels the same as the row
 * labels in the components. Search matches the language shown and English.
 */
import { translate } from "@/lib/i18n";
import { EN_MESSAGES } from "@/lib/i18n/messages";
import { getI18nState } from "@/lib/i18n/runtime";

export type SettingsTabId =
  | "appearance"
  | "reading"
  | "shortcuts"
  | "composing"
  | "mobile"
  | "search"
  | "notifications"
  | "accounts"
  | "import"
  | "templates"
  | "tags"
  | "filters"
  | "vacation"
  | "calendars"
  | "contacts"
  | "chat"
  | "notes"
  | "files"
  | "security"
  | "access"
  | "sharing"
  | "status"
  | "activity"
  | "users"
  | "sso"
  | "about";

/**
 * Server features a tab or setting needs (see /api/health capabilities).
 * "admin" also needs the signed-in account to be an administrator.
 */
/** "browser": not in the Android app (it has settings of its own there). */
/** "chat": chat is set up on this server (GET /api/chat/state). */
/** "webhooks": outgoing webhooks are on (not in the demo, nor with WEBHOOKS_ENABLED=false). */
/** "files_webdav": Files over WebDAV (FILES_ENABLED, not in the demo). */
/** "calendar_dav": Rave's calendars over CalDAV (CALDAV_SERVER_ENABLED, not in the demo). */
/** "contacts_dav": Rave's contacts over CardDAV (CARDDAV_SERVER_ENABLED, not in the demo). */
/** "notebook": Notes (NOTES_ENABLED, not in the demo). */
/** "files_sharing": Files shared between users (FILES_SHARING, not in the demo). */
/** "public_links": public links to Files items (FILES_PUBLIC_LINKS, not in the demo). */
/** "files": Files (FILES_ENABLED). */
/** "mail_files": mail imported from a file (mbox, .eml, .pst; needs other accounts, not in the demo). */
/** "takeout": a Google Takeout archive can be imported (its mail, or its Drive into Files). */
/** "calendar_booking": booking pages, share links and meeting polls (not in the demo). */
/** "translate": the reading pane can translate messages (TRANSLATE_ENABLED). */
export type SettingsRequirement =
  | "pgp"
  | "password_change"
  | "fetch_accounts"
  | "identity_smtp"
  | "admin"
  | "browser"
  | "mcp"
  | "chat"
  | "webhooks"
  | "files_webdav"
  | "calendar_dav"
  | "contacts_dav"
  | "notebook"
  | "files_sharing"
  | "public_links"
  | "files"
  | "mail_files"
  | "takeout"
  | "calendar_booking"
  | "translate";

export type SettingsGroupId =
  | "myAccount"
  | "general"
  | "mail"
  | "calendar"
  | "contacts"
  | "chat"
  | "notes"
  | "files"
  | "server"
  | "admin"
  | "help";

export interface SettingsTab {
  id: SettingsTabId;
  label: string;
  requires?: SettingsRequirement;
}

export interface SettingsGroup {
  id: SettingsGroupId;
  label: string;
  tabs: SettingsTab[];
}

type TabDef = Omit<SettingsTab, "label">;

const GROUPS: { id: SettingsGroupId; tabs: TabDef[] }[] = [
  {
    // Everything about you: your accounts (the mailbox you sign in to, your
    // other accounts and the servers mail goes out through, with every
    // address), how you sign in and your PGP keys (Security, with the Rave
    // accounts signed in here).
    id: "myAccount",
    tabs: [
      { id: "accounts" },
      // Import & export: moving into Rave (pick the source, get a checklist
      // of what comes over) and everything that can be taken out.
      { id: "import" },
      { id: "security" },
      // Apps & access: everything that gets in without the password (AI
      // agents' tokens, apps connected by signing in, app passwords for
      // calendars and Files, unread-count tokens), in one list; below it the
      // webhooks, which send out (once a tab of their own).
      { id: "access" },
      // Sharing: what others share with you and what you share (calendars,
      // boards, Files, shared mailboxes), next to the other ways in to your data.
      { id: "sharing" },
    ],
  },
  {
    id: "general",
    tabs: [
      { id: "appearance" },
      { id: "reading" },
      // Keyboard shortcuts: the set and every action's and palette command's keys (#168; once under Reading).
      { id: "shortcuts" },
      { id: "composing" },
      { id: "mobile" },
      { id: "search" },
      { id: "notifications" },
      // Tags: one list for Mail, Files and Notes (archiving a mail folder as tags is on it too).
      { id: "tags" },
    ],
  },
  {
    id: "mail",
    tabs: [{ id: "templates" }, { id: "filters" }, { id: "vacation" }],
  },
  {
    id: "calendar",
    tabs: [{ id: "calendars" }],
  },
  {
    // How contacts are compared (duplicates); their address books are under Accounts.
    id: "contacts",
    tabs: [{ id: "contacts" }],
  },
  {
    // Only where the server has chat (Matrix and its bridges).
    id: "chat",
    tabs: [{ id: "chat", requires: "chat" }],
  },
  {
    // Notes: importing from Trilium and exporting as Markdown (only where Notes are on).
    id: "notes",
    tabs: [{ id: "notes", requires: "notebook" }],
  },
  {
    // Files: searchable PDFs of scans, scan folders (only where Files are on).
    id: "files",
    tabs: [{ id: "files", requires: "files" }],
  },
  {
    // About the install, not about you; and the Activity log of what Rave
    // did on your behalf (each user sees only their own).
    id: "server",
    tabs: [{ id: "status" }, { id: "activity" }],
  },
  {
    // Only for administrators (RAVE_ADMINS) on a server with a user directory.
    id: "admin",
    tabs: [
      { id: "users", requires: "admin" },
      { id: "sso", requires: "admin" },
    ],
  },
  {
    // About Rave itself: version, docs, where to report, credits. Last, for everyone.
    id: "help",
    tabs: [{ id: "about" }],
  },
];

const tabWithLabel = (tab: TabDef): SettingsTab => ({ ...tab, label: translate("settings.tabs")(tab.id) });

/** The groups and tabs, labelled in the language shown. */
export function settingsGroups(): SettingsGroup[] {
  const t = translate("settings.groups");
  return GROUPS.map((g) => ({ id: g.id, label: t(g.id), tabs: g.tabs.map(tabWithLabel) }));
}

export const DEFAULT_SETTINGS_TAB: SettingsTabId = "appearance";

/** Tabs that were renamed or split: old #/settings/<tab> links land here. */
export const LEGACY_SETTINGS_TABS: Record<string, SettingsTabId> = {
  display: "appearance",
  // Identities, Other accounts, the Google accounts, then Mailbox and
  // Connected accounts all became Accounts (straight there, no chains); the
  // Account tab (Rave sign-ins), later Sign-in, is the top of Security.
  identities: "accounts",
  otherAccounts: "accounts",
  mailbox: "accounts",
  connected: "accounts",
  account: "security",
  signin: "security",
  // AI agents, and the app tokens and app passwords under Security, became Apps & access.
  agents: "access",
  tokens: "access",
  appTokens: "access",
  webdav: "access",
  caldav: "access",
  // Webhooks became a section of Apps & access.
  webhooks: "access",
  // PGP keys (once a tab of their own under My account) became a section of Security.
  pgp: "security",
};

const ALL_TABS: TabDef[] = GROUPS.flatMap((g) => g.tabs);

/**
 * Tabs that became a section of another tab: old links open that tab and
 * scroll to the section (the id of its row).
 */
export const LEGACY_SETTINGS_ANCHORS: Record<string, string> = {
  account: "setting-accounts",
  signin: "setting-accounts",
  webhooks: "setting-webhooks",
  pgp: "setting-pgp-keys",
};

/** A tab, labelled in the language shown. */
export function settingsTab(id: string): SettingsTab | undefined {
  const tab = ALL_TABS.find((t) => t.id === id);
  return tab && tabWithLabel(tab);
}

/** A tab id from a URL, with moved tabs mapped to where they went. */
export function normalizeSettingsTab(tab: string | null | undefined): string | null {
  if (!tab) return null;
  return LEGACY_SETTINGS_TABS[tab] ?? tab;
}

/** The groups with the tabs this server offers. */
export function availableGroups(has: (r: SettingsRequirement) => boolean): SettingsGroup[] {
  return settingsGroups().map((g) => ({ ...g, tabs: g.tabs.filter((t) => !t.requires || has(t.requires)) })).filter(
    (g) => g.tabs.length > 0,
  );
}

/** Keys of settings.index in the messages: label, description, keywords. */
type IndexKey = keyof (typeof EN_MESSAGES)["settings"]["index"];

interface IndexDef {
  tab: SettingsTabId;
  /** Id of the setting's row (scrolled to and highlighted). */
  id: string;
  key: IndexKey;
  requires?: SettingsRequirement;
}

export interface SettingsEntry extends IndexDef {
  label: string;
  description?: string;
  /** Other words people search for. */
  keywords?: string[];
}

export const SETTINGS_INDEX: IndexDef[] = [
  // Appearance
  { tab: "appearance", id: "setting-theme", key: "theme" },
  { tab: "appearance", id: "setting-palette", key: "palette" },
  { tab: "appearance", id: "setting-text-contrast", key: "textContrast" },
  { tab: "appearance", id: "setting-density", key: "density" },
  { tab: "appearance", id: "setting-reading-buttons", key: "readingButtons" },
  { tab: "appearance", id: "setting-animations", key: "animations" },
  { tab: "appearance", id: "setting-language", key: "language" },
  { tab: "appearance", id: "setting-date-format", key: "dateFormat" },
  // Reading
  { tab: "reading", id: "setting-reading-pane", key: "readingPane" },
  { tab: "reading", id: "setting-conversation-view", key: "conversationView" },
  { tab: "reading", id: "setting-archive-by-year", key: "archiveByYear" },
  { tab: "reading", id: "setting-inbox-by-account", key: "inboxByAccount" },
  { tab: "reading", id: "setting-inbox-type", key: "inboxType" },
  { tab: "reading", id: "setting-split-inbox", key: "splitInbox" },
  { tab: "reading", id: "setting-account-dots", key: "accountDots" },
  { tab: "reading", id: "setting-darken-light-emails", key: "darkenLightEmails" },
  { tab: "reading", id: "setting-mark-read", key: "markRead" },
  { tab: "reading", id: "setting-after-delete", key: "afterDelete" },
  { tab: "reading", id: "setting-nav-next-unread", key: "navNextUnread" },
  { tab: "reading", id: "setting-quick-filters", key: "quickFilters" },
  { tab: "reading", id: "setting-sender-images", key: "senderImages" },
  { tab: "reading", id: "setting-list-avatars", key: "listAvatars" },
  { tab: "reading", id: "setting-remote-images", key: "remoteImages" },
  { tab: "reading", id: "setting-translate", key: "translateOffer", requires: "translate" },
  { tab: "reading", id: "setting-translate-never", key: "translateNever", requires: "translate" },
  { tab: "reading", id: "setting-snooze", key: "snooze" },
  // Composing
  { tab: "composing", id: "setting-compose-format", key: "composeFormat" },
  { tab: "composing", id: "setting-undo-send", key: "undoSend" },
  { tab: "composing", id: "setting-inserted-images", key: "insertedImages" },
  // Mobile
  { tab: "mobile", id: "setting-swipe-list", key: "swipeList" },
  { tab: "mobile", id: "setting-press-and-hold", key: "pressAndHold" },
  { tab: "mobile", id: "setting-swipe-reader", key: "swipeReader" },
  { tab: "mobile", id: "setting-notification-actions", key: "notificationActions" },
  { tab: "mobile", id: "setting-mobile-nav", key: "mobileNav" },
  { tab: "mobile", id: "setting-mobile-compose", key: "mobileCompose" },
  // Search
  { tab: "search", id: "setting-search-indexing", key: "searchIndexing" },
  // Notifications: every kind on one page. The words of the places they came
  // from (quiet hours, push devices, snooze…) are keywords, so old searches land here.
  { tab: "notifications", id: "setting-notifications", key: "notifications" },
  { tab: "notifications", id: "setting-notify-folders", key: "notifyFolders" },
  { tab: "notifications", id: "setting-muted-conversations", key: "mutedConversations" },
  { tab: "notifications", id: "setting-notifications-this-device", key: "notificationsThisDevice", requires: "browser" },
  { tab: "notifications", id: "setting-push-devices", key: "pushDevices" },
  { tab: "notifications", id: "setting-notification-sound", key: "notificationSound" },
  { tab: "notifications", id: "setting-notification-pictures", key: "notificationPictures" },
  { tab: "notifications", id: "setting-mail-conversations", key: "notificationMailConversations" },
  { tab: "notifications", id: "setting-do-not-disturb", key: "doNotDisturb" },
  { tab: "notifications", id: "setting-test-notification", key: "testNotification" },
  { tab: "notifications", id: "setting-chat-notifications", key: "chatNotifications", requires: "chat" },
  { tab: "notifications", id: "setting-chat-notifications", key: "chatSignIns", requires: "chat" },
  { tab: "notifications", id: "setting-muted-chats", key: "mutedChats", requires: "chat" },
  { tab: "notifications", id: "setting-reminder-notifications", key: "reminderNotifications" },
  { tab: "notifications", id: "setting-board-notifications", key: "boardNotifications", requires: "chat" },
  { tab: "notifications", id: "setting-account-notices", key: "accountNotices" },
  // Keyboard shortcuts (once at the end of Reading)
  { tab: "shortcuts", id: "setting-shortcut-set", key: "shortcutSet" },
  { tab: "shortcuts", id: "setting-shortcut-keys", key: "shortcutKeys" },
  { tab: "shortcuts", id: "setting-shortcuts", key: "shortcuts" },
  // Accounts
  { tab: "accounts", id: "setting-accounts-overview", key: "accountsOverview" },
  { tab: "accounts", id: "setting-accounts-overview", key: "identities" },
  { tab: "accounts", id: "setting-accounts-overview", key: "signatures" },
  { tab: "accounts", id: "setting-accounts-overview", key: "replyTo" },
  { tab: "accounts", id: "setting-accounts-overview", key: "sendThrough", requires: "identity_smtp" },
  { tab: "accounts", id: "setting-mailbox", key: "mailbox" },
  { tab: "accounts", id: "setting-auto-empty", key: "autoEmpty" },
  // + Add and each kind of account it offers: a result opens the chooser at that choice
  // (lib/addSources; the tests check every choice has an entry).
  { tab: "accounts", id: "setting-add", key: "addAccount" },
  { tab: "accounts", id: "setting-add-gmail", key: "addGmail", requires: "fetch_accounts" },
  { tab: "accounts", id: "setting-add-microsoft", key: "addMicrosoft", requires: "fetch_accounts" },
  { tab: "accounts", id: "setting-add-imap", key: "addImap", requires: "fetch_accounts" },
  { tab: "accounts", id: "setting-add-jmap", key: "addJmap", requires: "fetch_accounts" },
  { tab: "accounts", id: "setting-add-address", key: "addAddress" },
  { tab: "accounts", id: "setting-add-smtp", key: "addSmtp", requires: "identity_smtp" },
  { tab: "accounts", id: "setting-add-google", key: "addGoogle" },
  { tab: "accounts", id: "setting-add-caldav", key: "addCaldav" },
  { tab: "accounts", id: "setting-add-subscription", key: "addSubscription" },
  { tab: "accounts", id: "setting-add-immich", key: "addImmich" },
  { tab: "accounts", id: "setting-add-rave", key: "addRave" },
  { tab: "accounts", id: "setting-add-chat-whatsapp", key: "addChatWhatsapp", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-signal", key: "addChatSignal", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-telegram", key: "addChatTelegram", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-gmessages", key: "addChatGmessages", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-slack", key: "addChatSlack", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-facebook", key: "addChatFacebook", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-instagram", key: "addChatInstagram", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-linkedin", key: "addChatLinkedin", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-bluesky", key: "addChatBluesky", requires: "chat" },
  { tab: "accounts", id: "setting-add-chat-twitter", key: "addChatTwitter", requires: "chat" },
  { tab: "accounts", id: "setting-connected-accounts", key: "connectedAccounts" },
  { tab: "accounts", id: "setting-connected-accounts", key: "otherAccounts", requires: "fetch_accounts" },
  { tab: "accounts", id: "setting-connected-accounts", key: "accountSmtp", requires: "identity_smtp" },
  { tab: "accounts", id: "setting-connected-accounts", key: "deliverFolder", requires: "fetch_accounts" },
  { tab: "accounts", id: "setting-connected-accounts", key: "googleCalendars" },
  // Chat accounts (WhatsApp, Signal…) are on Accounts; Chat keeps how chat behaves.
  { tab: "accounts", id: "setting-connected-accounts", key: "chatNetworks", requires: "chat" },
  { tab: "accounts", id: "setting-outgoing-servers", key: "outgoingServers", requires: "identity_smtp" },
  // Import & export and each source and export it offers: a result opens the
  // page at that source (lib/importSources; the tests check every source and
  // export has an entry). After the accounts, so "gmail" finds + Add first.
  { tab: "import", id: "setting-import", key: "importExport" },
  { tab: "import", id: "setting-import-gmail", key: "importGmail", requires: "fetch_accounts" },
  { tab: "import", id: "setting-import-outlook", key: "importOutlook", requires: "fetch_accounts" },
  { tab: "import", id: "setting-import-imap", key: "importImap", requires: "fetch_accounts" },
  { tab: "import", id: "setting-import-takeout", key: "importTakeout", requires: "takeout" },
  { tab: "import", id: "setting-import-drive", key: "importDrive", requires: "files" },
  { tab: "import", id: "setting-import-paperless", key: "importPaperless", requires: "files" },
  { tab: "import", id: "setting-import-mbox", key: "importMbox", requires: "mail_files" },
  { tab: "import", id: "setting-import-eml", key: "importEml", requires: "mail_files" },
  { tab: "import", id: "setting-import-pst", key: "importPst", requires: "mail_files" },
  { tab: "import", id: "setting-import-vcf", key: "importVcf" },
  { tab: "import", id: "setting-import-csv", key: "importCsv" },
  { tab: "import", id: "setting-import-ics", key: "importIcs" },
  { tab: "import", id: "setting-import-trilium", key: "importTrilium", requires: "notebook" },
  { tab: "import", id: "setting-import-pgp", key: "importPgp", requires: "pgp" },
  { tab: "import", id: "setting-export-mail", key: "exportMail" },
  { tab: "import", id: "setting-export-contacts", key: "exportContacts" },
  { tab: "import", id: "setting-export-calendars", key: "exportCalendars", requires: "calendar_dav" },
  { tab: "import", id: "setting-export-files", key: "exportFiles", requires: "files_webdav" },
  { tab: "import", id: "setting-export-notes", key: "exportNotes", requires: "notebook" },
  { tab: "import", id: "setting-export-pgp", key: "exportPgp", requires: "pgp" },
  // Tags (General)
  { tab: "tags", id: "setting-tags", key: "tags" },
  { tab: "tags", id: "setting-tags", key: "newTag" },
  { tab: "tags", id: "setting-tags", key: "tagsSidebar" },
  { tab: "tags", id: "setting-archive-as-tags", key: "archiveAsTags" },
  // Mail
  { tab: "templates", id: "setting-templates", key: "templates" },
  { tab: "filters", id: "setting-filters", key: "filters" },
  { tab: "filters", id: "setting-filter-suggestions", key: "filterSuggestions" },
  { tab: "vacation", id: "setting-vacation", key: "vacation" },
  // Calendar
  { tab: "calendars", id: "setting-week-start", key: "weekStart" },
  { tab: "calendars", id: "setting-week-numbers", key: "weekNumbers" },
  { tab: "calendars", id: "setting-month-density", key: "monthDensity" },
  { tab: "calendars", id: "setting-calendar-tasks", key: "calendarTasks" },
  { tab: "calendars", id: "setting-calendar-sharing", key: "calendarSharing" },
  { tab: "calendars", id: "setting-calendar-bookings", key: "calendarBookings", requires: "calendar_booking" },
  { tab: "calendars", id: "setting-calendar-accounts", key: "calendarAccounts" },
  // Contacts
  { tab: "contacts", id: "setting-phone-country", key: "phoneCountry" },
  { tab: "contacts", id: "setting-contacts-accounts", key: "contactsAccounts" },
  // Chat
  { tab: "notes", id: "setting-notes-import", key: "notesImport", requires: "notebook" },
  { tab: "notes", id: "setting-notes-export", key: "notesExport", requires: "notebook" },
  // Files
  { tab: "files", id: "setting-searchable-pdf", key: "searchablePdf", requires: "files" },
  { tab: "files", id: "setting-searchable-existing", key: "searchableExisting", requires: "files" },
  { tab: "files", id: "setting-scan-folders", key: "scanFolders", requires: "files" },
  { tab: "files", id: "setting-files-retention", key: "filesRetention", requires: "files" },
  { tab: "files", id: "setting-files-duplicates", key: "filesDuplicates", requires: "files" },
  { tab: "files", id: "setting-files-views", key: "filesViews", requires: "files" },
  { tab: "files", id: "setting-document-fields", key: "documentFields", requires: "files" },
  { tab: "files", id: "setting-doc-rules", key: "documentRules", requires: "files" },
  { tab: "chat", id: "setting-chat", key: "chat", requires: "chat" },
  { tab: "chat", id: "setting-chat-networks", key: "chatAccounts", requires: "chat" },
  { tab: "chat", id: "setting-chat-layout", key: "chatLayout", requires: "chat" },
  { tab: "chat", id: "setting-chat-typing", key: "chatTyping", requires: "chat" },
  { tab: "chat", id: "setting-chat-status-updates", key: "chatStatusUpdates", requires: "chat" },
  { tab: "chat", id: "setting-chat-search", key: "chatSearch", requires: "chat" },
  { tab: "chat", id: "setting-chat-keep-deleted", key: "chatKeepDeleted", requires: "chat" },
  { tab: "chat", id: "setting-chat-board-sharing", key: "chatBoardSharing", requires: "chat" },
  { tab: "chat", id: "setting-chat-notify-pointer", key: "chatNotificationsPointer", requires: "chat" },
  // Security and status
  // Signed in here (once the Sign-in tab): the top of Security.
  { tab: "security", id: "setting-accounts", key: "accounts" },
  { tab: "security", id: "setting-sign-out", key: "signOut" },
  { tab: "security", id: "setting-password", key: "password", requires: "password_change" },
  { tab: "security", id: "setting-authenticator", key: "authenticator" },
  { tab: "security", id: "setting-passkeys", key: "passkeys" },
  { tab: "security", id: "setting-second-factor-passkeys", key: "secondFactorPasskeys" },
  { tab: "security", id: "setting-sessions", key: "sessions" },
  // PGP keys (once a tab of their own): a section of Security, same row id.
  { tab: "security", id: "setting-pgp-keys", key: "pgpKeys", requires: "pgp" },
  { tab: "security", id: "setting-smime-certs", key: "smimeCerts" },
  // Apps & access (row ids as they were under Security and AI agents, so old searches land on the same rows)
  { tab: "access", id: "setting-access", key: "appsAccess" },
  { tab: "access", id: "setting-app-tokens", key: "appTokens" },
  { tab: "access", id: "setting-files-webdav", key: "filesWebdav", requires: "files_webdav" },
  { tab: "access", id: "setting-calendar-dav", key: "calendarDav", requires: "calendar_dav" },
  { tab: "access", id: "setting-contacts-dav", key: "contactsDav", requires: "contacts_dav" },
  { tab: "access", id: "setting-mcp", key: "mcp", requires: "mcp" },
  { tab: "access", id: "setting-home-assistant", key: "homeAssistant", requires: "mcp" },
  // Sharing (each kind's place is findable here, and from its own app's tab)
  { tab: "sharing", id: "setting-sharing-overview", key: "sharingOverview" },
  { tab: "sharing", id: "setting-shared-with-me", key: "sharedWithMe" },
  { tab: "sharing", id: "setting-what-i-share", key: "whatIShare" },
  { tab: "sharing", id: "setting-public-links", key: "publicLinks", requires: "public_links" },
  { tab: "sharing", id: "setting-file-sharing", key: "fileSharing", requires: "files_sharing" },
  { tab: "sharing", id: "setting-external-people", key: "externalPeople", requires: "files_sharing" },
  // Also without chat: the row says boards need it.
  { tab: "sharing", id: "setting-board-sharing", key: "boardSharing" },
  // Webhooks (once a tab of their own): a section of Apps & access.
  { tab: "access", id: "setting-webhooks", key: "webhooks", requires: "webhooks" },
  { tab: "status", id: "setting-sync-status", key: "syncStatus" },
  { tab: "status", id: "setting-storage", key: "storage" },
  { tab: "status", id: "setting-rebuild-index", key: "rebuildIndex" },
  { tab: "status", id: "setting-clear-cache", key: "clearCache" },
  { tab: "status", id: "setting-version", key: "version" },
  { tab: "activity", id: "setting-activity-log", key: "activityLog" },
  { tab: "activity", id: "setting-activity-retention", key: "activityRetention" },
  // Administration
  { tab: "users", id: "setting-admin-users", key: "adminUsers", requires: "admin" },
  { tab: "users", id: "setting-admin-users", key: "adminAddUser", requires: "admin" },
  { tab: "users", id: "setting-admin-log", key: "adminLog", requires: "admin" },
  { tab: "users", id: "setting-admin-shared", key: "sharedMailboxes", requires: "admin" },
  { tab: "users", id: "setting-admin-external-users", key: "adminExternalUsers", requires: "admin" },
  { tab: "users", id: "setting-admin-translate", key: "adminTranslate", requires: "admin" },
  { tab: "sso", id: "setting-sso-admin", key: "ssoProviders", requires: "admin" },
  // About
  { tab: "about", id: "setting-about", key: "about" },
  // Not in the Android app (Google Play payments policy; see AboutSettings).
  { tab: "about", id: "setting-about-sponsor", key: "sponsor", requires: "browser" },
  { tab: "about", id: "setting-about-license", key: "license" },
];

type IndexText = { label: string; description?: string; keywords?: string };

const splitKeywords = (s: string | undefined) => (s ?? "").split(",").map((k) => k.trim()).filter(Boolean);

/** An indexed setting with its texts in the language shown. */
export function settingsEntry(def: IndexDef): SettingsEntry {
  const text = (getI18nState().messages.settings.index as Record<IndexKey, IndexText>)[def.key];
  return { ...def, label: text.label, description: text.description, keywords: splitKeywords(text.keywords) };
}

/** Lower case, accents kept apart so "morkt" also finds "mörkt". */
const fold = (s: string) => s.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");
const words = (s: string) => fold(s).split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/**
 * Settings matching a search: every word typed must start a word of the
 * setting's label, description, keywords or tab name, in the language shown
 * (or English, so "dark" still finds Theme in Swedish). The best matches (by
 * the label) come first.
 */
export function searchSettings(query: string, has: (r: SettingsRequirement) => boolean = () => true): SettingsEntry[] {
  const terms = words(query);
  if (terms.length === 0) return [];
  const english = EN_MESSAGES.settings.index as Record<IndexKey, IndexText>;
  const scored: { entry: SettingsEntry; score: number; order: number }[] = [];
  SETTINGS_INDEX.forEach((def, order) => {
    if (def.requires && !has(def.requires)) return;
    const tab = settingsTab(def.tab);
    if (tab?.requires && !has(tab.requires)) return;
    const entry = settingsEntry(def);
    const en = english[def.key];
    const label = words(entry.label);
    const keywords = [...(entry.keywords ?? []), ...splitKeywords(en.keywords), en.label].flatMap(words);
    const rest = [
      ...words(entry.description ?? ""),
      ...words(tab?.label ?? ""),
      ...words(en.description ?? ""),
      ...words(EN_MESSAGES.settings.tabs[def.tab]),
    ];
    let score = 0;
    for (const term of terms) {
      // In the label and one of its keywords as well: ahead of a label that only has the word
      // ("konto" finds Connected accounts before "Visa inkorgen per konto").
      if (label.some((w) => w.startsWith(term))) score += (label[0].startsWith(term) ? 4 : 3) + (keywords.includes(term) ? 0.5 : 0);
      else if (keywords.some((w) => w === term)) score += 2.5;
      else if (keywords.some((w) => w.startsWith(term))) score += 2;
      else if (rest.some((w) => w.startsWith(term))) score += 1;
      else return;
    }
    scored.push({ entry, score, order });
  });
  return scored.sort((a, b) => b.score - a.score || a.order - b.order).map((s) => s.entry);
}
