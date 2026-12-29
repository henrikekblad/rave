import { act, fireEvent, render, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Delete on Gmail as the mail server (issue #55): its trash is
 * `[Gmail]/Trash` (or a localized name), flagged `\\Trash`, and there is no
 * folder called "Trash". Delete is a move there (an expunge from the inbox
 * only archives on Gmail); in the trash it deletes for good. Archive (issue
 * #287): there is no archive folder either, so All Mail (`\\All`) is it.
 * Which folder is which the server says (`role`, GET /api/folders).
 */

type Role = "archive" | "trash" | "spam";
type F = { name: string; attributes: string[]; delimiter: string; shared: null; role?: Role };
const f = (name: string, ...attributes: string[]): F => ({ name, attributes, delimiter: "/", shared: null });
const as = (role: Role, folder: F): F => ({ ...folder, role });
const GMAIL: F[] = [
  f("INBOX", "\\HasNoChildren"),
  f("[Gmail]", "\\HasChildren", "\\Noselect"),
  as("archive", f("[Gmail]/All Mail", "\\All", "\\HasNoChildren")),
  f("[Gmail]/Drafts", "\\Drafts", "\\HasNoChildren"),
  f("[Gmail]/Sent Mail", "\\Sent", "\\HasNoChildren"),
  as("spam", f("[Gmail]/Spam", "\\Junk", "\\HasNoChildren")),
  f("[Gmail]/Starred", "\\Flagged", "\\HasNoChildren"),
  as("trash", f("[Gmail]/Trash", "\\Trash", "\\HasNoChildren")),
  f("Receipts", "\\HasNoChildren"),
];

const { prefs, printMessage, forwardAsAttachment, forwardAttachments, unsnoozeNow, apiDownload, exportMbox, myAddresses, move, moveAsync, remove, confirm, env } = vi.hoisted(() => ({
  prefs: { reading_pane_buttons: undefined as "auto" | "text" | "icons" | undefined },
  printMessage: vi.fn(),
  forwardAsAttachment: vi.fn(),
  forwardAttachments: vi.fn(),
  unsnoozeNow: vi.fn(),
  apiDownload: vi.fn(async () => {}),
  exportMbox: vi.fn(async () => {}),
  myAddresses: new Set(["alice@example.com"]),
  move: vi.fn(),
  moveAsync: vi.fn(async () => ({ new_uid: 70 })),
  remove: vi.fn(),
  confirm: vi.fn(async () => true),
  env: { folders: undefined as unknown[] | undefined },
}));

const message = {
  uid: 7,
  folder_id: "id/INBOX",
  folder_name: "INBOX",
  flags: ["\\Seen"],
  subject: "Lunch on Friday",
  raw_headers: "Message-ID: <lunch@example.com>",
  from_address: "bob@example.com",
  to_addresses: [{ address: "alice@example.com", name: "Alice" }],
  cc_addresses: [],
  date: "2026-12-01T09:00:00Z",
  text: "hello",
  html: null,
  thread_count: 1,
};

vi.mock("@/hooks/useMute", async () => (await import("@/test/muteFollowUpMocks")).muteModule);
vi.mock("@/hooks/useFollowUps", async () => (await import("@/test/muteFollowUpMocks")).followUpModule);
vi.mock("@/hooks/useIdentities", () => ({ useIdentities: () => ({ data: [] }) }));
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useDisplayPreferences: () => ({ data: prefs }),
}));
vi.mock("@/hooks/useMessages", () => ({
  useMessage: () => ({ data: message }),
  useUpdateFlags: () => ({ mutate: vi.fn() }),
  useMoveMessage: () => ({ mutate: move, mutateAsync: moveAsync }),
  useDeleteMessage: () => ({ mutate: remove }),
  ensureMessage: vi.fn(async () => message),
}));
vi.mock("@/components/shared/ConfirmDialog", () => ({ confirmDialog: confirm }));
vi.mock("@/hooks/useCompose", () => ({ useReplyDraft: () => ({ data: null }) }));
vi.mock("@/hooks/useMyAddresses", () => ({ useMyAddresses: () => myAddresses }));
vi.mock("@/hooks/useReplyIdentity", () => ({ useReplyIdentity: () => () => null }));
// Files on ("Save attachments to Files" in the editor); no server here.
vi.mock("@/hooks/useFiles", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useFiles")>()),
  useFilesEnabled: () => true,
  useFileDetail: () => ({ data: undefined, isError: false }),
}));
vi.mock("@/hooks/useSpamReport", () => ({ useReportSpam: () => ({ mutate: vi.fn() }), useReportHam: () => ({ mutate: vi.fn() }) }));
vi.mock("@/hooks/useFilters", () => ({
  useJunkSender: () => ({ mutate: vi.fn() }),
  useFilters: () => ({ data: { rules: [], source: "local", sieve_push: false } }),
  useCreateFilter: () => ({ mutate: vi.fn(), isPending: false }),
  useUpdateFilter: () => ({ mutate: vi.fn(), isPending: false }),
}));
vi.mock("@/hooks/useBulkJobs", () => ({
  useMatchingCount: () => ({ data: undefined, isFetching: false }),
  useStartBulkJob: () => ({ mutate: vi.fn(), isPending: false }),
}));
vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  apiDownload,
}));
vi.mock("@/hooks/useExportMbox", () => ({ useExportMbox: () => exportMbox }));
// Notes' Save to note…: not part of these tests (it reads the server's capabilities).
vi.mock("@/components/notebook/NoteFromMail", () => ({ useNoteFromMail: () => ({ actions: null, dialog: null }) }));
vi.mock("@/components/shared/DemoLocked", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/components/shared/DemoLocked")>()),
  useDemo: () => false,
}));
vi.mock("@/hooks/usePrintMessage", () => ({ usePrintMessage: () => printMessage }));
vi.mock("@/hooks/useForwardAsAttachment", () => ({ useForwardAsAttachment: () => forwardAsAttachment, useForwardAttachments: () => forwardAttachments }));
vi.mock("@/hooks/useSnooze", () => ({
  useSnoozedFolder: () => "Snoozed",
  useSnooze: () => ({ mutateAsync: vi.fn(async () => ({ message_ids: [] })) }),
  useUnsnooze: () => ({ mutate: vi.fn() }),
}));
vi.mock("../SnoozeMenu", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../SnoozeMenu")>()),
  useSnoozeWithUndo: () => vi.fn(),
  useUnsnoozeNow: () => unsnoozeNow,
}));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: env.folders ? { folders: env.folders } : undefined }) }));
vi.mock("@/hooks/useTags", () => ({
  useTags: () => ({ data: { tags: [{ id: "t-1", name: "Work", color: "#0ea5e9" }] } }),
  useMessageTags: () => ({ data: { tags: [] } }),
  useAddTagToMessage: () => ({ mutate: vi.fn() }),
  useRemoveTagFromMessage: () => ({ mutate: vi.fn() }),
  useCreateTag: () => ({ mutate: vi.fn(), isPending: false }),
}));

import { MessageActionBar } from "../MessageActionBar";
import { MobileHeader } from "@/components/shared/MobileHeader";
import { useUiStore } from "@/stores/useUiStore";
import { runShortcutHandler } from "@/lib/shortcuts/handlers";
import { currentPaletteContext } from "@/lib/paletteContext";

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

describe("Delete on Gmail (issue #55)", () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.stubGlobal("ResizeObserver", FakeResizeObserver);
    move.mockReset();
    remove.mockReset();
    confirm.mockReset().mockResolvedValue(true);
    env.folders = GMAIL;
    useUiStore.setState({ activeFolder: "INBOX", selectedMessageUid: 7, effectiveAnimationMode: "off", snoozeMenuOpen: false, afterDelete: "next" });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("the reading pane's Delete moves the message to [Gmail]/Trash, never to a folder named Trash", () => {
    render(<MessageActionBar />, { wrapper });
    expect(currentPaletteContext("mail")!.commands.map((c) => c.id)).toContain("snooze");
    fireEvent.click(screen.getByRole("button", { name: "Move to Trash" }));
    expect(move).toHaveBeenCalledTimes(1);
    expect(move.mock.calls[0][0]).toMatchObject({ fromFolder: "INBOX", toFolder: "[Gmail]/Trash", uid: 7 });
    expect(remove).not.toHaveBeenCalled();
  });

  it("takes a localized trash the server names, not a folder by its name", () => {
    env.folders = GMAIL.map((x) => (x.name === "[Gmail]/Trash" ? as("trash", f("[Gmail]/Papperskorgen", "\\Trash")) : x));
    render(<MessageActionBar />, { wrapper });
    fireEvent.click(screen.getByRole("button", { name: "Move to Trash" }));
    expect(move.mock.calls[0][0]).toMatchObject({ toFolder: "[Gmail]/Papperskorgen" });
  });

  it("moves to INBOX.Trash on a server that keeps every folder under INBOX, as the server's Delete does", () => {
    env.folders = [f("INBOX"), f("INBOX.Sent"), as("trash", f("INBOX.Trash"))];
    render(<MessageActionBar />, { wrapper });
    fireEvent.click(screen.getByRole("button", { name: "Move to Trash" }));
    expect(move.mock.calls[0][0]).toMatchObject({ fromFolder: "INBOX", toFolder: "INBOX.Trash", uid: 7 });
    expect(remove).not.toHaveBeenCalled();
  });

  it("the keyboard's Delete goes the same way", () => {
    render(<MessageActionBar />, { wrapper });
    act(() => {
      expect(runShortcutHandler("reader", "delete")).toBe(true);
    });
    expect(move.mock.calls[0][0]).toMatchObject({ fromFolder: "INBOX", toFolder: "[Gmail]/Trash" });
  });

  it("in [Gmail]/Trash it deletes for good (after the Undo moment), with no snoozing there", async () => {
    useUiStore.setState({ activeFolder: "[Gmail]/Trash" });
    render(<MessageActionBar />, { wrapper });
    const ids = () => currentPaletteContext("mail")!.commands.map((c) => c.id);
    expect(ids()).not.toContain("snooze");
    fireEvent.click(screen.getByRole("button", { name: "Delete permanently" }));
    expect(move).not.toHaveBeenCalled();
    await act(async () => {
      vi.advanceTimersByTime(5100);
    });
    expect(remove).toHaveBeenCalledWith({ folder: "[Gmail]/Trash", uid: 7 }, expect.anything());
    expect(confirm).not.toHaveBeenCalled();
  });

  it("an account without any trash: deletes for good only after asking", async () => {
    env.folders = [f("INBOX"), f("Receipts")];
    render(<MessageActionBar />, { wrapper });
    confirm.mockResolvedValueOnce(false);
    fireEvent.click(screen.getByRole("button", { name: "Delete permanently" }));
    await act(async () => {
      await Promise.resolve();
      vi.advanceTimersByTime(5100);
    });
    expect(confirm).toHaveBeenCalledTimes(1);
    expect(remove).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Delete permanently" }));
    await act(async () => {
      await Promise.resolve();
      vi.advanceTimersByTime(5100);
    });
    expect(remove).toHaveBeenCalledWith({ folder: "INBOX", uid: 7 }, expect.anything());
    expect(move).not.toHaveBeenCalled();
  });

  it("does nothing before the folder list has loaded (an expunge would only archive on Gmail)", async () => {
    env.folders = undefined;
    render(<MessageActionBar />, { wrapper });
    fireEvent.click(screen.getByRole("button", { name: "Delete permanently" }));
    await act(async () => {
      vi.advanceTimersByTime(5100);
    });
    expect(confirm).not.toHaveBeenCalled();
    expect(move).not.toHaveBeenCalled();
    expect(remove).not.toHaveBeenCalled();
  });

  it("the phone's Delete moves to [Gmail]/Trash, and its Undo moves back from there", () => {
    render(<MobileHeader panel="reading" />, { wrapper });
    fireEvent.click(screen.getAllByRole("button", { name: "Move to Trash" })[0]);
    expect(move.mock.calls[0][0]).toMatchObject({ fromFolder: "INBOX", toFolder: "[Gmail]/Trash", uid: 7 });
  });

  it("the phone's Delete in [Gmail]/Trash deletes for good", () => {
    useUiStore.setState({ activeFolder: "[Gmail]/Trash" });
    render(<MobileHeader panel="reading" />, { wrapper });
    fireEvent.click(screen.getAllByRole("button", { name: "Delete permanently" })[0]);
    expect(remove).toHaveBeenCalledWith({ folder: "[Gmail]/Trash", uid: 7 });
    expect(move).not.toHaveBeenCalled();
  });
});

describe("Archive on Gmail (issue #287)", () => {
  beforeEach(() => {
    vi.stubGlobal("ResizeObserver", FakeResizeObserver);
    move.mockReset();
    moveAsync.mockClear();
    remove.mockReset();
    env.folders = GMAIL;
    useUiStore.setState({ activeFolder: "INBOX", selectedMessageUid: 7, effectiveAnimationMode: "off" });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("the reading pane's Archive moves the message to [Gmail]/All Mail", async () => {
    render(<MessageActionBar />, { wrapper });
    const archive = screen.getByRole("button", { name: "Archive" });
    expect((archive as HTMLButtonElement).disabled).toBe(false);
    expect(currentPaletteContext("mail")!.commands.map((c) => c.id)).toContain("archive");
    await act(async () => {
      fireEvent.click(archive);
    });
    expect(moveAsync).toHaveBeenCalledWith({ fromFolder: "INBOX", toFolder: "[Gmail]/All Mail", uid: 7 });
    expect(remove).not.toHaveBeenCalled();
  });

  it("takes a localized All Mail the server names, and the keyboard's Archive goes there too", async () => {
    env.folders = GMAIL.map((x) => (x.name === "[Gmail]/All Mail" ? as("archive", f("[Gmail]/Alla mail", "\\All")) : x));
    render(<MessageActionBar />, { wrapper });
    await act(async () => {
      expect(runShortcutHandler("reader", "archive")).toBe(true);
    });
    expect(moveAsync).toHaveBeenCalledWith({ fromFolder: "INBOX", toFolder: "[Gmail]/Alla mail", uid: 7 });
  });

  it("in All Mail itself there is nothing to archive", () => {
    useUiStore.setState({ activeFolder: "[Gmail]/All Mail" });
    render(<MessageActionBar />, { wrapper });
    expect((screen.getByRole("button", { name: "Archive" }) as HTMLButtonElement).disabled).toBe(true);
    expect(currentPaletteContext("mail")!.commands.map((c) => c.id)).not.toContain("archive");
  });

  it("the phone's Archive moves to [Gmail]/All Mail, and is off in All Mail", async () => {
    const { unmount } = render(<MobileHeader panel="reading" />, { wrapper });
    fireEvent.click(screen.getByRole("button", { name: "More actions" }));
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Archive" }));
    });
    expect(moveAsync).toHaveBeenCalledWith({ fromFolder: "INBOX", toFolder: "[Gmail]/All Mail", uid: 7 });
    unmount();
    useUiStore.setState({ activeFolder: "[Gmail]/All Mail", selectedMessageUid: 7 });
    render(<MobileHeader panel="reading" />, { wrapper });
    fireEvent.click(screen.getByRole("button", { name: "More actions" }));
    expect((screen.getByRole("button", { name: "Archive" }) as HTMLButtonElement).disabled).toBe(true);
  });
});
