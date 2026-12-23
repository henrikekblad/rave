import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { sortOfQuery, withSort } from "@/lib/filesPlace";
import { SaveViewDialog, SavedViewsList } from "../SavedViews";

const h = vi.hoisted(() => ({
  save: vi.fn(),
  remove: vi.fn(),
  update: vi.fn(),
  views: [] as { id: number; name: string; query: string }[],
  kinds: [] as string[],
  toastSuccess: vi.fn(),
}));

vi.mock("@/hooks/useSavedSearches", () => ({
  useSavedSearches: (kind: string) => (h.kinds.push(kind), { data: h.views }),
  useSaveSearch: (kind: string) => (h.kinds.push(kind), { mutate: h.save, isPending: false }),
  useDeleteSavedSearch: (kind: string) => (h.kinds.push(kind), { mutate: h.remove }),
  useUpdateSavedSearch: (kind: string) => (h.kinds.push(kind), { mutate: h.update, isPending: false }),
}));
vi.mock("sonner", () => ({ toast: { success: h.toastSuccess, error: vi.fn() } }));

describe("Files saved views", () => {
  beforeEach(() => {
    h.save.mockReset();
    h.remove.mockReset();
    h.update.mockReset();
    h.toastSuccess.mockReset();
    h.views = [];
    h.kinds = [];
  });

  it("puts the order in the query", () => {
    expect(sortOfQuery("in:Receipts sort:Newest")).toBe("newest");
    expect(sortOfQuery("in:Receipts sort:random")).toBeNull();
    expect(withSort("in:Receipts sort:oldest type:pdf", "largest")).toBe("in:Receipts type:pdf sort:largest");
    expect(withSort("in:Receipts order:name", null)).toBe("in:Receipts");
  });

  it("saves the search under a name with its order", () => {
    h.save.mockImplementation((_body, opts) => opts.onSuccess());
    const onClose = vi.fn();
    render(<SaveViewDialog query="in:Receipts type:pdf" onClose={onClose} />);
    const save = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: " Receipts 2026 " } });
    fireEvent.change(screen.getByLabelText("Order"), { target: { value: "newest" } });
    expect(screen.getByText("in:Receipts type:pdf sort:newest")).toBeTruthy();
    fireEvent.click(save);
    expect(h.save).toHaveBeenCalledWith({ name: "Receipts 2026", query: "in:Receipts type:pdf sort:newest" }, expect.anything());
    expect(h.toastSuccess).toHaveBeenCalledWith("View “Receipts 2026” saved");
    expect(onClose).toHaveBeenCalled();
    expect(h.kinds).toContain("files");
    expect(h.kinds).not.toContain("mail");
  });

  it("lists the views in the sidebar, opens and removes one", () => {
    const onPlace = vi.fn();
    const { container, rerender } = render(<SavedViewsList place={{ kind: "folder", id: null }} onPlace={onPlace} itemClass="item" activeClass="active" />);
    expect(container.textContent).toBe("");
    h.views = [{ id: 4, name: "Large PDFs", query: "type:pdf sort:largest" }];
    rerender(<SavedViewsList place={{ kind: "search", query: "type:pdf sort:largest" }} onPlace={onPlace} itemClass="item" activeClass="active" />);
    const open = screen.getByRole("button", { name: "Large PDFs" });
    expect(open.getAttribute("aria-current")).toBe("page");
    fireEvent.click(open);
    expect(onPlace).toHaveBeenCalledWith({ kind: "search", query: "type:pdf sort:largest" });
  });

  const list = (query = "type:pdf larger:10M") => {
    h.views = [{ id: 4, name: "Large PDFs", query: "type:pdf sort:largest" }];
    render(<SavedViewsList place={{ kind: "search", query }} onPlace={vi.fn()} itemClass="item" activeClass="active" />);
  };
  const openMenu = () => fireEvent.keyDown(screen.getByRole("button", { name: "Large PDFs" }), { key: "F10", shiftKey: true });

  it("renames a view from its menu (Shift+F10)", () => {
    h.update.mockImplementation((_body, opts) => opts.onSuccess());
    list();
    openMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
    const field = screen.getByLabelText("Name") as HTMLInputElement;
    expect(field.value).toBe("Large PDFs");
    fireEvent.change(field, { target: { value: " Big PDFs " } });
    fireEvent.click(screen.getByRole("button", { name: "Rename" }));
    expect(h.update).toHaveBeenCalledWith({ id: 4, name: "Big PDFs" }, expect.anything());
    expect(screen.queryByLabelText("Name")).toBeNull();
  });

  it("updates a view to the search shown now, from the ⋯ menu", () => {
    h.update.mockImplementation((_body, opts) => opts.onSuccess());
    list("type:pdf larger:10M");
    fireEvent.keyDown(screen.getByRole("button", { name: "Actions for Large PDFs" }), { key: "Enter" });
    fireEvent.click(screen.getByRole("menuitem", { name: "Update to the current search" }));
    expect(h.update).toHaveBeenCalledWith({ id: 4, query: "type:pdf larger:10M" }, expect.anything());
    expect(h.toastSuccess).toHaveBeenCalledWith("View “Large PDFs” updated");
  });

  it("offers no update when no other search is shown", () => {
    list("type:pdf sort:largest");
    openMenu();
    expect(screen.getByRole("menuitem", { name: "Update to the current search" }).getAttribute("aria-disabled")).toBe("true");
  });

  it("deletes a view from the context menu", () => {
    list();
    fireEvent.contextMenu(screen.getByRole("button", { name: "Large PDFs" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete" }));
    expect(h.remove).toHaveBeenCalledWith(4, expect.anything());
  });
});
