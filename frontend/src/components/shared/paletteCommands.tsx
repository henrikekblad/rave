"use client";

import type { ReactNode } from "react";
import {
  CalendarDays,
  CalendarPlus,
  Compass,
  FilePlus,
  FileSpreadsheet,
  FileText,
  Folder,
  FolderClosed,
  Inbox,
  Keyboard,
  ListPlus,
  ListTodo,
  Mail,
  MailOpen,
  MessageCircle,
  MessageSquarePlus,
  Moon,
  PenSquare,
  Presentation,
  Search,
  Send,
  Settings,
  Sun,
  TextSearch,
  Trash2,
  Upload,
  UserPlus,
  NotebookPen,
  CalendarCheck,
  Users,
} from "lucide-react";
import { useDemo } from "@/components/shared/DemoLocked";
import { formatFolderName } from "@/components/mail/FolderTree";
import { sharedDisplayName } from "@/components/mail/folderTreeModel";
import { COMBINED_KINDS, combinedFolders, combinedQuery, openCombinedView } from "@/lib/combinedFolders";
import { accountLabels } from "@/components/settings/accounts/model";
import { useMailNavBadge, type NavBadgeState } from "@/components/shared/NavMarkRead";
import { useChatConnected } from "@/hooks/useChat";
import { useDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { useFolders } from "@/hooks/useFolders";
import { goToFolderName } from "@/lib/folders";
import type { Folder as MailFolder } from "@/types/folder";
import { useFolderSources } from "@/hooks/useFolderSources";
import { useEditFile } from "@/hooks/useEditor";
import { useFilesEnabled } from "@/hooks/useFiles";
import { useNotebookEnabled } from "@/hooks/useNotebook";
import { useSettingsRequirements } from "@/hooks/useSettingsRequirements";
import { focusMailSearch, goToView, openSettingsTab, runViewAction } from "@/lib/crossView";
import { showFolder } from "@/lib/showFolder";
import { useTranslations } from "@/lib/i18n";
import { EN_MESSAGES } from "@/lib/i18n/messages";
import { NEW_FILE_KINDS, type NewFileType } from "@/lib/newFiles";
import { decodeImapUtf7 } from "@/lib/imapUtf7";
import { availableGroups } from "@/lib/settingsRegistry";
import { COMMAND_ACTIONS, type CommandKey } from "@/lib/shortcuts/paletteActions";
import type { BindableAction } from "@/lib/shortcuts/presets";
import { useCalendarStore } from "@/stores/useCalendarStore";
import { useChatNewStore } from "@/stores/useChatNewStore";
import { useComposeStore } from "@/stores/useComposeStore";
import { useUiStore } from "@/stores/useUiStore";

/**
 * The command palette's commands (Ctrl/⌘+P). Each one works from any view:
 * one that belongs to a product goes there first and acts once it is on
 * screen (lib/crossView). Commands this server or account cannot run (chat
 * not set up, no Files, the demo's locks) are left out.
 */

/** "context": what can be done with the open message, the selection or the open task (lib/paletteContext). */
export type PaletteGroup = "context" | "create" | "actions" | "navigate" | "folders" | "settings";


export interface PaletteCommand {
  id: string;
  group: PaletteGroup;
  label: string;
  /** Other words that find it, in the language shown and in English. */
  keywords: string[];
  icon: ReactNode;
  /** The action whose keys run it (lib/shortcuts/paletteActions), if it can have any. */
  shortcut?: BindableAction;
  /** A fixed key shown instead (the open task's own keys), unless shortcuts are off. */
  keys?: string;
  run: () => void;
}

const splitKeywords = (s: string | undefined) =>
  (s ?? "")
    .split(",")
    .map((k) => k.trim())
    .filter(Boolean);

const NEW_FILE: Record<NewFileType, { key: CommandKey; action: "files.newDocument" | "files.newSpreadsheet" | "files.newPresentation"; icon: ReactNode }> = {
  document: { key: "newDocument", action: "files.newDocument", icon: <FilePlus className="size-4" /> },
  spreadsheet: { key: "newSpreadsheet", action: "files.newSpreadsheet", icon: <FileSpreadsheet className="size-4" /> },
  presentation: { key: "newPresentation", action: "files.newPresentation", icon: <Presentation className="size-4" /> },
};

/** Show a mail folder, as a click on it in the folder list does (a search ends; lib/showFolder). */
const goToFolder = showFolder;

/**
 * The folders the Go to commands open already (Inbox, Sent, Drafts, Trash),
 * whatever the server calls them (`[Gmail]/Trash`): not listed again.
 */
function goToFolders(folders: readonly MailFolder[]): Set<string> {
  return new Set(["inbox", ...(["sent", "drafts", "trash"] as const).map((kind) => goToFolderName(folders, kind))]);
}

/**
 * Each mail folder by name, nested ones with their path ("Projects / Alpha"),
 * a shared mailbox's under its name, and with the inbox shown by account
 * (Settings → Reading) each connected account's inbox ("Inbox · Work"). From
 * the folder list and inbox entries the sidebar has loaded already.
 */
function usePaletteFolders(): PaletteCommand[] {
  const t = useTranslations("commandPalette");
  const tCombined = useTranslations("folderTree.combined");
  const en = EN_MESSAGES.commandPalette;
  const { data } = useFolders();
  const { data: prefs } = useDisplayPreferences();
  const folders = data?.folders ?? [];
  const inbox = folders.find((f) => f.name.toLowerCase() === "inbox")?.name ?? null;
  const byAccount = prefs?.inbox_by_account !== false;
  const { data: sources } = useFolderSources(inbox, byAccount);

  const out: PaletteCommand[] = [];
  const folderWords = [...splitKeywords(t("keywords.folder")), ...splitKeywords(en.keywords.folder)];
  const goTo = goToFolders(folders);
  for (const f of folders) {
    if (f.attributes.some((a) => a.toLowerCase() === "\\noselect")) continue;
    if (!f.shared && (goTo.has(f.name) || f.name.toLowerCase() === "inbox")) continue;
    const raw = decodeImapUtf7(f.name);
    const parts = f.name.split(f.delimiter || "/").map(decodeImapUtf7);
    let label: string;
    if (f.shared) {
      // shared/<owner> is the mailbox's inbox, its other folders below it.
      const rest = parts.slice(2);
      label = [f.shared.mailbox_name, sharedDisplayName(f) ?? (rest.length > 0 ? rest.join(" / ") : raw)].join(" / ");
    } else {
      const special = formatFolderName(f.name);
      label = special !== raw ? special : parts.join(" / ");
    }
    out.push({
      id: `folder:${f.name}`,
      group: "folders",
      label,
      // The server's own name too ("Sent Items", "[Gmail]/Starred").
      keywords: [...folderWords, raw],
      icon: <Folder className="size-4" />,
      run: () => goToFolder(f.name),
    });
  }

  // All Sent, All Drafts, All Archive, as the folder list has them (more than one folder to gather).
  for (const kind of COMBINED_KINDS) {
    if (combinedFolders(folders, kind).length < 2) continue;
    out.push({
      id: `combined:${kind}`,
      group: "folders",
      label: tCombined(kind),
      keywords: [...folderWords, combinedQuery(kind)],
      icon: <Folder className="size-4" />,
      run: () => openCombinedView(kind),
    });
  }

  if (inbox && byAccount && sources && sources.accounts.length > 0) {
    const labelOf = accountLabels(sources.accounts);
    const inboxName = formatFolderName(inbox);
    const accountWords = [...splitKeywords(t("keywords.accountInbox")), ...splitKeywords(en.keywords.accountInbox)];
    for (const a of sources.accounts) {
      out.push({
        id: `account:${a.id}`,
        group: "folders",
        // As the list's title says it.
        label: `${inboxName} · ${labelOf(a)}`,
        keywords: [...accountWords, a.name, a.username],
        icon: <Inbox className="size-4" />,
        run: () => {
          goToView("mail");
          const ui = useUiStore.getState();
          ui.clearSearch();
          ui.setActiveSource(inbox, String(a.id));
        },
      });
    }
  }
  return out;
}

/** The commands available now, in the order the palette lists them. */
export function usePaletteCommands({ toggleTheme, dark }: { toggleTheme: () => void; dark: boolean }): {
  commands: PaletteCommand[];
  /** Mark all as read asks first: its dialog, rendered by the palette. */
  mailBadge: NavBadgeState;
} {
  const t = useTranslations("commandPalette");
  const files = useFilesEnabled();
  const notes = useNotebookEnabled();
  const chat = useChatConnected();
  const demo = useDemo();
  const { editorOf } = useEditFile();
  const has = useSettingsRequirements();
  const mailBadge = useMailNavBadge();
  const folders = usePaletteFolders();
  const { data: foldersData } = useFolders();
  const en = EN_MESSAGES.commandPalette;

  const commands: PaletteCommand[] = [];
  // Each command's key is that of its action (COMMAND_ACTIONS): the set's, or the user's own.
  const add = (key: CommandKey, group: PaletteGroup, icon: ReactNode, run: () => void) => {
    const keywords = [...splitKeywords(t(`keywords.${key}`)), en.labels[key], ...splitKeywords(en.keywords[key])];
    commands.push({ id: key, group, label: t(`labels.${key}`), keywords, icon, shortcut: COMMAND_ACTIONS[key], run });
  };

  // Create
  add("newMail", "create", <PenSquare className="size-4" />, () => useComposeStore.getState().openCompose());
  add("newEvent", "create", <CalendarPlus className="size-4" />, () => {
    goToView("calendar");
    useCalendarStore.getState().openEventForm();
  });
  add("newTask", "create", <ListPlus className="size-4" />, () => void runViewAction("tasks.new"));
  add("newContact", "create", <UserPlus className="size-4" />, () => void runViewAction("contacts.new"));
  if (chat) {
    add("newChat", "create", <MessageSquarePlus className="size-4" />, () => {
      useChatNewStore.getState().open("new");
      goToView("chat");
    });
  }
  // New documents and Upload: with Files on, not in the demo (both locked there),
  // and the documents only of the kinds whose editor works here.
  if (files && !demo) {
    for (const kind of NEW_FILE_KINDS) {
      if (!editorOf(`new.${kind.ext}`)) continue;
      const c = NEW_FILE[kind.type];
      add(c.key, "create", c.icon, () => void runViewAction(c.action));
    }
    add("uploadFiles", "create", <Upload className="size-4" />, () => void runViewAction("files.upload"));
  }

  if (notes) {
    add("newNote", "create", <NotebookPen className="size-4" />, () => void runViewAction("notes.new"));
    add("todaysNote", "create", <CalendarCheck className="size-4" />, () => void runViewAction("notes.today"));
  }

  // Actions
  add("searchMail", "actions", <TextSearch className="size-4" />, () => void focusMailSearch());
  add("searchEverything", "actions", <Search className="size-4" />, () => useUiStore.getState().setGlobalSearchOpen(true));
  const markAll = mailBadge.items[0];
  if (markAll && !markAll.disabled) add("markAllMailRead", "actions", <MailOpen className="size-4" />, () => markAll.onSelect());
  add("toggleTheme", "actions", dark ? <Sun className="size-4" /> : <Moon className="size-4" />, toggleTheme);
  add("keyboardShortcuts", "actions", <Keyboard className="size-4" />, () => useUiStore.getState().setShortcutsOpen(true));
  add("shortcutSettings", "actions", <Keyboard className="size-4" />, () => openSettingsTab("shortcuts"));

  // Navigate
  add("goToMail", "navigate", <Mail className="size-4" />, () => goToView("mail"));
  add("goToInbox", "navigate", <Inbox className="size-4" />, () => goToFolder("INBOX"));
  add("goToSent", "navigate", <Send className="size-4" />, () => goToFolder(goToFolderName(foldersData?.folders, "sent")));
  add("goToDrafts", "navigate", <FileText className="size-4" />, () => goToFolder(goToFolderName(foldersData?.folders, "drafts")));
  add("goToTrash", "navigate", <Trash2 className="size-4" />, () => goToFolder(goToFolderName(foldersData?.folders, "trash")));
  if (chat) add("goToChat", "navigate", <MessageCircle className="size-4" />, () => goToView("chat"));
  if (files) add("goToFiles", "navigate", <FolderClosed className="size-4" />, () => goToView("files"));
  if (notes) {
    add("goToNotes", "navigate", <NotebookPen className="size-4" />, () => goToView("notes"));
    add("jumpToNote", "navigate", <Compass className="size-4" />, () => void runViewAction("notes.jump"));
  }
  add("goToCalendar", "navigate", <CalendarDays className="size-4" />, () => goToView("calendar"));
  add("goToContacts", "navigate", <Users className="size-4" />, () => goToView("contacts"));
  add("goToTasks", "navigate", <ListTodo className="size-4" />, () => goToView("tasks"));
  add("goToSettings", "navigate", <Settings className="size-4" />, () => goToView("settings"));

  // Mail folders and the accounts' inboxes, by name.
  commands.push(...folders);

  // Settings: each section this account has, by name.
  const settingsWords = [...splitKeywords(t("keywords.settingsSection")), ...splitKeywords(en.keywords.settingsSection)];
  const enTabs = EN_MESSAGES.settings.tabs as Record<string, string>;
  for (const group of availableGroups(has)) {
    for (const tab of group.tabs) {
      commands.push({
        id: `settings-${tab.id}`,
        group: "settings",
        label: t("settingsSection", { section: tab.label }),
        // The English name whole ("Settings › Accounts"): the filter wants the words in order.
        keywords: [group.label, ...settingsWords, en.settingsSection.replace("{section}", enTabs[tab.id] ?? tab.label)],
        icon: <Settings className="size-4" />,
        run: () => openSettingsTab(tab.id),
      });
    }
  }

  return { commands, mailBadge };
}
