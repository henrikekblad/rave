import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ActionTooltipProvider } from "../ActionTooltip";
import { MessageMoreMenu, type MoreMenuNotes } from "../MessageMoreMenu";
import { useNoteFromMail } from "@/components/notebook/NoteFromMail";
import { callsTo, json, stubChatServer } from "@/test/chatServer";
import { useUiStore } from "@/stores/useUiStore";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn(), warning: vi.fn() } }));
vi.mock("@/components/shared/DemoLocked", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/components/shared/DemoLocked")>()),
  useDemo: () => false,
}));
vi.mock("@/lib/shortcuts/useShortcutBindings", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/shortcuts/useShortcutBindings")>()),
  useShortcutBindings: () => ({}),
}));
vi.mock("@/hooks/useNotebook", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useNotebook")>()),
  useNotebookEnabled: () => true,
  useNoteTitles: () => ({ data: [{ id: "plan00000001", title: "Plans", parent_id: null }] }),
}));

afterEach(() => vi.unstubAllGlobals());

function Menu({ notes }: { notes?: MoreMenuNotes }) {
  return (
    <ActionTooltipProvider>
      <MessageMoreMenu
        disabled={false}
        showLabel={false}
        snoozeOpen={false}
        onSnoozeOpenChange={() => {}}
        snoozeDisabled={false}
        onSnooze={() => {}}
        onPrint={() => {}}
        onDownloadEml={() => {}}
        onExportMbox={() => {}}
        onMakeTask={() => {}}
        notes={notes}
      />
    </ActionTooltipProvider>
  );
}

/** The menu wired as the reading pane wires it, for the message INBOX-id/5. */
function Wired() {
  const { actions, dialog } = useNoteFromMail();
  const mail = { folderId: "INBOX-id", uid: 5 };
  return (
    <>
      <Menu notes={actions ? { onSave: () => actions.save(mail) } : undefined} />
      {dialog}
    </>
  );
}

const openMenu = () => {
  fireEvent.click(screen.getByRole("button", { name: "More actions" }));
  return screen.getByRole("menu", { name: "More actions" });
};

const openPicker = () => {
  fireEvent.click(within(openMenu()).getByRole("menuitem", { name: "Save to note…" }));
  return screen.getByRole("dialog", { name: "Save the email to a note" });
};

describe("saving a mail in Notes", () => {
  it("is offered only with Notes, as one Save to note… entry", () => {
    render(<Menu />);
    expect(within(openMenu()).queryByRole("menuitem", { name: "Save to note…" })).toBeNull();
    cleanup();
    render(<Menu notes={{ onSave: () => {} }} />);
    const menu = openMenu();
    expect(within(menu).getByRole("menuitem", { name: "Save to note…" })).toBeTruthy();
    expect(within(menu).queryByRole("menuitem", { name: /Save as note|Add to note/ })).toBeNull();
  });

  it("saves the mail as a new note in the Inbox with Enter (chosen first) and offers to open it", async () => {
    const { toast } = await import("sonner");
    const fetchMock = stubChatServer({ "POST /notebook/from-mail": () => json(201, { id: "new000000001", title: "Offer" }) });
    render(<Wired />);
    const dialog = openPicker();
    expect(within(dialog).getByRole("button", { name: "New note in Inbox" }).getAttribute("aria-pressed")).toBe("true");
    expect(within(dialog).queryByText("Top of the notebook")).toBeNull();
    fireEvent.keyDown(within(dialog).getByRole("textbox", { name: "Find a note" }), { key: "Enter" });
    await waitFor(() => expect(toast.success).toHaveBeenCalled());
    const [call] = callsTo(fetchMock, "POST", "/notebook/from-mail");
    const body = JSON.parse(String((call[1] as RequestInit).body));
    expect(body).toMatchObject({ folder_id: "INBOX-id", uid: 5 });
    expect(body.note_id).toBeUndefined();
    const [message, opts] = vi.mocked(toast.success).mock.calls.at(-1)!;
    expect(message).toBe("Saved as a note");
    (opts as unknown as { action: { onClick: () => void } }).action.onClick();
    expect(useUiStore.getState().viewMode).toBe("notes");
    expect(useUiStore.getState().notesPlace).toBe("new000000001");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("adds the mail to a note picked by its title instead", async () => {
    const { toast } = await import("sonner");
    const fetchMock = stubChatServer({ "POST /notebook/from-mail": () => json(200, { id: "plan00000001", title: "Plans" }) });
    render(<Wired />);
    const dialog = openPicker();
    fireEvent.click(within(dialog).getByText("Plans"));
    expect(within(dialog).getByRole("button", { name: "New note in Inbox" }).getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith("Added to “Plans”", expect.anything()));
    const [call] = callsTo(fetchMock, "POST", "/notebook/from-mail");
    expect(JSON.parse(String((call[1] as RequestInit).body))).toMatchObject({ folder_id: "INBOX-id", uid: 5, note_id: "plan00000001" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
