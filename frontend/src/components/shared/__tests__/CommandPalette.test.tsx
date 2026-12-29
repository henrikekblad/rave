import { render, screen, fireEvent, act, renderHook, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, afterEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";

// The command palette (Ctrl/⌘+P): every command works from any view (it goes
// to the command's product first, lib/crossView), commands this server or
// account cannot run are left out, and each shows its key.

vi.mock("framer-motion", async () => {
  function AnimatePresence({ children }: { children: ReactNode }) {
    return <>{children}</>;
  }

  return {
    AnimatePresence,
    motion: {
      div: ({ children, ...props }: React.HTMLAttributes<HTMLDivElement>) => <div {...props}>{children}</div>,
    },
  };
});

vi.mock("cmdk", async (importOriginal) => {
  const { defaultFilter } = await importOriginal<typeof import("cmdk")>();
  function CommandRoot({ children, onKeyDown }: { children: ReactNode; onKeyDown?: React.KeyboardEventHandler }) {
    return <div onKeyDown={onKeyDown}>{children}</div>;
  }

  const CommandInput = ({ onValueChange, ...props }: React.InputHTMLAttributes<HTMLInputElement> & { onValueChange?: (v: string) => void }) => (
    <input {...props} onChange={(e) => onValueChange?.(e.target.value)} />
  );
  CommandInput.displayName = "MockCommandInput";

  const CommandList = ({ children, ...props }: React.HTMLAttributes<HTMLDivElement>) => <div {...props}>{children}</div>;
  CommandList.displayName = "MockCommandList";

  const CommandEmpty = ({ children, ...props }: React.HTMLAttributes<HTMLDivElement>) => <div {...props}>{children}</div>;
  CommandEmpty.displayName = "MockCommandEmpty";

  const CommandGroup = ({ children, heading }: { children: ReactNode; heading?: string }) => (
    <div role="group" aria-label={heading}>
      {children}
    </div>
  );
  CommandGroup.displayName = "MockCommandGroup";

  // value and keywords are cmdk's filter's (paletteCommands' test below uses the real filter).
  const CommandItem = ({ children, onSelect, ...props }: React.HTMLAttributes<HTMLButtonElement> & { onSelect?: () => void; value?: string; keywords?: string[] }) => {
    const rest: Record<string, unknown> = { ...props };
    delete rest.value;
    delete rest.keywords;
    return (
      <button type="button" onClick={onSelect} {...rest}>
        {children}
      </button>
    );
  };
  CommandItem.displayName = "MockCommandItem";

  CommandRoot.Input = CommandInput;
  CommandRoot.List = CommandList;
  CommandRoot.Empty = CommandEmpty;
  CommandRoot.Group = CommandGroup;
  CommandRoot.Item = CommandItem;

  return { Command: CommandRoot, defaultFilter };
});

type TestFolder = { name: string; delimiter: string | null; attributes: string[]; shared?: { mailbox_id: number; mailbox_name: string; kind?: string; rights: string }; role?: "archive" | "trash" | "spam" };
const { env, markAllRead } = vi.hoisted(() => ({
  env: {
    files: false,
    chat: false,
    demo: false,
    editors: false,
    unread: 0,
    folders: [] as TestFolder[],
    accounts: [] as { id: number; name: string; username: string }[],
    inboxByAccount: true,
  },
  markAllRead: { fn: (() => {}) as () => void },
}));

vi.mock("@/hooks/useDisplayPreferences", () => ({
  useUpdateDisplayPreferences: () => ({ mutate: vi.fn() }),
  useDisplayPreferences: () => ({ data: { inbox_by_account: env.inboxByAccount } }),
}));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: env.folders } }) }));
vi.mock("@/hooks/useFolderSources", () => ({
  useFolderSources: (folder: string | null, enabled: boolean) => ({
    data: folder && enabled ? { accounts: env.accounts.map((a) => ({ ...a, auth: "password", host: "imap.example.com", unread: 0 })), direct_unread: 0, unknown: 0 } : undefined,
  }),
}));
vi.mock("@/hooks/useFiles", () => ({ useFilesEnabled: () => env.files }));
vi.mock("@/hooks/useNotebook", () => ({ useNotebookEnabled: () => false }));
vi.mock("@/hooks/useChat", () => ({ useChatConnected: () => env.chat }));
vi.mock("@/hooks/useEditor", () => ({ useEditFile: () => ({ editorOf: () => (env.editors ? {} : null) }) }));
vi.mock("@/components/shared/DemoLocked", () => ({ useDemo: () => env.demo }));
vi.mock("@/hooks/useSettingsRequirements", () => ({ useSettingsRequirements: () => () => false }));
vi.mock("@/components/shared/NavMarkRead", () => ({
  useMailNavBadge: () => ({
    unread: env.unread,
    label: "Mail",
    items: [{ key: "mark-all-read", label: "Mark all as read", icon: null, disabled: env.unread === 0, onSelect: () => markAllRead.fn() }],
    dialog: null,
  }),
}));
vi.mock("@/lib/motion/theme-spread", () => ({
  runThemeSpreadTransition: ({ applyTheme }: { applyTheme: () => void }) => applyTheme(),
}));

import { CommandPalette } from "../CommandPalette";
import { usePaletteCommands } from "../paletteCommands";
import { useViewActions } from "@/lib/crossView";
import { useUiStore } from "@/stores/useUiStore";
import { runPaletteAction } from "@/lib/shortcuts/paletteActions";
import { usePaletteContext, type PaletteContext } from "@/lib/paletteContext";
import { usePaletteMessageContext, usePaletteSelectionContext, type MessageContextActions } from "@/components/mail/paletteMailContext";
import { usePaletteTaskContext, type TaskContextActions } from "@/components/tasks/paletteTaskContext";
import { useCalendarStore } from "@/stores/useCalendarStore";
import { useChatNewStore } from "@/stores/useChatNewStore";
import { useComposeStore } from "@/stores/useComposeStore";
import { renderWithIntl, setTestLocale } from "@/test/intl";
import { expectFocusTrapped, expectModalDialog, expectNoAxeViolations } from "@/test/dialog";

/** Mail's search field: there only while Mail is shown, as in the app. */
function MailView() {
  const mail = useUiStore((s) => s.viewMode === "mail");
  return mail ? <input data-search-input aria-label="mail search" /> : null;
}

/** Contacts, Tasks and Files offer New (and Upload) only while they are shown. */
function ContactsView({ onNew }: { onNew: () => void }) {
  useViewActions({ "contacts.new": onNew });
  return null;
}
function TasksView({ onNew }: { onNew: () => void }) {
  useViewActions({ "tasks.new": onNew });
  return null;
}
function FilesView({ onNew, onUpload }: { onNew: () => void; onUpload: () => void }) {
  // As FilesPanel: only in a folder of My files.
  const inFolder = useUiStore((s) => s.filesPlace === null || /^\d+$/.test(s.filesPlace));
  useViewActions(inFolder ? { "files.newDocument": onNew, "files.upload": onUpload } : {});
  return null;
}
function Views({ onNewContact = () => {}, onNewTask = () => {}, onNewDocument = () => {}, onUpload = () => {} }) {
  const view = useUiStore((s) => s.viewMode);
  return (
    <>
      <MailView />
      {view === "contacts" && <ContactsView onNew={onNewContact} />}
      {view === "tasks" && <TasksView onNew={onNewTask} />}
      {view === "files" && <FilesView onNew={onNewDocument} onUpload={onUpload} />}
    </>
  );
}

const command = (name: string) => screen.getByRole("button", { name });
const field = () => screen.getByPlaceholderText("Type a command, or / to search mail") as HTMLInputElement;
const type = (text: string) => fireEvent.change(field(), { target: { value: text } });
/** The entries shown, in order (their test ids without "command-"). */
const shown = () => Array.from(document.querySelectorAll("button[data-testid^='command-']"), (el) => el.getAttribute("data-testid")!.slice("command-".length));
const settle = () => act(() => vi.advanceTimersByTime(200));
const reopen = () => act(() => useUiStore.getState().setCommandPaletteOpen(true));

describe("CommandPalette", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    Object.assign(env, { files: false, chat: false, demo: false, editors: false, unread: 0, folders: [], accounts: [], inboxByAccount: true });
    localStorage.removeItem("rav-palette-recent");
    useUiStore.setState({
      commandPaletteOpen: true,
      viewMode: "mail",
      settingsTab: "",
      filesPlace: null,
      shortcutPreset: "gmail",
      globalSearchOpen: false,
      shortcutsOpen: false,
      searchActive: false,
    });
    useCalendarStore.getState().closeEventForm();
    useChatNewStore.getState().close();
  });

  afterEach(() => {
    vi.runOnlyPendingTimers();
    vi.useRealTimers();
  });

  it("Search mail from Calendar goes to Mail and focuses its search once it is there", () => {
    useUiStore.setState({ viewMode: "calendar" });
    render(
      <>
        <CommandPalette />
        <Views />
      </>,
    );
    expect(screen.queryByLabelText("mail search")).toBeNull();

    fireEvent.click(command("Search mail"));
    expect(useUiStore.getState().commandPaletteOpen).toBe(false);
    expect(useUiStore.getState().viewMode).toBe("mail");
    settle();

    expect(document.activeElement).toBe(screen.getByLabelText("mail search"));
    expect(useUiStore.getState().searchActive).toBe(false);
  });

  it("New event, New contact and New task run from any view", () => {
    const onNewContact = vi.fn();
    const onNewTask = vi.fn();
    render(
      <>
        <CommandPalette />
        <Views onNewContact={onNewContact} onNewTask={onNewTask} />
      </>,
    );

    fireEvent.click(command("New event"));
    expect(useUiStore.getState().viewMode).toBe("calendar");
    expect(useCalendarStore.getState().showEventForm).toBe(true);

    reopen();
    fireEvent.click(command("New contact"));
    // Contacts offers it once it is shown.
    expect(onNewContact).not.toHaveBeenCalled();
    settle();
    expect(useUiStore.getState().viewMode).toBe("contacts");
    expect(onNewContact).toHaveBeenCalledTimes(1);

    reopen();
    fireEvent.click(command("New task"));
    settle();
    expect(useUiStore.getState().viewMode).toBe("tasks");
    expect(onNewTask).toHaveBeenCalledTimes(1);
  });

  it("New document and Upload go to a folder of Files first, from the trash too", () => {
    Object.assign(env, { files: true, editors: true });
    useUiStore.setState({ viewMode: "chat", filesPlace: "trash" });
    const onNewDocument = vi.fn();
    const onUpload = vi.fn();
    render(
      <>
        <CommandPalette />
        <Views onNewDocument={onNewDocument} onUpload={onUpload} />
      </>,
    );
    fireEvent.click(command("New document"));
    settle();
    expect(useUiStore.getState()).toMatchObject({ viewMode: "files", filesPlace: null });
    expect(onNewDocument).toHaveBeenCalledTimes(1);

    reopen();
    fireEvent.click(command("Upload files"));
    settle();
    expect(onUpload).toHaveBeenCalledTimes(1);
  });

  it("New chat opens the new-chat dialog in Chat; Search everything opens the global search", () => {
    env.chat = true;
    useUiStore.setState({ viewMode: "settings" });
    render(<CommandPalette />);
    fireEvent.click(command("New chat"));
    expect(useUiStore.getState().viewMode).toBe("chat");
    expect(useChatNewStore.getState().dialog).toBe("new");

    reopen();
    fireEvent.click(command("Search everything"));
    expect(useUiStore.getState()).toMatchObject({ commandPaletteOpen: false, globalSearchOpen: true });
  });

  it("leaves out what this server or account cannot do", () => {
    const first = render(<CommandPalette />);
    // No Files, no chat, nothing unread.
    for (const name of ["Go to Files", "New document", "Upload files", "Go to Chat", "New chat", "Mark all mail as read"]) {
      expect(screen.queryByRole("button", { name }), name).toBeNull();
    }
    expect(command("Go to Calendar")).toBeTruthy();
    first.unmount();

    // Files without the editors: Upload, no New document.
    Object.assign(env, { files: true, chat: true, unread: 3 });
    const second = render(<CommandPalette />);
    expect(command("Go to Files")).toBeTruthy();
    expect(command("Upload files")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "New document" })).toBeNull();
    expect(command("Go to Chat")).toBeTruthy();
    expect(command("Mark all mail as read")).toBeTruthy();
    second.unmount();

    // The demo locks both.
    Object.assign(env, { editors: true, demo: true });
    render(<CommandPalette />);
    expect(command("Go to Files")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Upload files" })).toBeNull();
    expect(screen.queryByRole("button", { name: "New document" })).toBeNull();
  });

  it("Mark all mail as read asks first, as the Mail icon's menu does", () => {
    env.unread = 4;
    markAllRead.fn = vi.fn();
    render(<CommandPalette />);
    fireEvent.click(command("Mark all mail as read"));
    expect(markAllRead.fn).toHaveBeenCalledTimes(1);
    expect(useUiStore.getState().commandPaletteOpen).toBe(false);
  });

  it("shows Settings sections once something is typed, and opens them", () => {
    useUiStore.setState({ viewMode: "tasks" });
    render(<CommandPalette />);
    expect(screen.queryByRole("button", { name: "Settings › Accounts" })).toBeNull();
    fireEvent.change(field(), { target: { value: "acc" } });
    fireEvent.click(command("Settings › Accounts"));
    expect(useUiStore.getState()).toMatchObject({ viewMode: "settings", settingsTab: "accounts" });
  });

  it("text no command matches well offers Search mail for it first, with the fuzzy matches after", () => {
    render(<CommandPalette />);
    type("ChatGPT");
    const ids = shown();
    expect(ids.slice(0, 2)).toEqual(["searchMailFor", "searchEverythingFor"]);
    expect(command("Search mail for “ChatGPT”")).toBeTruthy();
    // A few letters of it in order (Settings › Chat) is no reason to put a command first.
    expect(ids.indexOf("settings-chat")).not.toBe(0);

    fireEvent.click(command("Search mail for “ChatGPT”"));
    expect(useUiStore.getState()).toMatchObject({ commandPaletteOpen: false, viewMode: "mail", searchQuery: "ChatGPT", searchActive: true });
  });

  it("commands that match well come first, the searches after them", () => {
    render(<CommandPalette />);
    type("acc");
    expect(shown()[0]).toBe("settings-accounts");
    expect(shown().slice(-2)).toEqual(["searchMailFor", "searchEverythingFor"]);

    type("new m");
    expect(shown()[0]).toBe("newMail");

    // One letter: no search yet (it needs two).
    type("x");
    expect(shown()).not.toContain("searchMailFor");
  });

  it("Search everything for … opens the global search with the text", () => {
    render(<CommandPalette />);
    type("quarterly");
    fireEvent.click(command("Search everything for “quarterly”"));
    expect(useUiStore.getState()).toMatchObject({ commandPaletteOpen: false, globalSearchOpen: true, globalSearchSeed: "quarterly" });
    act(() => useUiStore.getState().setGlobalSearchOpen(false));
  });

  it("a leading / is a mail search: operators included, run in Mail", () => {
    useUiStore.setState({ viewMode: "calendar", searchQuery: "", searchActive: false });
    render(<CommandPalette />);
    type("/");
    // Nothing to search yet: Search mail (the cursor in Mail's search field), and how it works.
    expect(shown()).toEqual(["searchMail"]);
    expect(screen.getByTestId("command-palette-mail-hint").textContent).toContain("is:unread");

    type("/is:unread from:alex");
    expect(shown()).toEqual(["searchMailFor"]);
    fireEvent.click(command("Search mail for “is:unread from:alex”"));
    expect(useUiStore.getState()).toMatchObject({ commandPaletteOpen: false, viewMode: "mail", searchQuery: "is:unread from:alex", searchActive: true });
  });

  it("opens mail folders (nested ones by their path) and the accounts' inboxes by name", () => {
    const folder = (name: string, attributes: string[] = []): TestFolder => ({ name, delimiter: "/", attributes });
    env.folders = [
      folder("INBOX"),
      folder("Sent", ["\\Sent"]),
      folder("Archive", ["\\Archive"]),
      folder("Projects", ["\\Noselect"]),
      folder("Projects/Alpha"),
      { name: "shared/team", delimiter: "/", attributes: [], shared: { mailbox_id: 1, mailbox_name: "Support", kind: "inbox", rights: "send" } },
    ];
    env.accounts = [{ id: 7, name: "Work", username: "alex@example.com" }];
    useUiStore.setState({ viewMode: "calendar", searchActive: true, searchQuery: "old" });
    render(<CommandPalette />);
    // Not listed until something is typed.
    expect(shown().some((id) => id.startsWith("folder:") || id.startsWith("account:"))).toBe(false);

    type("alpha");
    expect(shown()[0]).toBe("folder:Projects/Alpha");
    expect(command("Projects / Alpha")).toBeTruthy();
    fireEvent.click(command("Projects / Alpha"));
    expect(useUiStore.getState()).toMatchObject({ viewMode: "mail", activeFolder: "Projects/Alpha", searchActive: false });

    reopen();
    type("work");
    expect(shown()[0]).toBe("account:7");
    fireEvent.click(command("Inbox · Work"));
    expect(useUiStore.getState()).toMatchObject({ activeFolder: "INBOX", activeSource: "7" });

    reopen();
    type("support");
    expect(command("Support / Inbox")).toBeTruthy();
    // Containers without mail, and the folders Go to opens, are not listed.
    type("proj");
    expect(shown()).not.toContain("folder:Projects");
    type("sent");
    expect(shown()).toContain("goToSent");
    expect(shown()).not.toContain("folder:Sent");
    // The account's address finds it too.
    type("alex@example");
    expect(shown()[0]).toBe("account:7");
  });

  it("Go to Trash, Sent and Drafts open Gmail's own folders, which are not listed again (issue #55)", () => {
    const folder = (name: string, attributes: string[] = []): TestFolder => ({ name, delimiter: "/", attributes });
    env.folders = [
      folder("INBOX"),
      { ...folder("[Gmail]/All Mail", ["\\All"]), role: "archive" },
      folder("[Gmail]/Drafts", ["\\Drafts"]),
      folder("[Gmail]/Sent Mail", ["\\Sent"]),
      { ...folder("[Gmail]/Trash", ["\\Trash"]), role: "trash" },
    ];
    render(<CommandPalette />);
    type("trash");
    expect(shown()).toContain("goToTrash");
    expect(shown()).not.toContain("folder:[Gmail]/Trash");
    fireEvent.click(screen.getByTestId("command-goToTrash"));
    expect(useUiStore.getState().activeFolder).toBe("[Gmail]/Trash");
    reopen();
    type("sent");
    fireEvent.click(screen.getByTestId("command-goToSent"));
    expect(useUiStore.getState().activeFolder).toBe("[Gmail]/Sent Mail");
  });

  it("lists no account inboxes while the inbox is not shown by account", () => {
    env.folders = [{ name: "INBOX", delimiter: "/", attributes: [] }];
    env.accounts = [{ id: 7, name: "Work", username: "alex@example.com" }];
    env.inboxByAccount = false;
    render(<CommandPalette />);
    type("work");
    expect(shown()).not.toContain("account:7");
  });

  it("lists the recently used first with nothing typed, the last used on top, five at most", () => {
    env.folders = [{ name: "Projects/Alpha", delimiter: "/", attributes: [] }];
    render(<CommandPalette />);
    // Nothing used yet: New mail first, as before.
    expect(shown()[0]).toBe("newMail");

    fireEvent.click(command("Go to Calendar"));
    reopen();
    type("alpha");
    fireEvent.click(command("Projects / Alpha"));
    reopen();
    // The searches are not kept.
    type("budget");
    fireEvent.click(command("Search mail for “budget”"));
    reopen();
    expect(shown().slice(0, 3)).toEqual(["folder:Projects/Alpha", "goToCalendar", "newMail"]);
    expect(screen.getByRole("group", { name: "Recently used" })).toBeTruthy();
    // Each once.
    expect(shown().filter((id) => id === "goToCalendar")).toHaveLength(1);

    for (const name of ["Go to Tasks", "Go to Contacts", "Keyboard shortcuts", "Go to Calendar", "New task"]) {
      fireEvent.click(command(name));
      act(() => useUiStore.setState({ shortcutsOpen: false }));
      reopen();
    }
    expect(shown().slice(0, 5)).toEqual(["newTask", "goToCalendar", "keyboardShortcuts", "goToContacts", "goToTasks"]);
    expect(shown()[5]).toBe("newMail");
  });

  it("shows each command's key in the shortcut set in use", () => {
    const first = render(<CommandPalette />);
    expect(screen.getByTestId("command-goToInbox").querySelector("kbd")?.textContent).toBe("G I");
    expect(screen.getByTestId("command-newMail").querySelector("kbd")?.textContent).toBe("C");
    first.unmount();

    useUiStore.setState({ shortcutPreset: "off" });
    render(<CommandPalette />);
    expect(screen.getByTestId("command-goToInbox").querySelector("kbd")).toBeNull();
  });

  it("a command no set has a key for shows the user's own and runs from it, closed too (#168)", () => {
    useUiStore.setState({ shortcutOverrides: { gmail: { goToTrash: ["Alt+t"] } } });
    try {
      render(<CommandPalette />);
      expect(screen.getByTestId("command-goToTrash").querySelector("kbd")?.textContent).toBe("Alt+T");
      act(() => useUiStore.getState().setCommandPaletteOpen(false));
      act(() => {
        expect(runPaletteAction("goToTrash")).toBe(true);
      });
      expect(useUiStore.getState().activeFolder).toBe("Trash");
      expect(useUiStore.getState().viewMode).toBe("mail");
    } finally {
      useUiStore.setState({ shortcutOverrides: {} });
    }
  });

  it("Change keyboard shortcuts opens their page in Settings", () => {
    render(<CommandPalette />);
    fireEvent.change(screen.getByPlaceholderText(/Type a command/), { target: { value: "keybindings" } });
    fireEvent.click(command("Change keyboard shortcuts"));
    expect(useUiStore.getState().viewMode).toBe("settings");
    expect(useUiStore.getState().settingsTab).toBe("shortcuts");
  });

  it("finds commands by their keywords, in the language shown and in English", async () => {
    const { defaultFilter } = await vi.importActual<typeof import("cmdk")>("cmdk");
    const best = (commands: { label: string; keywords: string[] }[], q: string) =>
      [...commands].sort((a, b) => defaultFilter(b.label, q, b.keywords) - defaultFilter(a.label, q, a.keywords))[0].label;

    setTestLocale("sv");
    const { result } = renderHook(() => usePaletteCommands({ toggleTheme: () => {}, dark: false }));
    const commands = result.current.commands;
    expect(best(commands, "inställningar konton")).toBe("Inställningar › Konton");
    expect(best(commands, "settings accounts")).toBe("Inställningar › Konton");
    expect(best(commands, "kalender möte")).toBe("Ny händelse");
    expect(best(commands, "dark")).toBe("Växla mörkt läge");
  });

  it("its keys (Ctrl+P, Ctrl+Shift+P) close it instead of printing, and open it again", () => {
    render(<CommandPalette />);
    for (const init of [{ key: "p", ctrlKey: true }, { key: "P", ctrlKey: true, shiftKey: true }, { key: "p", metaKey: true }]) {
      reopen();
      const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
      act(() => {
        field().dispatchEvent(event);
      });
      expect(event.defaultPrevented, JSON.stringify(init)).toBe(true);
      expect(useUiStore.getState().commandPaletteOpen, JSON.stringify(init)).toBe(false);
    }
  });

  it("Ctrl+K goes on to the global search with what was typed; the global search's Ctrl+P comes back with its text", () => {
    render(<CommandPalette />);
    fireEvent.change(field(), { target: { value: "quarterly report" } });
    const event = new KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true, cancelable: true });
    act(() => {
      field().dispatchEvent(event);
    });
    expect(event.defaultPrevented).toBe(true);
    expect(useUiStore.getState()).toMatchObject({ commandPaletteOpen: false, globalSearchOpen: true, globalSearchSeed: "quarterly report" });

    // As the global search does with Ctrl+P: the palette opens with that text.
    act(() => {
      useUiStore.getState().setGlobalSearchOpen(false);
      useUiStore.getState().setCommandPaletteOpen(true, "invoice");
    });
    expect(field().value).toBe("invoice");
    // Closed and opened with its own key: empty again.
    act(() => useUiStore.getState().setCommandPaletteOpen(false));
    reopen();
    expect(field().value).toBe("");
  });

  it("New mail opens the composer", () => {
    const openCompose = vi.spyOn(useComposeStore.getState(), "openCompose").mockImplementation(() => {});
    render(<CommandPalette />);
    fireEvent.click(command("New mail"));
    expect(openCompose).toHaveBeenCalled();
    openCompose.mockRestore();
  });

  it("is a modal dialog named by its (hidden) title, focus trapped", async () => {
    render(<CommandPalette />);
    const dialog = screen.getByRole("dialog", { name: "Command palette" });
    expectModalDialog(dialog, { name: "Command palette" });
    expectFocusTrapped(dialog);
    // axe waits on real timers.
    vi.useRealTimers();
    await expectNoAxeViolations(dialog);
    vi.useFakeTimers();
  });

  it("shows its commands in Swedish", () => {
    renderWithIntl(<CommandPalette />, { locale: "sv" });
    expect(screen.getByPlaceholderText("Skriv ett kommando, eller / för att söka i e-post")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Gå till Inkorgen" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Kortkommandon" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Ny uppgift" })).toBeTruthy();
  });
});

// Board card #245 (issue #167): what the open message, the selection or the
// open task offers comes first, under a heading of its own, with its key.
describe("CommandPalette: context actions", () => {
  function Offer({ context }: { context: PaletteContext | null }) {
    usePaletteContext(context);
    return null;
  }
  function OpenMessage(props: { actions: MessageContextActions | null }) {
    usePaletteMessageContext(props.actions);
    return null;
  }
  function OpenTask(props: { actions: TaskContextActions }) {
    usePaletteTaskContext(props.actions);
    return null;
  }
  const message = (over: Partial<MessageContextActions> = {}): MessageContextActions => ({
    reply: vi.fn(),
    replyAll: vi.fn(),
    forward: vi.fn(),
    archive: vi.fn(),
    delete: { label: "Move to Trash", run: vi.fn() },
    spam: vi.fn(),
    star: { on: false, run: vi.fn() },
    read: { seen: true, run: vi.fn() },
    moveTo: vi.fn(),
    tags: vi.fn(),
    snooze: vi.fn(),
    mute: { muted: false, run: vi.fn() },
    makeTask: vi.fn(),
    print: vi.fn(),
    ...over,
  });
  const task = (over: Partial<TaskContextActions> = {}): TaskContextActions => ({
    done: vi.fn(),
    columns: [{ id: "doing", name: "Doing", run: vi.fn() }],
    assign: { kind: "toggle", mine: false },
    runAssign: vi.fn(),
    due: vi.fn(),
    edit: vi.fn(),
    comment: vi.fn(),
    copyLink: vi.fn(),
    delete: vi.fn(),
    close: vi.fn(),
    ...over,
  });
  const groups = () => screen.getAllByRole("group").map((g) => g.getAttribute("aria-label"));
  const key = (id: string) => screen.getByTestId(`command-context:${id}`).querySelector("kbd")?.textContent ?? null;

  beforeEach(() => {
    vi.useFakeTimers();
    localStorage.removeItem("rav-palette-recent");
    useUiStore.setState({ commandPaletteOpen: false, viewMode: "mail", shortcutPreset: "gmail", shortcutOverrides: {}, globalSearchOpen: false, shortcutsOpen: false, searchActive: false });
  });
  afterEach(() => {
    vi.runOnlyPendingTimers();
    vi.useRealTimers();
  });

  it("with a message open: its actions first, each with its key, run once the palette is gone", () => {
    const actions = message();
    render(
      <>
        <OpenMessage actions={actions} />
        <CommandPalette />
      </>,
    );
    reopen();
    expect(groups()[0]).toBe("This message");
    expect(shown().slice(0, 4)).toEqual(["context:reply", "context:replyAll", "context:forward", "context:archive"]);
    expect(key("reply")).toBe("R");
    expect(key("archive")).toBe("E");
    expect(key("tags")).toBe("L");
    // The message is starred or not, read or not: the action that changes it.
    expect(command("Star")).toBeTruthy();
    expect(command("Mark as unread")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Mark as read" })).toBeNull();

    fireEvent.click(command("Archive"));
    expect(useUiStore.getState().commandPaletteOpen).toBe(false);
    settle();
    expect(actions.archive).toHaveBeenCalledTimes(1);
    // Not kept as recently used: it belongs to that message.
    expect(localStorage.getItem("rav-palette-recent")).toBeNull();
  });

  it("typed text finds them first, also by the shortcut list's name (Report spam)", () => {
    render(
      <>
        <OpenMessage actions={message({ star: { on: true, run: vi.fn() } })} />
        <CommandPalette />
      </>,
    );
    reopen();
    type("report spam");
    expect(shown()[0]).toBe("context:spam");
    type("star");
    expect(groups()[0]).toBe("This message");
    expect(shown()[0]).toBe("context:unstar");
  });

  it("the selection wins over the open message, as the keys do", () => {
    render(
      <>
        <OpenMessage actions={message()} />
        <Offer context={{ kind: "selection", heading: "2 selected", commands: [{ id: "markRead", label: "Mark as read", icon: null, shortcut: "markRead", run: vi.fn() }] }} />
        <CommandPalette />
      </>,
    );
    reopen();
    expect(groups()[0]).toBe("2 selected");
    expect(key("markRead")).toBe("Shift+I");
    expect(screen.queryByTestId("command-context:reply")).toBeNull();
  });

  it("the selection's own heading and actions come from the selection bar's hook", () => {
    function Selected() {
      usePaletteSelectionContext({ count: 3, allMatching: false, delete: vi.fn(), markRead: vi.fn(), markUnread: vi.fn(), star: vi.fn(), moveTo: vi.fn(), tags: vi.fn() });
      return null;
    }
    render(
      <>
        <Selected />
        <CommandPalette />
      </>,
    );
    reopen();
    expect(groups()[0]).toBe("3 selected");
    expect(shown().slice(0, 3)).toEqual(["context:delete", "context:markRead", "context:markUnread"]);
  });

  it("only in their own view: a message's actions are not listed in Tasks", () => {
    useUiStore.setState({ viewMode: "tasks" });
    render(
      <>
        <OpenMessage actions={message()} />
        <CommandPalette />
      </>,
    );
    reopen();
    expect(screen.queryByTestId("command-context:reply")).toBeNull();
    expect(groups()[0]).not.toBe("This message");
  });

  it("with a task open: Done, Move to a column, Assign, Due date and the rest, with the panel's keys", () => {
    useUiStore.setState({ viewMode: "tasks" });
    const actions = task();
    render(
      <>
        <OpenTask actions={actions} />
        <CommandPalette />
      </>,
    );
    reopen();
    expect(groups()[0]).toBe("This task");
    expect(shown().slice(0, 4)).toEqual(["context:done", "context:column:doing", "context:assign", "context:due"]);
    expect(command("Move to Doing")).toBeTruthy();
    expect(command("Assign to me")).toBeTruthy();
    expect(key("assign")).toBe("a");
    expect(key("due")).toBe("d");
    expect(key("done")).toBeNull();

    fireEvent.click(command("Mark as done"));
    settle();
    expect(actions.done).toHaveBeenCalledTimes(1);

    // Shortcuts off: the panel's keys are off too, and not shown.
    act(() => useUiStore.setState({ shortcutPreset: "off" }));
    reopen();
    expect(key("assign")).toBeNull();
  });

  it("shows them in Swedish", () => {
    renderWithIntl(
      <>
        <OpenMessage actions={message()} />
        <CommandPalette />
      </>,
      { locale: "sv" },
    );
    reopen();
    expect(screen.getByRole("group", { name: "Det här meddelandet" })).toBeTruthy();
  });
});

// #224: a leading @ searches contacts, # notes and ! tasks, through each
// product's own search; with nothing typed a line names the prefixes.
describe("CommandPalette prefix searches", () => {
  const contact = (id: string, name: string, person?: { id: string; primary: boolean }) => ({
    id, email: `${id}@example.com`, name, company: "", notes: "", is_favorite: false, last_contacted: null, contact_count: 0, source: "manual", created_at: "", updated_at: "", person,
  });
  const task = (id: string, title: string, completed = false, notes = "") => ({
    id, list_id: 3, uid: id, title, notes, due: null, due_all_day: false, due_zone: null, priority: 0, completed, completed_at: null, parent_id: null,
    reminder_minutes: null, mail: null, created_at: null, updated_at: null, can_write: true, position: 0, assignees: [], assigned_to_me: false,
  });
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    Object.assign(env, { files: false, chat: false, demo: false, editors: false, unread: 0, folders: [], accounts: [], inboxByAccount: true });
    localStorage.removeItem("rav-palette-recent");
    useUiStore.setState({ commandPaletteOpen: true, viewMode: "mail", shortcutPreset: "gmail", contactId: null, taskListId: null, taskId: null, searchSeed: null });
    fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = new URL(String(input), "http://localhost");
      const path = url.pathname.replace(/^.*\/api/, "");
      const body = (v: unknown) => new Response(JSON.stringify(v), { status: 200, headers: { "Content-Type": "application/json" } });
      if (path === "/contacts") return body({ contacts: [contact("carol", "Carol Example"), contact("carol2", "Carol Example", { id: "p1", primary: false })], total_count: 2 });
      if (path === "/tasks/lists") return body({ lists: [{ id: 3, name: "Garden party" }] });
      if (path === "/tasks") return body({ tasks: [task("t1", "Old picnic", true), task("t2", "Buy bread", false, "for the picnic"), task("t3", "Pack the picnic basket")] });
      return new Response("{}", { status: 404 });
    });
    vi.stubGlobal("fetch", fetchMock);
  });
  afterEach(() => vi.unstubAllGlobals());

  function show() {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={client}>
        <CommandPalette />
      </QueryClientProvider>,
    );
  }
  const requested = (path: string) =>
    fetchMock.mock.calls.map(([u]) => new URL(String(u), "http://localhost")).filter((u) => u.pathname.replace(/^.*\/api/, "") === path);

  it("names the prefixes while nothing is typed (notes only when Notes is on)", () => {
    show();
    const hint = screen.getByTestId("command-palette-prefix-hint").textContent;
    expect(hint).toContain("/Mail");
    expect(hint).toContain("@Contacts");
    expect(hint).toContain("!Tasks");
    expect(hint).not.toContain("#Notes");
    type("new");
    expect(screen.queryByTestId("command-palette-prefix-hint")).toBeNull();
  });

  it("@ searches contacts, one row per person, and opens the one chosen", async () => {
    show();
    type("@");
    // Nothing to search yet: Go to Contacts, under what to type.
    expect(shown()).toEqual(["goToContacts"]);
    expect(screen.getByRole("group", { name: "Type a name or an address to search contacts" })).toBeTruthy();

    type("@ carol");
    await waitFor(() => expect(screen.getAllByTestId("command-hit-contacts")).toHaveLength(1));
    expect(requested("/contacts")[0].searchParams.get("q")).toBe("carol");
    expect(requested("/search/all")).toHaveLength(0);
    expect(requested("/tasks/lists")).toHaveLength(0);
    expect(screen.getByTestId("command-showAll-contacts").textContent).toBe("Show all in Contacts");

    fireEvent.click(screen.getByTestId("command-hit-contacts"));
    expect(useUiStore.getState()).toMatchObject({ commandPaletteOpen: false, contactId: "carol" });
  });

  it("! searches tasks: open ones first, a title match first, with the list's name", async () => {
    show();
    type("!picnic");
    await waitFor(() => expect(screen.getAllByTestId("command-hit-tasks")).toHaveLength(3));
    const rows = screen.getAllByTestId("command-hit-tasks").map((r) => r.textContent);
    expect(rows[0]).toContain("Pack the picnic basket");
    expect(rows[0]).toContain("Garden party");
    expect(rows[1]).toContain("Buy bread");
    expect(rows[2]).toContain("Old picnic");
    expect(requested("/tasks")[0].searchParams.get("status")).toBe("all");

    fireEvent.click(screen.getByTestId("command-showAll-tasks"));
    expect(useUiStore.getState()).toMatchObject({ commandPaletteOpen: false, viewMode: "tasks", searchSeed: { view: "tasks", query: "picnic" } });
  });

  it("# is plain text while Notes is off", () => {
    show();
    type("#notes");
    expect(screen.queryByTestId("command-showAll-notes")).toBeNull();
    expect(requested("/notebook/search")).toHaveLength(0);
  });
});
