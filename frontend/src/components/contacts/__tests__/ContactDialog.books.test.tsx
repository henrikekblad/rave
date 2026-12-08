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
    fireEvent.change(screen.getAllByLabelText("Type of address")[0], { target: { value: "work" } });
    fireEvent.click(screen.getByRole("button", { name: "Add email address" }));
    fireEvent.change(screen.getByLabelText("Other email address"), { target: { value: " dag@home.example " } });
    fireEvent.change(screen.getAllByLabelText("Type of address")[1], { target: { value: "home" } });
    // A new number is a mobile; the second one a work fax; an empty row is dropped.
    fireEvent.click(screen.getByRole("button", { name: "Add phone number" }));
    fireEvent.click(screen.getByRole("button", { name: "Add phone number" }));
    fireEvent.click(screen.getByRole("button", { name: "Add phone number" }));
    const numbers = screen.getAllByLabelText("Phone number");
    fireEvent.change(numbers[0], { target: { value: "+46 70 1" } });
    fireEvent.change(numbers[1], { target: { value: "+46 8 2" } });
    const kinds = screen.getAllByLabelText("Type of number") as HTMLSelectElement[];
    expect(kinds[0].value).toBe("cell");
    expect(Array.from(kinds[0].options).map((o) => o.textContent)).toEqual(["Mobile", "Home", "Work", "Main", "Home fax", "Work fax", "Fax", "Pager", "No type"]);
    fireEvent.change(kinds[1], { target: { value: "work fax" } });
    fireEvent.change(select, { target: { value: "22" } });
    fireEvent.click(screen.getByRole("button", { name: "Create contact" }));
    expect(onSubmit).toHaveBeenCalledWith(
      expect.objectContaining({
        email: "dag@example.com",
        email_kind: { types: ["work"] },
        emails: [{ value: "dag@home.example", types: ["home"] }],
        phones: [
          { value: "+46 70 1", types: ["cell"] },
          { value: "+46 8 2", types: ["work", "fax"] },
        ],
        book_id: 22,
      }),
    );
  });

  it("saves a contact without an address when it has a phone number, and nothing without anything", () => {
    const onSubmit = vi.fn();
    renderWithIntl(<ContactDialog open onClose={vi.fn()} onSubmit={onSubmit} isPending={false} />, { locale: "en" });
    const create = screen.getByRole("button", { name: "Create contact" }) as HTMLButtonElement;
    expect(create.disabled).toBe(true);
    expect(screen.getByTestId("contact-needs-one").textContent).toBe("Enter a name, an email address, a phone number or a company.");
    expect((screen.getByLabelText(/Email address/) as HTMLInputElement).required).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "Add phone number" }));
    fireEvent.change(screen.getByLabelText("Phone number"), { target: { value: "+46 8 555" } });
    expect(create.disabled).toBe(false);
    expect(screen.queryByTestId("contact-needs-one")).toBeNull();
    fireEvent.click(create);
    expect(onSubmit).toHaveBeenCalledWith(expect.objectContaining({ email: "", phones: [{ value: "+46 8 555", types: ["cell"] }] }));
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
      <ContactDialog
        open
        mode="edit"
        onClose={vi.fn()}
        onSubmit={onSubmit}
        isPending={false}
        initialEmail="a@example.com"
        initialPhones={[
          { value: "123", types: ["home", "cell"] },
          { value: "456", types: [], label: "Grandma" },
        ]}
      />,
      { locale: "en" },
    );
    expect(screen.queryByLabelText("Save in")).toBeNull();
    expect(screen.getAllByLabelText("Phone number").map((i) => (i as HTMLInputElement).value)).toEqual(["123", "456"]);
    // Kinds the form does not offer stay as they are until another is chosen.
    const kinds = screen.getAllByLabelText("Type of number") as HTMLSelectElement[];
    expect(kinds.map((k) => k.selectedOptions[0].textContent)).toEqual(["Mobile", "Grandma"]);
    fireEvent.change(kinds[1], { target: { value: "pager" } });
    fireEvent.click(screen.getByRole("button", { name: "Remove 123" }));
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(onSubmit.mock.calls[1][0].phones).toEqual([{ value: "456", types: ["pager"] }]);
  });

  it("saves a birthday with or without the year, and postal addresses", () => {
    const onSubmit = vi.fn();
    renderWithIntl(
      <ContactDialog
        open
        mode="edit"
        onClose={vi.fn()}
        onSubmit={onSubmit}
        isPending={false}
        initialEmail="a@example.com"
        initialBirthday="1985-04-12"
        initialAddresses={[{ street: "Main St 1", city: "Springfield", region: "", postal_code: "12345", country: "", types: ["work"] }]}
      />,
      { locale: "en" },
    );
    expect((screen.getByLabelText("Day") as HTMLSelectElement).value).toBe("12");
    expect((screen.getByLabelText("Month") as HTMLSelectElement).value).toBe("4");
    expect((screen.getByLabelText("Year") as HTMLInputElement).value).toBe("1985");
    expect((screen.getByLabelText("Type of postal address") as HTMLSelectElement).value).toBe("work");
    fireEvent.change(screen.getByLabelText("Year"), { target: { value: "" } });
    fireEvent.change(screen.getByLabelText("City"), { target: { value: "Shelbyville" } });
    fireEvent.click(screen.getByRole("button", { name: "Add address" }));
    // An empty new address is dropped.
    expect(screen.getAllByTestId("address-row")).toHaveLength(2);
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(onSubmit.mock.calls[0][0]).toMatchObject({
      birthday: "--04-12",
      addresses: [{ street: "Main St 1", city: "Shelbyville", postal_code: "12345", types: ["work"] }],
    });
    // Without a day or month: none.
    fireEvent.change(screen.getByLabelText("Day"), { target: { value: "" } });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(onSubmit.mock.calls[1][0].birthday).toBe("");
  });
});
