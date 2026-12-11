import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import type { Contact, ContactBook, ContactGroup } from "@/types/contact";

function contact(id: string, name: string, extra: Partial<Contact> = {}): Contact {
  return {
    id,
    email: `${id}@example.com`,
    name,
    company: "",
    notes: "",
    is_favorite: false,
    last_contacted: null,
    contact_count: 0,
    source: "manual",
    created_at: "2026-01-02T10:00:00Z",
    updated_at: "2026-01-02T10:00:00Z",
    ...extra,
  };
}

const state = vi.hoisted(() => ({
  contacts: [] as Contact[],
  groups: [] as ContactGroup[],
  books: [] as ContactBook[],
  members: undefined as { members: { id: string }[] } | undefined,
  mobile: false,
}));

// No exit animations: panes swap at once.
vi.mock("framer-motion", async (importOriginal) => {
  const actual = await importOriginal<typeof import("framer-motion")>();
  return { ...actual, AnimatePresence: ({ children }: { children: ReactNode }) => <>{children}</> };
});

vi.mock("@/hooks/useAllContacts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/hooks/useAllContacts")>();
  return { ...actual, useAllContacts: () => ({ data: state.contacts, isLoading: false, error: null }) };
});

const deleteMutate = vi.fn((_id: string, opts?: { onSuccess?: () => void }) => opts?.onSuccess?.());
const mutation = { mutate: vi.fn(), isPending: false, isSuccess: false, data: undefined };
vi.mock("@/hooks/useContacts", () => ({
  useCreateContact: () => mutation,
  useDeleteContact: () => ({ ...mutation, mutate: deleteMutate }),
  useImportContacts: () => mutation,
  useUpdateContact: () => mutation,
  useContactBooks: () => ({ data: state.books }),
}));

vi.mock("@/hooks/useContactGroups", () => ({
  useContactGroups: () => ({ data: { groups: state.groups } }),
  useCreateGroup: () => mutation,
  useUpdateGroup: () => mutation,
  useDeleteGroup: () => mutation,
  useGroupMembers: (id: string | null) => ({ data: id ? state.members : undefined }),
  useAddGroupMember: () => mutation,
  useRemoveGroupMember: () => mutation,
}));

vi.mock("@/hooks/useIsMobile", () => ({ useIsMobile: () => state.mobile }));
vi.mock("@/lib/api", () => ({ apiGet: vi.fn(async () => ({ groups: [] })), apiDownload: vi.fn() }));

import { ContactsPanel } from "../ContactsPanel";
import { ContactMasonry } from "../ContactMasonry";

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

const jsdomOffsets = {
  offsetHeight: Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight"),
  offsetWidth: Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetWidth"),
};

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  Element.prototype.scrollIntoView ??= function () {};
  // jsdom lays nothing out: give the list a height, so the virtual list has rows.
  for (const [prop, px] of [["offsetHeight", 600], ["offsetWidth", 360]] as const) {
    Object.defineProperty(HTMLElement.prototype, prop, {
      configurable: true,
      get(this: HTMLElement) {
        return this.dataset.testid === "contacts-list" ? px : 0;
      },
    });
  }
});

afterAll(() => {
  for (const [prop, d] of Object.entries(jsdomOffsets)) Object.defineProperty(HTMLElement.prototype, prop, d!);
});

const people = [
  contact("o", "Örjan Ek"),
  contact("b", "Bertil Berg", { company: "Acme" }),
  contact("a", "Anna Andersson"),
  contact("c", "Cecilia Carlsson", { phones: [{ value: "+46 70 123", types: ["cell"] }] }),
  contact("n", "", { email: "42@example.com" }),
];

beforeEach(() => {
  state.contacts = people;
  state.groups = [];
  state.books = [];
  state.members = undefined;
  localStorage.clear();
  state.mobile = false;
  deleteMutate.mockClear();
});

/** The names in the list, in its order. */
function listNames() {
  const list = screen.getByTestId("contacts-list");
  return Array.from(list.querySelectorAll("button span.truncate")).map((s) => s.textContent);
}

describe("ContactsPanel", () => {
  it("offers the duplicates only when there are some, with how many", async () => {
    const { apiGet } = await import("@/lib/api");
    vi.mocked(apiGet).mockImplementation(async (path: string) =>
      path === "/contacts/duplicates?count=1" ? { likely: 2, possible: 1 } : path === "/contacts/duplicates" ? { groups: [], dismissed: [], phone_country: { chosen: null, guessed: null } } : path === "/health" ? { capabilities: [] } : path === "/contacts/chat-suggestions" ? { available: false, suggestions: [], dismissed: [], links: [] } : { groups: [] },
    );
    render(<ContactsPanel />, { wrapper });
    const button = await screen.findByRole("button", { name: "3 possible duplicates" });
    fireEvent.click(button);
    expect(await screen.findByText("No duplicates found.")).toBeTruthy();
    expect(screen.queryByTestId("contacts-list")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Back to contacts" }));
    expect(screen.getByTestId("contacts-list")).toBeTruthy();
    vi.mocked(apiGet).mockImplementation(async () => ({ groups: [] }));
  });

  it("has no duplicates button without duplicates", async () => {
    render(<ContactsPanel />, { wrapper });
    await act(async () => {});
    expect(screen.queryByRole("button", { name: /possible duplicate/ })).toBeNull();
  });

  it("lists everyone in index order with letter headers and the rail", () => {
    render(<ContactsPanel />, { wrapper });
    expect(listNames()).toEqual(["42@example.com", "Anna Andersson", "Bertil Berg", "Cecilia Carlsson", "Örjan Ek"]);
    const list = screen.getByTestId("contacts-list");
    const headers = Array.from(list.querySelectorAll("div.bg-muted\\/50")).map((h) => h.textContent);
    expect(headers).toEqual(["#", "A", "B", "C", "Ö"]);
    const rail = screen.getByRole("toolbar", { name: "Alphabet index" });
    expect(within(rail).getByRole("button", { name: "Jump to letter D" }).getAttribute("aria-disabled")).toBe("true");
    expect(within(rail).getByRole("button", { name: "Jump to letter Ö" }).getAttribute("aria-disabled")).toBeNull();
  });

  it("jumps from the rail with the keyboard, the letter shown large", () => {
    render(<ContactsPanel />, { wrapper });
    const bubble = screen.getByTestId("letter-bubble");
    expect(bubble.getAttribute("aria-hidden")).toBe("true");
    expect(bubble.textContent).toBe("");
    const rail = screen.getByRole("toolbar", { name: "Alphabet index" });
    within(rail).getByRole("button", { name: "Jump to numbers and symbols" }).focus();
    fireEvent.keyDown(rail, { key: "End" });
    expect(document.activeElement?.textContent).toBe("Ö");
    fireEvent.click(document.activeElement!);
    expect(bubble.textContent).toBe("Ö");
  });

  it("filters by name, company and phone; says so when nothing matches", () => {
    render(<ContactsPanel />, { wrapper });
    const search = screen.getByRole("textbox", { name: "Search contacts…" });
    fireEvent.change(search, { target: { value: "acme" } });
    expect(listNames()).toEqual(["Bertil Berg"]);
    fireEvent.change(search, { target: { value: "70 12" } });
    expect(listNames()).toEqual(["Cecilia Carlsson"]);
    fireEvent.change(search, { target: { value: "nobody" } });
    expect(screen.getByText("No contacts found")).toBeTruthy();
    expect(screen.queryByRole("toolbar")).toBeNull();
    expect(screen.queryByText("Add your first contact")).toBeNull();
  });

  it("offers to add the first contact to an empty address book", () => {
    state.contacts = [];
    render(<ContactsPanel />, { wrapper });
    expect(screen.getByText("No contacts yet")).toBeTruthy();
    expect(screen.getByRole("button", { name: /Add your first contact/ })).toBeTruthy();
    expect(screen.queryByRole("toolbar")).toBeNull();
    expect(screen.queryAllByTestId("contact-mini-card")).toHaveLength(0);
  });

  it("shows a group's members only", () => {
    state.groups = [{ id: "g1", name: "Work", member_count: 2, created_at: "", updated_at: "" }];
    state.members = { members: [{ id: "c" }, { id: "a" }] };
    render(<ContactsPanel />, { wrapper });
    fireEvent.click(screen.getByText("Work"));
    expect(listNames()).toEqual(["Anna Andersson", "Cecilia Carlsson"]);
    state.members = { members: [] };
    fireEvent.click(screen.getByText("Work"));
    fireEvent.click(screen.getByText("Work"));
    expect(screen.getByText("No contacts in this group")).toBeTruthy();
  });

  it("shows cards from the list's top, the selected one in full (never cut off); a card selects", () => {
    render(<ContactsPanel />, { wrapper });
    const minis = screen.getAllByTestId("contact-mini-card");
    expect(minis[0].textContent).toContain("42@example.com");
    expect(screen.queryByTestId("contact-selected-card")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show Bertil Berg" }));
    const full = screen.getByTestId("contact-selected-card");
    expect(within(full).getByRole("heading", { name: "Bertil Berg" })).toBeTruthy();
    expect(within(full).getByLabelText("Edit contact")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Show Bertil Berg" })).toBeNull();
  });

  it("lists contacts without an address by name or phone, their card without a compose button", () => {
    state.contacts = [
      ...people,
      contact("p", "Plumber", { email: "", phones: [{ value: "+46 8 555", types: ["work"] }] }),
      contact("x", "", { email: "", phones: [{ value: "070-2", types: [] }] }),
    ];
    render(<ContactsPanel />, { wrapper });
    expect(listNames()).toEqual(["42@example.com", "070-2", "Anna Andersson", "Bertil Berg", "Cecilia Carlsson", "Plumber", "Örjan Ek"]);
    expect(screen.getByTestId("contacts-list").textContent).toContain("+46 8 555");
    fireEvent.click(screen.getByRole("button", { name: "Show Plumber" }));
    const full = screen.getByTestId("contact-selected-card");
    expect(within(full).getByTestId("contact-lead-phone").textContent).toContain("+46 8 555");
    expect(within(full).queryByLabelText("Compose email")).toBeNull();
    expect(within(full).getAllByRole("link").filter((a) => a.getAttribute("href") === "tel:+468555")).toHaveLength(1);
  });

  it("keeps the selection while a search hides it", () => {
    render(<ContactsPanel />, { wrapper });
    fireEvent.click(screen.getByRole("button", { name: "Show Anna Andersson" }));
    const search = screen.getByRole("textbox", { name: "Search contacts…" });
    fireEvent.change(search, { target: { value: "bertil" } });
    expect(screen.queryByTestId("contact-selected-card")).toBeNull();
    fireEvent.change(search, { target: { value: "" } });
    expect(within(screen.getByTestId("contact-selected-card")).getByRole("heading", { name: "Anna Andersson" })).toBeTruthy();
  });

  it("drops the selection when the selected contact is deleted", () => {
    render(<ContactsPanel />, { wrapper });
    fireEvent.click(screen.getByRole("button", { name: "Show Anna Andersson" }));
    fireEvent.click(screen.getByLabelText("Delete contact"));
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(deleteMutate).toHaveBeenCalledWith("a", expect.anything());
    expect(screen.queryByTestId("contact-selected-card")).toBeNull();
  });

  describe("on a phone", () => {
    beforeEach(() => {
      state.mobile = true;
    });

    it("shows the list, then a contact's card, then the list again", () => {
      render(<ContactsPanel />, { wrapper });
      expect(screen.queryAllByTestId("contact-mini-card")).toHaveLength(0);
      expect(screen.getByRole("toolbar", { name: "Alphabet index" })).toBeTruthy();
      fireEvent.click(within(screen.getByTestId("contacts-list")).getByText("Cecilia Carlsson"));
      expect(screen.queryByTestId("contacts-list")).toBeNull();
      expect(screen.getByTestId("contacts-detail-transition")).toBeTruthy();
      expect(screen.getByRole("heading", { name: "Cecilia Carlsson" })).toBeTruthy();
      fireEvent.click(screen.getByLabelText("Back to contacts"));
      expect(screen.getByTestId("contacts-list")).toBeTruthy();
    });

    it("goes back to the list when the open contact disappears (deleted in its address book)", () => {
      const { rerender } = render(<ContactsPanel />, { wrapper });
      fireEvent.click(within(screen.getByTestId("contacts-list")).getByText("Cecilia Carlsson"));
      expect(screen.getByTestId("contacts-detail-transition")).toBeTruthy();
      state.contacts = people.filter((c) => c.id !== "c");
      rerender(<ContactsPanel />);
      expect(screen.queryByTestId("contacts-detail-transition")).toBeNull();
      expect(listNames()).not.toContain("Cecilia Carlsson");
    });
  });
});

describe("ContactsPanel search", () => {
  it("clears the search with the × button and with Escape", () => {
    render(<ContactsPanel />, { wrapper });
    const search = screen.getByRole("textbox", { name: "Search contacts…" }) as HTMLInputElement;
    expect(screen.queryByRole("button", { name: "Clear search" })).toBeNull();
    fireEvent.change(search, { target: { value: "acme" } });
    expect(listNames()).toEqual(["Bertil Berg"]);
    fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(search.value).toBe("");
    expect(document.activeElement).toBe(search);
    expect(listNames()).toHaveLength(5);
    fireEvent.change(search, { target: { value: "anna" } });
    const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    act(() => {
      search.dispatchEvent(escape);
    });
    expect(escape.defaultPrevented).toBe(true);
    expect(search.value).toBe("");
    expect(screen.queryByRole("button", { name: "Clear search" })).toBeNull();
  });
});

describe("ContactsPanel sources", () => {
  const work: ContactBook = { id: 1, name: "Work", account: "Nextcloud", can_write: true, kind: "carddav" };
  const google: ContactBook = { id: 2, name: "Contacts", account: "me@example.com", can_write: false, kind: "google" };
  const linked = [
    contact("o", "Örjan Ek", { book_id: 1, source: "carddav" }),
    contact("b", "Bertil Berg", { company: "Acme", book_id: 2, source: "google" }),
    contact("a", "Anna Andersson"),
    contact("c", "Cecilia Carlsson", { book_id: 1, source: "carddav", company: "Acme" }),
  ];

  beforeEach(() => {
    state.contacts = linked;
    state.books = [work, google];
  });

  it("is hidden without address books", () => {
    state.books = [];
    state.contacts = people;
    render(<ContactsPanel />, { wrapper });
    expect(screen.queryByTestId("contacts-source-filter")).toBeNull();
    expect(screen.queryAllByTestId("contact-source-icon")).toHaveLength(0);
  });

  it("filters by Rave or a book, with the group and the search, and remembers the choice", () => {
    state.groups = [{ id: "g1", name: "Team", member_count: 3, created_at: "", updated_at: "" }];
    state.members = { members: [{ id: "a" }, { id: "c" }, { id: "o" }] };
    const { unmount } = render(<ContactsPanel />, { wrapper });
    const filter = screen.getByRole("group", { name: "Source" });
    expect(within(filter).getAllByRole("button").map((b) => b.textContent)).toEqual([
      "All",
      "Rave(1)",
      "Work · Nextcloud(2)",
      "Google · me@example.com(1)",
    ]);
    fireEvent.click(within(filter).getByRole("button", { name: /Rave/ }));
    expect(listNames()).toEqual(["Anna Andersson"]);
    fireEvent.click(within(filter).getByRole("button", { name: /Work · Nextcloud/ }));
    expect(listNames()).toEqual(["Cecilia Carlsson", "Örjan Ek"]);
    // With the group: its members in that book.
    fireEvent.click(screen.getByText("Team"));
    expect(listNames()).toEqual(["Cecilia Carlsson", "Örjan Ek"]);
    // With the search too.
    fireEvent.change(screen.getByRole("textbox", { name: "Search contacts…" }), { target: { value: "acme" } });
    expect(listNames()).toEqual(["Cecilia Carlsson"]);
    expect(localStorage.getItem("rave-contacts-source")).toBe("book:1");
    unmount();
    render(<ContactsPanel />, { wrapper });
    expect(listNames()).toEqual(["Cecilia Carlsson", "Örjan Ek"]);
    fireEvent.click(within(screen.getByRole("group", { name: "Source" })).getByRole("button", { name: "All" }));
    expect(listNames()).toHaveLength(4);
    expect(localStorage.getItem("rave-contacts-source")).toBeNull();
  });

  it("shows everyone when the remembered book is gone", () => {
    localStorage.setItem("rave-contacts-source", "book:99");
    render(<ContactsPanel />, { wrapper });
    expect(listNames()).toHaveLength(4);
  });

  it("uses a menu with more than four sources", () => {
    state.books = [
      work,
      google,
      { id: 3, name: "Family", account: "iCloud", can_write: true, kind: "carddav" },
      { id: 4, name: "Club", account: "Nextcloud", can_write: true, kind: "carddav" },
    ];
    render(<ContactsPanel />, { wrapper });
    const menu = screen.getByRole("combobox", { name: "Source" }) as HTMLSelectElement;
    expect(Array.from(menu.options).map((o) => o.textContent)).toEqual([
      "All",
      "Rave (1)",
      "Work · Nextcloud (2)",
      "Google · me@example.com (1)",
      "Family · iCloud (0)",
      "Club · Nextcloud (0)",
    ]);
    fireEvent.change(menu, { target: { value: "book:2" } });
    expect(listNames()).toEqual(["Bertil Berg"]);
    fireEvent.change(menu, { target: { value: "rave" } });
    expect(listNames()).toEqual(["Anna Andersson"]);
  });

  it("marks where each contact is kept, in the list and on the cards", () => {
    render(<ContactsPanel />, { wrapper });
    const list = screen.getByTestId("contacts-list");
    const row = (name: string) => within(list).getByText(name).closest("button")!;
    expect(row("Anna Andersson").querySelector("[data-testid='contact-source-icon']")).toBeNull();
    const g = within(row("Bertil Berg")).getByRole("img", { name: "From Google (me@example.com) · read-only" });
    expect(g.getAttribute("title")).toBe("From Google (me@example.com) · read-only");
    expect(g.querySelector("svg[data-icon='google']")).toBeTruthy();
    const book = within(row("Örjan Ek")).getByRole("img", { name: "From address book Work (Nextcloud)" });
    expect(book.querySelector("svg")!.getAttribute("class")).toContain("lucide-book-user");
    const mini = screen.getByRole("button", { name: "Show Bertil Berg" });
    expect(within(mini).getByTestId("contact-source-icon").getAttribute("data-kind")).toBe("google");
    expect(within(screen.getByRole("button", { name: "Show Anna Andersson" })).queryByTestId("contact-source-icon")).toBeNull();
    // The full card: the book under the name; a read-only one says so.
    fireEvent.click(mini);
    const full = screen.getByTestId("contact-selected-card");
    expect(within(full).getByTestId("contact-source").textContent).toBe("Google · me@example.com");
    expect(within(full).getByTestId("contact-source-readonly").textContent).toBe("read-only");
  });
});

describe("ContactMasonry", () => {
  const many = Array.from({ length: 12 }, (_, i) => contact(`m${i}`, `Person ${String(i).padStart(2, "0")}`));
  const props = {
    contacts: many,
    onDelete: vi.fn(),
    isDeleting: false,
    groups: [],
    animationMode: "off" as const,
  };
  const shownNames = () => screen.getAllByTestId("contact-mini-card").map((c) => c.querySelector("span.truncate")!.textContent);

  it("starts at the given index", () => {
    const onSelect = vi.fn();
    render(<ContactMasonry {...props} start={3} selectedId={null} onSelect={onSelect} />, { wrapper });
    const names = shownNames();
    expect(names[0]).toBe("Person 03");
    expect(names).not.toContain("Person 02");
    fireEvent.click(screen.getByRole("button", { name: "Show Person 04" }));
    expect(onSelect).toHaveBeenCalledWith(many[4]);
  });

  it("shows the selected contact as the full card", () => {
    render(<ContactMasonry {...props} start={3} selectedId="m4" onSelect={vi.fn()} />, { wrapper });
    expect(shownNames()[0]).toBe("Person 03");
    const full = screen.getByTestId("contact-selected-card");
    expect(within(full).getByRole("heading", { name: "Person 04" })).toBeTruthy();
    expect(within(full).getByLabelText("Edit contact")).toBeTruthy();
  });

  it("follows a new start once the list rests", () => {
    vi.useFakeTimers();
    try {
      const { rerender } = render(<ContactMasonry {...props} start={0} selectedId={null} onSelect={vi.fn()} />, { wrapper });
      expect(shownNames()[0]).toBe("Person 00");
      rerender(<ContactMasonry {...props} start={5} selectedId={null} onSelect={vi.fn()} />);
      expect(shownNames()[0]).toBe("Person 00");
      act(() => {
        vi.advanceTimersByTime(150);
      });
      expect(shownNames()[0]).toBe("Person 05");
    } finally {
      vi.useRealTimers();
    }
  });
});
