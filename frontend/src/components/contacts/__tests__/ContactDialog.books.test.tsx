import { fireEvent, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";

const books = vi.hoisted(() => ({
  list: [
    { id: 21, name: "Contacts", account: "Nextcloud", can_write: true },
    { id: 20, name: "Shared", account: "Nextcloud", can_write: false },
    { id: 22, name: "Family", account: "iCloud", can_write: true },
  ],
}));
vi.mock("@/hooks/useContacts", () => ({ useContactBooks: () => ({ data: books.list }) }));

import { ContactDialog } from "../ContactDialog";

describe("ContactDialog with address books", () => {
  it("creates new contacts in the first address book, with more addresses and phones", () => {
    const onSubmit = vi.fn();
    renderWithIntl(<ContactDialog open onClose={vi.fn()} onSubmit={onSubmit} isPending={false} />, { locale: "en" });
    const select = screen.getByLabelText("Save in") as HTMLSelectElement;
    expect(select.value).toBe("21");
    expect(Array.from(select.options).map((o) => o.textContent)).toEqual(["Contacts (Nextcloud)", "Family (iCloud)", "Rave only"]);
    fireEvent.change(screen.getByLabelText(/Email address/), { target: { value: "dag@example.com" } });
    fireEvent.change(screen.getByLabelText("More email addresses"), { target: { value: " dag@home.example \n\n" } });
    fireEvent.change(screen.getByLabelText("Phone numbers"), { target: { value: "+46 70 1\n+46 8 2" } });
    fireEvent.change(select, { target: { value: "22" } });
    fireEvent.click(screen.getByRole("button", { name: "Create contact" }));
    expect(onSubmit).toHaveBeenCalledWith(
      expect.objectContaining({ email: "dag@example.com", emails: ["dag@home.example"], phones: ["+46 70 1", "+46 8 2"], book_id: 22 }),
    );
  });

  it("keeps a new contact in Rave only when chosen, and offers no book when editing", () => {
    const onSubmit = vi.fn();
    const { unmount } = renderWithIntl(<ContactDialog open onClose={vi.fn()} onSubmit={onSubmit} isPending={false} initialEmail="a@example.com" />, {
      locale: "en",
    });
    fireEvent.change(screen.getByLabelText("Save in"), { target: { value: "" } });
    fireEvent.click(screen.getByRole("button", { name: "Create contact" }));
    expect(onSubmit.mock.calls[0][0].book_id).toBeUndefined();
    unmount();

    renderWithIntl(
      <ContactDialog open mode="edit" onClose={vi.fn()} onSubmit={onSubmit} isPending={false} initialEmail="a@example.com" initialPhones={["123"]} />,
      { locale: "en" },
    );
    expect(screen.queryByLabelText("Save in")).toBeNull();
    expect((screen.getByLabelText("Phone numbers") as HTMLTextAreaElement).value).toBe("123");
  });
});
