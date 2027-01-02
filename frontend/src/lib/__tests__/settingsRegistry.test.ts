import { afterEach, describe, expect, it } from "vitest";
import { setTestLocale } from "@/test/intl";
import {
  availableGroups,
  LEGACY_SETTINGS_ANCHORS,
  LEGACY_SETTINGS_TABS,
  normalizeSettingsTab,
  searchSettings,
  settingsEntry,
  settingsGroups,
  SETTINGS_INDEX,
  settingsTab,
  type SettingsRequirement,
} from "../settingsRegistry";
import { addTargetId, ADD_SOURCES, CHAT_ADD_SOURCES } from "../addSources";
import { EXPORT_KINDS, EXPORT_REQUIRES, exportTargetId, IMPORT_SOURCES, importTargetId, SOURCES } from "../importSources";

const all = () => true;
const top = (q: string, has: (r: SettingsRequirement) => boolean = all) => {
  const [first] = searchSettings(q, has);
  return first ? `${settingsTab(first.tab)?.label} › ${first.label}` : null;
};

describe("settings registry", () => {
  it("lists every indexed setting under a tab that exists, with an anchor id", () => {
    for (const entry of SETTINGS_INDEX) {
      expect(settingsTab(entry.tab), entry.key).toBeDefined();
      expect(settingsEntry(entry).label, entry.key).toBeTruthy();
      expect(entry.id).toMatch(/^setting-[a-z0-9-]+$/);
    }
    const tabs = settingsGroups().flatMap((g) => g.tabs.map((t) => t.id));
    expect(new Set(tabs).size).toBe(tabs.length);
    expect(settingsGroups().map((g) => g.label)).toEqual(["My account", "General", "Mail", "Calendar", "Contacts", "Chat", "Notes", "Files", "Server", "Administration", "Help"]);
  });

  it("finds the compact month view by what people call it", () => {
    for (const q of ["compact", "density", "font size", "text size", "month view", "smaller", "compact calendar"]) {
      expect(searchSettings(q).some((e) => e.id === "setting-month-density"), q).toBe(true);
    }
    expect(top("month view")).toBe("Calendars › Month view");
    expect(top("font size")).toBe("Calendars › Month view");
  });

  it("finds settings by label, description and synonyms", () => {
    expect(top("dark")).toBe("Appearance › Theme");
    expect(top("iso")).toBe("Appearance › Date format");
    expect(top("date")).toBe("Appearance › Date format");
    expect(top("swipe")).toBe("Mobile › Swipe actions");
    expect(top("press and hold")).toBe("Mobile › Press and hold");
    for (const q of ["long press", "select", "selection mode"]) {
      expect(searchSettings(q).some((e) => e.id === "setting-press-and-hold"), q).toBe(true);
    }
    expect(top("password")).toBe("Security › Password");
    expect(top("2fa")).toBe("Security › Authenticator app");
    expect(top("totp")).toBe("Security › Authenticator app");
    expect(top("out of office")).toBe("Vacation › Vacation responder");
    expect(top("signature")).toBe("Accounts › Signatures");
    expect(top("gmail")).toBe("Accounts › Add Gmail");
    expect(top("smtp")).toBe("Accounts › Add an outgoing server (SMTP)");
    expect(top("send through")).toBe("Accounts › Send through another server");
    expect(top("mailgun")).toBe("Accounts › Outgoing servers");
    expect(top("relay")).toBe("Accounts › Outgoing servers");
    expect(top("deliver folder")).toBe("Accounts › Deliver to folder");
    expect(top("shortcuts")).toBe("Keyboard shortcuts › Keyboard shortcuts");
    expect(top("shortcut set")).toBe("Keyboard shortcuts › Shortcut set");
    expect(top("thunderbird")).toBe("Keyboard shortcuts › Shortcut set");
    // Their own page (#168), by the words other apps use for it.
    for (const q of ["shortcuts", "keybindings", "hotkeys", "rebind", "command palette"]) {
      expect(searchSettings(q)[0]?.tab, q).toBe("shortcuts");
    }
    for (const q of ["keyboard", "gmail", "outlook"]) {
      expect(searchSettings(q).some((e) => e.id === "setting-shortcut-set"), q).toBe(true);
    }
    expect(top("Reindex")).toBe("Status › Rebuild search index");
    expect(top("searchable pdf")).toBe("Files › Make scans searchable");
    expect(top("make existing scans searchable")).toBe("Files › Make existing scans searchable");
    expect(top("scan folders")).toBe("Files › Scan folders");
    for (const q of ["scan", "presets", "shortcut", "home screen"]) {
      expect(searchSettings(q, () => true).some((e) => e.id === "setting-scan-folders"), q).toBe(true);
    }
    expect(searchSettings("scan folders", (r) => r !== "files").map((e) => e.id)).not.toContain("setting-scan-folders");
    // Filter rules (saving attachments to Files) shares the word.
    expect(searchSettings("paperless", () => true).map((e) => e.id)).toContain("setting-searchable-pdf");
    expect(searchSettings("paperless", (r) => r !== "files").map((e) => e.id)).not.toContain("setting-searchable-pdf");
    expect(top("quick filters")).toBe("Reading › Quick filters");
    expect(top("unread filter")).toBe("Reading › Quick filters");
    expect(top("chips")).toBe("Reading › Quick filters");
  });

  it("finds every place on the Notifications page by its new words and by the words of where it was", () => {
    const at = (q: string) => searchSettings(q).map((e) => e.id);
    expect(top("mail notifications")).toBe("Notifications › Mail notifications");
    expect(top("muted conversations")).toBe("Notifications › Muted conversations");
    expect(top("do not disturb")).toBe("Notifications › Do not disturb");
    expect(top("quiet hours")).toBe("Notifications › Do not disturb");
    expect(top("dnd")).toBe("Notifications › Do not disturb");
    expect(top("push devices")).toBe("Notifications › Devices that get notifications");
    expect(top("notification sound")).toBe("Notifications › Notification sound");
    expect(top("vibration")).toBe("Notifications › Notification sound");
    expect(top("chat notifications")).toBe("Notifications › Chat notifications");
    expect(top("muted chats")).toBe("Notifications › Chats with their own notifications");
    expect(top("mentions only")).toBe("Notifications › Chats with their own notifications");
    expect(top("board notifications")).toBe("Notifications › Board notifications");
    expect(top("new access")).toBe("Notifications › Account notices");
    expect(top("snooze")).toBe("Reading › Snooze mail");
    expect(at("snoozed")).toContain("setting-muted-chats");
    expect(at("reminders")).toContain("setting-reminder-notifications");
    expect(at("push")[0]).toBe("setting-notifications");
    // Every network's name finds chat's notifications.
    for (const net of ["whatsapp", "signal", "telegram", "slack", "discord", "messenger", "instagram", "google messages", "linkedin", "irc"]) {
      expect(at(net), net).toContain("setting-chat-notifications");
    }
    // Inside Chat, its pointer row finds them too.
    expect(at("chat notifications")).toContain("setting-chat-notify-pointer");
    // Boards and chat's rows only where chat is.
    const noChat = (q: string) => searchSettings(q, (r) => r !== "chat").map((e) => e.id);
    expect(noChat("board notifications")).not.toContain("setting-board-notifications");
    expect(noChat("muted chats")).not.toContain("setting-muted-chats");
    expect(noChat("do not disturb")).toContain("setting-do-not-disturb");
  });

  it("has one entry for each row of the Notifications page", () => {
    const ids = new Set(SETTINGS_INDEX.filter((e) => e.tab === "notifications").map((e) => e.id));
    for (const id of [
      "setting-notifications",
      "setting-notify-folders",
      "setting-muted-conversations",
      "setting-notifications-this-device",
      "setting-push-devices",
      "setting-notification-sound",
      "setting-notification-pictures",
      "setting-mail-conversations",
      "setting-do-not-disturb",
      "setting-test-notification",
      "setting-chat-notifications",
      "setting-muted-chats",
      "setting-reminder-notifications",
      "setting-board-notifications",
      "setting-account-notices",
    ]) {
      expect(ids.has(id), id).toBe(true);
    }
    // Nothing of it left on the tabs it moved from.
    expect(SETTINGS_INDEX.filter((e) => e.id === "setting-push-devices" || e.id === "setting-chat-notifications").every((e) => e.tab === "notifications")).toBe(true);
  });

  it("finds Signed in here on Security by its old and new words", () => {
    expect(top("sign out")).toBe("Security › Sign out");
    expect(top("log out")).toBe("Security › Sign out");
    expect(top("signed in here")).toBe("Security › Signed in here");
    expect(top("switch account")).toBe("Security › Signed in here");
    expect(searchSettings("sign-in").map((e) => e.id)).toContain("setting-accounts");
    expect(top("other rave account")).toBe("Security › Signed in here");
    // Not ahead of + Add on Accounts for a plain "add account".
    expect(top("add account")).toBe("Accounts › Add account");
    expect(SETTINGS_INDEX.filter((e) => e.id === "setting-accounts" || e.id === "setting-sign-out").every((e) => e.tab === "security")).toBe(true);
  });

  it("finds Webhooks on Apps & access by its words, only where the server has them", () => {
    expect(top("webhooks")).toBe("Apps & access › Webhooks");
    // Home Assistant's own section comes first (it connects in); webhooks tell it about mail.
    expect(searchSettings("home assistant").map((e) => e.id)).toContain("setting-webhooks");
    expect(top("outgoing webhook")).toBe("Apps & access › Webhooks");
    expect(searchSettings("webhooks", (r) => r !== "webhooks").map((e) => e.id)).not.toContain("setting-webhooks");
    expect(normalizeSettingsTab("webhooks")).toBe("access");
    expect(settingsTab("webhooks")).toBeUndefined();
  });

  it("finds connecting Home Assistant by its names and by MCP, only where agents are on", () => {
    expect(top("home assistant")).toBe("Apps & access › Home Assistant");
    expect(top("hass")).toBe("Apps & access › Home Assistant");
    expect(top("homeassistant")).toBe("Apps & access › Home Assistant");
    expect(searchSettings("mcp").map((e) => e.id)).toContain("setting-home-assistant");
    expect(searchSettings("home assistant", (r) => r !== "mcp").map((e) => e.id)).not.toContain("setting-home-assistant");
  });

  it("has an entry for every kind of account + Add offers, so a search never stops at a generic Add account", () => {
    const ids = new Set(SETTINGS_INDEX.map((e) => e.id));
    for (const source of [...ADD_SOURCES, ...CHAT_ADD_SOURCES]) expect(ids.has(addTargetId(source)), source).toBe(true);
    // The chat ones only where chat is set up, like the chooser.
    for (const source of CHAT_ADD_SOURCES) expect(SETTINGS_INDEX.find((e) => e.id === addTargetId(source))?.requires, source).toBe("chat");
    expect(ids.has(addTargetId())).toBe(true);
    // An address to send from, and one through another server (only where addresses can have one).
    expect(SETTINGS_INDEX.find((e) => e.id === addTargetId("address"))?.requires).toBeUndefined();
    expect(SETTINGS_INDEX.find((e) => e.id === addTargetId("smtp"))?.requires).toBe("identity_smtp");
    const at = (q: string) => searchSettings(q).map((e) => e.id);
    for (const q of ["alias", "send as", "from address"]) expect(at(q), q).toContain(addTargetId("address"));
    for (const q of ["smtp", "outgoing server", "send through"]) expect(at(q), q).toContain(addTargetId("smtp"));
  });

  it("has an entry for every import source and every export, each needing what the source needs", () => {
    const byId = new Map(SETTINGS_INDEX.map((e) => [e.id, e]));
    expect(byId.get(importTargetId())?.tab).toBe("import");
    for (const source of IMPORT_SOURCES) {
      const entry = byId.get(importTargetId(source));
      expect(entry, source).toBeDefined();
      expect(entry?.tab, source).toBe("import");
      expect(entry?.requires, source).toBe(SOURCES[source].requires);
    }
    for (const kind of EXPORT_KINDS) {
      const entry = byId.get(exportTargetId(kind));
      expect(entry, kind).toBeDefined();
      expect(entry?.requires, kind).toBe(EXPORT_REQUIRES[kind]);
    }
  });

  it("finds import sources by brand and format names, after the accounts to add", () => {
    const ids = (q: string, has: (r: SettingsRequirement) => boolean = all) => searchSettings(q, has).map((e) => e.id);
    for (const [q, id] of [
      ["pst", "setting-import-pst"],
      ["mbox", "setting-import-mbox"],
      ["eml", "setting-import-eml"],
      ["takeout", "setting-import-takeout"],
      ["trilium", "setting-import-trilium"],
      ["vcf", "setting-import-vcf"],
      ["csv", "setting-import-csv"],
    ] as const) {
      expect(ids(q)[0], q).toBe(id);
    }
    // The account to add stays first; the import is found too.
    expect(ids("gmail")[0]).toBe("setting-add-gmail");
    expect(ids("gmail")).toContain("setting-import-gmail");
    expect(ids("outlook")).toContain("setting-import-outlook");
    expect(ids("ics")).toContain("setting-import-ics");
    expect(ids("thunderbird")).toContain("setting-import-mbox");
    expect(ids("google drive")).toContain("setting-import-drive");
    expect(ids("export contacts")[0]).toBe("setting-export-contacts");
    // Mail from files needs other accounts (and no demo); without Files and them, no Takeout.
    expect(ids("pst", (r) => r !== "mail_files")).not.toContain("setting-import-pst");
    expect(ids("takeout", (r) => r !== "takeout")).not.toContain("setting-import-takeout");
  });

  it("finds each kind of account by its name and leads to its choice in + Add", () => {
    const first = (q: string, has: (r: SettingsRequirement) => boolean = all) => searchSettings(q, has)[0]?.id;
    expect(first("gmail")).toBe("setting-add-gmail");
    expect(first("outlook")).toBe("setting-add-microsoft");
    expect(first("hotmail")).toBe("setting-add-microsoft");
    expect(first("whatsapp")).toBe("setting-add-chat-whatsapp");
    expect(first("immich")).toBe("setting-add-immich");
    expect(first("ics")).toBe("setting-add-subscription");
    expect(first("webcal")).toBe("setting-add-subscription");
    expect(first("caldav")).toBe("setting-add-caldav");
    expect(first("nextcloud")).toBe("setting-add-caldav");
    expect(first("slack")).toBe("setting-add-chat-slack");
    // Without chat on the server, no chat network is offered.
    expect(searchSettings("whatsapp", (r) => r !== "chat").filter((e) => e.id.startsWith("setting-add-chat"))).toEqual([]);
    // The feature tabs list their accounts too.
    expect(searchSettings("calendar accounts")[0]?.id).toBe("setting-calendar-accounts");
    expect(searchSettings("chat accounts").map((e) => e.id)).toContain("setting-chat-networks");
  });

  it("finds booking pages, share links and polls, where the server has them", () => {
    const first = (q: string, has: (r: SettingsRequirement) => boolean = all) => searchSettings(q, has)[0]?.id;
    for (const q of ["bookings and polls", "booking page", "meeting poll", "calendly", "doodle", "find a time"]) {
      expect(first(q), q).toBe("setting-calendar-bookings");
    }
    expect(settingsEntry(SETTINGS_INDEX.find((e) => e.id === "setting-calendar-bookings")!).label).toBe("Bookings and polls");
    // Not in the demo (no booking pages there).
    expect(searchSettings("doodle", (r) => r !== "calendar_booking").map((e) => e.id)).not.toContain("setting-calendar-bookings");
  });

  it("finds translation on Reading and the models under Administration, where the server translates", () => {
    for (const q of ["translate", "translation", "foreign language", "bergamot", "show original"]) {
      expect(searchSettings(q).some((e) => e.id === "setting-translate"), q).toBe(true);
    }
    expect(top("never translate")).toBe("Reading › Never offer for");
    expect(searchSettings("libretranslate").map((e) => e.id)).toContain("setting-admin-translate");
    expect(searchSettings("language models").map((e) => e.id)).toContain("setting-admin-translate");
    const noTranslate = (r: SettingsRequirement) => r !== "translate";
    expect(searchSettings("translate", noTranslate).map((e) => e.id)).not.toContain("setting-translate");
    expect(searchSettings("translation", (r) => r !== "admin").map((e) => e.id)).not.toContain("setting-admin-translate");
  });

  it("finds the inbox type by Gmail's names for it, next to the split inbox", () => {
    for (const q of ["inbox type", "unread first", "starred first", "priority inbox", "multiple inboxes", "inbox sections"]) {
      expect(searchSettings(q).some((e) => e.id === "setting-inbox-type"), q).toBe(true);
    }
    expect(top("inbox type")).toBe("Reading › Inbox type");
    expect(top("unread first")).toBe("Reading › Inbox type");
    const ids = SETTINGS_INDEX.map((e) => e.id);
    expect(ids.indexOf("setting-inbox-type")).toBe(ids.indexOf("setting-split-inbox") - 1);
  });

  it("finds the tag settings", () => {
    expect(top("merge tags")).toBe("Tags › Tags");
    expect(top("labels sidebar")).toBe("Tags › Tags in the sidebar");
    expect(top("folder to tags")).toBe("Tags › Archive a mail folder as tags");
    expect(top("create tag")).toBe("Tags › New tag");
    // Mail, Files and Notes share the tags: the tab is under General, not Mail.
    expect(settingsGroups().find((g) => g.id === "general")?.tabs.map((t) => t.id)).toContain("tags");
    expect(settingsGroups().find((g) => g.id === "mail")?.tabs.map((t) => t.id)).toEqual(["templates", "filters", "vacation"]);
  });

  it("needs every word to match the start of a word", () => {
    expect(searchSettings("zzz")).toEqual([]);
    expect(searchSettings("   ")).toEqual([]);
    expect(searchSettings("theme blah")).toEqual([]);
    // "ark" is inside "dark" but starts no word.
    expect(searchSettings("ark").map((e) => e.label)).not.toContain("Theme");
  });

  it("leaves out what this server does not offer", () => {
    const none = () => false;
    expect(top("password", none)).toBeNull();
    expect(searchSettings("pgp", none)).toEqual([]);
    expect(searchSettings("pgp", all).map((e) => e.label)).toContain("PGP keys");
    const tabs = availableGroups(none).flatMap((g) => g.tabs.map((t) => t.id));
    expect(tabs).toContain("security");
    expect(tabs).toContain("status");
  });

  it("finds PGP keys on Security, by the words of the tab they had and new ones", () => {
    for (const q of ["pgp", "pgp keys", "security pgp"]) expect(top(q), q).toBe("Security › PGP keys");
    for (const q of ["openpgp", "gpg", "keys", "encryption", "encrypt", "sign", "signature", "public key", "private key"]) {
      expect(searchSettings(q).map((e) => e.id), q).toContain("setting-pgp-keys");
    }
    expect(searchSettings("pgp").find((e) => e.id === "setting-pgp-keys")?.tab).toBe("security");
    // Only where the server has PGP.
    expect(searchSettings("openpgp", (r) => r !== "pgp")).toEqual([]);
  });

  it("offers Administration only with the admin requirement", () => {
    const notAdmin = (r: SettingsRequirement) => r !== "admin";
    expect(availableGroups(notAdmin).map((g) => g.id)).not.toContain("admin");
    expect(searchSettings("add user", notAdmin)).toEqual([]);
    expect(availableGroups(all).find((g) => g.id === "admin")?.tabs.map((t) => t.id)).toEqual(["users", "sso"]);
    expect(top("add user")).toBe("Users › Add user");
    expect(top("audit")).toBe("Users › Administrators' log");
    expect(top("sso")).toBe("Single sign-on › SSO providers");
  });

  it("finds every place to share and the overview", () => {
    expect(settingsGroups().find((g) => g.id === "myAccount")?.tabs.map((t) => t.id)).toEqual(["accounts", "import", "security", "access", "sharing"]);
    expect(top("sharing")).toBe("Sharing › Sharing");
    expect(top("share")).toBe("Sharing › Shared with me");
    expect(top("shared with me")).toBe("Sharing › Shared with me");
    expect(top("invitations")).toBe("Sharing › Shared with me");
    expect(top("stop sharing")).toBe("Sharing › What I share");
    expect(top("public link")).toBe("Sharing › Public links");
    expect(top("download link")).toBe("Sharing › Public links");
    expect(top("share calendar")).toBe("Calendars › Calendar sharing");
    expect(top("free busy")).toBe("Calendars › Calendar sharing");
    expect(top("share board")).toBe("Sharing › Board sharing");
    expect(top("kanban")).toBe("Sharing › Board sharing");
    expect(top("share folder")).toBe("Sharing › File sharing");
    expect(top("shared mailbox")).toBe("Users › Shared mailboxes");
    expect(top("team mailbox")).toBe("Users › Shared mailboxes");
    // Each app's own tab points there too.
    const ids = (q: string) => searchSettings(q).map((e) => `${e.tab}/${e.id}`);
    expect(ids("share board")).toContain("chat/setting-chat-board-sharing");
    expect(ids("share calendar")).toContain("calendars/setting-calendar-sharing");
    // Without Files sharing, public links or chat: no rows for them, but boards still say they need chat.
    const bare = (r: SettingsRequirement) => r !== "files_sharing" && r !== "public_links" && r !== "chat" && r !== "admin";
    expect(searchSettings("public link", bare).map((e) => e.id)).not.toContain("setting-public-links");
    expect(searchSettings("share folder", bare).map((e) => e.id)).not.toContain("setting-file-sharing");
    expect(top("share board", bare)).toBe("Sharing › Board sharing");
    expect(searchSettings("shared mailbox", bare).map((e) => e.id)).not.toContain("setting-admin-shared");
  });

  it("maps old tab names to the new tabs", () => {
    expect(normalizeSettingsTab("display")).toBe("appearance");
    expect(normalizeSettingsTab("filters")).toBe("filters");
    for (const id of ["agents", "tokens", "appTokens", "webdav", "caldav"]) expect(normalizeSettingsTab(id)).toBe("access");
    for (const id of ["accounts", "security", "status"]) expect(normalizeSettingsTab(id)).toBe(id);
    // Mailbox, Connected accounts and the tabs before them (Identities,
    // Other accounts) all lead straight to Accounts, no chains.
    for (const id of ["mailbox", "connected", "identities", "otherAccounts"]) expect(normalizeSettingsTab(id)).toBe("accounts");
    expect(Object.values(LEGACY_SETTINGS_TABS).every((to) => !(to in LEGACY_SETTINGS_TABS))).toBe(true);
    expect(settingsTab("mailbox")).toBeUndefined();
    // Sign-in (once Account) is the top of Security now.
    expect(normalizeSettingsTab("account")).toBe("security");
    expect(normalizeSettingsTab("signin")).toBe("security");
    expect(settingsTab("signin")).toBeUndefined();
    // PGP keys (once a tab under My account) are a section of Security.
    expect(normalizeSettingsTab("pgp")).toBe("security");
    expect(LEGACY_SETTINGS_ANCHORS.pgp).toBe("setting-pgp-keys");
    expect(settingsTab("pgp")).toBeUndefined();
    expect(normalizeSettingsTab(undefined)).toBeNull();
    expect(normalizeSettingsTab("")).toBeNull();
  });

  describe("in Swedish", () => {
    afterEach(() => setTestLocale("en"));

    it("labels groups, tabs and settings in Swedish", () => {
      setTestLocale("sv");
      expect(settingsGroups().map((g) => g.label)).toEqual(["Mitt konto", "Allmänt", "E-post", "Kalender", "Kontakter", "Chatt", "Anteckningar", "Filer", "Server", "Administration", "Hjälp"]);
      expect(settingsTab("accounts")?.label).toBe("Konton");
      expect(settingsTab("security")?.label).toBe("Säkerhet");
      expect(settingsTab("vacation")?.label).toBe("Frånvaro");
    });

    it("finds settings by Swedish words, without accents, and by English ones", () => {
      setTestLocale("sv");
      expect(top("mörkt")).toBe("Utseende › Tema");
      expect(top("morkt")).toBe("Utseende › Tema");
      expect(top("frånvaro")).toBe("Frånvaro › Frånvaromeddelande");
      expect(top("språk")).toBe("Utseende › Språk");
      expect(top("tvåstegsverifiering")).toBe("Säkerhet › Nycklar för tvåstegsverifiering");
      expect(top("autentiseringsapp")).toBe("Säkerhet › Autentiseringsapp");
      expect(top("lösenord")).toBe("Säkerhet › Lösenord");
      expect(top("pgp")).toBe("Säkerhet › PGP-nycklar");
      for (const q of ["kryptera", "signera", "openpgp", "encryption"]) expect(searchSettings(q).map((e) => e.id), q).toContain("setting-pgp-keys");
      expect(top("dark")).toBe("Utseende › Tema");
      expect(top("out of office")).toBe("Frånvaro › Frånvaromeddelande");
      // The accounts, by the words people use.
      expect(top("konto")).toBe("Konton › Lägg till konto");
      expect(top("gmail")).toBe("Konton › Lägg till Gmail");
      expect(top("outlook")).toBe("Konton › Lägg till Outlook eller Microsoft 365");
      expect(top("hämta")).toBe("Konton › Hämta e-post från ett konto");
      expect(top("skicka")?.endsWith("Skicka via en annan server")).toBe(true);
      expect(top("skicka konto")).toBe("Konton › Skicka via ett konto");
      expect(top("smtp")).toBe("Konton › Lägg till en utgående server (SMTP)");
      expect(top("mailgun")).toBe("Konton › Utgående servrar");
      expect(top("alias")).toBe("Konton › Adresser");
      expect(top("avsändare")).toBe("Konton › Avsändaridentiteter");
      expect(top("signatur")).toBe("Konton › Signaturer");
      // Sharing, in Swedish and English.
      expect(settingsTab("sharing")?.label).toBe("Delning");
      expect(top("delning")).toBe("Delning › Delning");
      expect(top("delat med mig")).toBe("Delning › Delat med mig");
      expect(top("delad brevlåda")).toBe("Användare › Delade brevlådor");
      expect(top("publik länk")).toBe("Delning › Publika länkar");
      expect(top("dela kalender")).toBe("Kalendrar › Dela kalendrar");
      expect(top("public link")).toBe("Delning › Publika länkar");
    });

    it("finds Inloggad här on Säkerhet by Swedish words", () => {
      setTestLocale("sv");
      expect(top("logga ut")).toBe("Säkerhet › Logga ut");
      expect(top("inloggad här")).toBe("Säkerhet › Inloggad här");
      expect(searchSettings("inloggning").map((e) => e.id)).toContain("setting-accounts");
      expect(top("byt konto")).toBe("Säkerhet › Inloggad här");
    });

    it("finds the Notifications page's places by Swedish words, old and new", () => {
      setTestLocale("sv");
      expect(top("stör ej")).toBe("Aviseringar › Stör ej");
      expect(top("tysta timmar")).toBe("Aviseringar › Stör ej");
      expect(top("quiet hours")).toBe("Aviseringar › Stör ej");
      expect(top("pausade")).toBe("Aviseringar › Chattar med egna aviseringar");
      expect(top("tystade chattar")).toBe("Aviseringar › Chattar med egna aviseringar");
      expect(top("tystade konversationer")).toBe("Aviseringar › Tystade konversationer");
      expect(top("ljud")).toBe("Aviseringar › Aviseringsljud");
      expect(top("snooza")).toBe("Läsning › Snooza e-post");
      expect(top("push-enheter")).toBe("Aviseringar › Enheter som får aviseringar");
      expect(top("påminnelser")).toBe("Aviseringar › Påminnelser");
      expect(top("tavlor")).toBe("Aviseringar › Aviseringar från tavlor");
      expect(searchSettings("whatsapp").map((e) => e.id)).toContain("setting-chat-notifications");
      expect(searchSettings("notiser").map((e) => e.id)).toContain("setting-notifications");
    });
  });
});
