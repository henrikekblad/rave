import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { NotePickerDialog } from "../NotePickerDialog";

vi.mock("@/hooks/useNotebook", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useNotebook")>()),
  useNoteTitles: () => ({
    data: [
      { id: "plan00000001", title: "Plans", parent_id: null },
      { id: "trip00000001", title: "Trip", parent_id: null },
    ],
  }),
}));

const pressed = (name: string) => screen.getByRole("button", { name }).getAttribute("aria-pressed");

describe("NotePickerDialog", () => {
  it("with a new-note row: it comes first and is chosen, so Enter and the confirm button make a new note", () => {
    const onNew = vi.fn();
    const onPick = vi.fn();
    render(<NotePickerDialog title="Save to a note" confirmLabel="Save" allowTop={false} newNote={{ label: "New note in Inbox", onPick: onNew }} onPick={onPick} onClose={() => {}} />);
    const rows = screen.getAllByRole("listitem").map((li) => li.textContent);
    expect(rows).toEqual(["New note in Inbox", "Plans", "Trip"]);
    expect(pressed("New note in Inbox")).toBe("true");
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(false);
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Find a note" }), { key: "Enter" });
    expect(onNew).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(onNew).toHaveBeenCalledTimes(2);
    expect(onPick).not.toHaveBeenCalled();
  });

  it("the new-note row stays while typing; a note picked instead goes to onPick", () => {
    const onNew = vi.fn();
    const onPick = vi.fn();
    render(<NotePickerDialog title="Save to a note" confirmLabel="Save" allowTop={false} newNote={{ label: "New note in Inbox", onPick: onNew }} onPick={onPick} onClose={() => {}} />);
    fireEvent.change(screen.getByRole("textbox", { name: "Find a note" }), { target: { value: "tri" } });
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["New note in Inbox", "Trip"]);
    fireEvent.click(screen.getByRole("button", { name: "Trip" }));
    expect(pressed("New note in Inbox")).toBe("false");
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Find a note" }), { key: "Enter" });
    expect(onPick).toHaveBeenCalledWith("trip00000001");
    expect(onNew).not.toHaveBeenCalled();
  });

  it("without one (Move to…): nothing is chosen at first, and Enter does nothing until a place is", () => {
    const onPick = vi.fn();
    render(<NotePickerDialog title="Move to" confirmLabel="Move" onPick={onPick} onClose={() => {}} />);
    expect(screen.queryByRole("button", { name: "New note in Inbox" })).toBeNull();
    expect(screen.getByRole("button", { name: "Move" }).hasAttribute("disabled")).toBe(true);
    const find = screen.getByRole("textbox", { name: "Find a note" });
    fireEvent.keyDown(find, { key: "Enter" });
    expect(onPick).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Top of the notebook" }));
    fireEvent.keyDown(find, { key: "Enter" });
    expect(onPick).toHaveBeenCalledWith(null);
  });
});
