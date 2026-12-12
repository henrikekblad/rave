import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import type { ChatSuggestionsView, Contact, DuplicateGroup, DuplicatesView as View, MergeFields } from "@/types/contact";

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

function fields(extra: Partial<MergeFields> = {}): MergeFields {
  return { name: "", emails: [], phones: [], company: "", birthday: "", notes: "", addresses: [], photo_from: "", ...extra };
}

function group(members: Contact[], extra: Partial<DuplicateGroup> = {}): DuplicateGroup {
  return {
    members,
    score: 100,
    likely: true,
    reasons: ["same_email", "same_name"],
    token: members.map((m) => m.id).join("-"),
    mergeable: true,
    defaults: fields({ name: members[0].name, emails: members.filter((m) => m.email).map((m) => ({ value: m.email, types: [] })) }),
    conflicts: [],
    ...extra,
  };
}

const state = vi.hoisted(() => ({ view: null as unknown as View, merges: [] as unknown[], chat: null as unknown as ChatSuggestionsView }));
const api = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn<(path: string, body: unknown) => Promise<unknown>>(async () => ({})),
  apiDelete: vi.fn<(path: string, body?: unknown) => Promise<unknown>>(async () => ({})),
  apiPut: vi.fn(async () => ({})),
}));
vi.mock("@/lib/api", () => api);
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));

import { DuplicatesView, bulkGroups } from "../DuplicatesView";
import { mergedFields } from "../MergeDialog";

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

const anna = [contact("a", "Anna Berg"), contact("b", "Berg, Anna", { email: "", emails: [{ value: "a@example.com", types: [] }] })];
const bo = [contact("x", "Bo Ek", { company: "Example AB" }), contact("y", "Bo Ek", { company: "Other AB" })];
const cecilia = [contact("c1", "Cecilia Holm"), contact("c2", "Cecilia Holm")];
const card = [contact("d1", "Dan Lind", { book_id: 3, source: "carddav" }), contact("d2", "Dan Lind", { book_id: 3, source: "carddav" })];
// A card in Google's book and a contact of Rave's own with another address.
const gunnar = [
  contact("g1", "Gunnar Sund", { book_id: 4, source: "carddav", phones: [{ value: "+46 70 000 00 01", types: [] }] }),
  contact("g2", "Gunnar Sund", { email: "gunnar@work.example.org", phones: [{ value: "+46 70 000 00 02", types: [] }] }),
];

beforeEach(() => {
  vi.clearAllMocks();
  state.view = {
    groups: [
      group(anna),
      group(bo, { conflicts: ["company"] }),
      group(card, { mergeable: false, blocked: "same_book" }),
      group(cecilia, { likely: false, score: 50, reasons: ["same_name"] }),
      group(gunnar, {
        likely: false,
        score: 50,
        reasons: ["same_name"],
        into_card: true,
        defaults: fields({
          name: "Gunnar Sund",
          emails: [{ value: "g1@example.com", types: [] }, { value: "gunnar@work.example.org", types: [] }],
          phones: [{ value: "+46 70 000 00 01", types: [] }, { value: "+46 70 000 00 02", types: [] }],
        }),
      }),
    ],
    dismissed: [{ members: [contact("e1", "Eva Nord"), contact("e2", "Erik Nord")], created_at: 1 }],
    phone_country: { chosen: null, guessed: "46" },
  };
  state.chat = { available: true, suggestions: [], dismissed: [], links: [] };
  state.merges = [
    { id: 7, created_at: 1, batch: null, state: "done", survivor: { id: "f1", name: "Filip Vik", email: "" }, removed: [{ id: "f2", name: "Vik, Filip", email: "" }], can_undo: true },
  ];
  api.apiGet.mockImplementation(async (path: string) => {
    if (path === "/contacts/duplicates") return state.view;
    if (path === "/contacts/merges") return { merges: state.merges };
    if (path === "/contacts/chat-suggestions") return state.chat;
    if (path === "/contacts/books") return { books: [{ id: 3, name: "Nextcloud", account: "Cloud", can_write: true }, { id: 4, name: "Google", account: "Google", can_write: true }] };
    return {};
  });
});

describe("DuplicatesView", () => {
  it("lists likely groups with their reasons, possible ones folded away", async () => {
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    expect(await screen.findByText("Likely (3)")).toBeTruthy();
    const groups = screen.getAllByTestId("duplicate-group");
    expect(groups).toHaveLength(3);
    expect(within(groups[0]).getByText("Same address")).toBeTruthy();
    expect(within(groups[0]).getByText("Same name")).toBeTruthy();
    // Two contacts of one address book: not merged in Rave yet (said why), only Not duplicates.
    expect(within(groups[2]).getByText(/Both are in the same address book/)).toBeTruthy();
    expect(within(groups[2]).queryByText("Review and merge")).toBeNull();
    expect(within(groups[2]).queryByRole("checkbox")).toBeNull();
    // Possible: folded until opened.
    expect(screen.queryByText("Cecilia Holm")).toBeNull();
    fireEvent.click(screen.getByText("Possible (2)"));
    expect(screen.getAllByText("Cecilia Holm")).toHaveLength(2);
    // A card and a contact of Rave's own: folded into the card.
    const all = screen.getAllByTestId("duplicate-group");
    expect(within(all[4]).getByText(/Merged into the contact in Google/)).toBeTruthy();
    expect(within(all[4]).getByText("Review and merge")).toBeTruthy();
  });

  it("merges all likely groups without a choice to make, after a confirmation", async () => {
    expect(bulkGroups(state.view.groups).map((g) => g.token)).toEqual(["a-b"]);
    api.apiPost.mockResolvedValueOnce({ batch: "run", results: [{ members: ["a", "b"], id: 1 }] });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    fireEvent.click(await screen.findByText("Merge all likely (1)"));
    expect(screen.getByText("Merge 1 likely duplicate?")).toBeTruthy();
    fireEvent.click(within(screen.getByRole("alertdialog")).getByText("Merge"));
    await waitFor(() => expect(api.apiPost).toHaveBeenCalledWith("/contacts/merge/all", { groups: [{ members: ["a", "b"], token: "a-b" }], chosen: false }));
  });

  it("merges the groups selected, possible ones too, after a confirmation", async () => {
    api.apiPost.mockResolvedValueOnce({ batch: "run", results: [{ members: ["c1", "c2"], id: 4 }, { members: ["g1", "g2"], id: 5 }] });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    fireEvent.click(await screen.findByText("Possible (2)"));
    // Select all in Possible, then one of the likely ones by its checkbox.
    const possible = screen.getByText("Possible (2)").closest("section")!;
    fireEvent.click(within(possible).getByText("Select all"));
    fireEvent.click(screen.getByLabelText("Select Bo Ek + Bo Ek"));
    expect(screen.getByText("Merge selected (3)")).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Select Bo Ek + Bo Ek"));
    fireEvent.click(screen.getByText("Merge selected (2)"));
    const confirm = screen.getByRole("alertdialog");
    expect(within(confirm).getByText("Merge 2 selected groups?")).toBeTruthy();
    expect(within(confirm).getByText("Gunnar Sund + Gunnar Sund")).toBeTruthy();
    fireEvent.click(within(confirm).getByText("Merge"));
    await waitFor(() =>
      expect(api.apiPost).toHaveBeenCalledWith("/contacts/merge/all", {
        groups: [
          { members: ["c1", "c2"], token: "c1-c2" },
          { members: ["g1", "g2"], token: "g1-g2" },
        ],
        chosen: true,
      }),
    );
    // Done: nothing selected any more.
    await waitFor(() => expect(screen.queryByText(/Merge selected/)).toBeNull());
  });

  it("folds a contact of Rave's own into a card: the card's entries kept, the others' in Rave only", async () => {
    api.apiPost.mockResolvedValueOnce({ id: 9, survivor: gunnar[0], removed: ["g2"] });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    fireEvent.click(await screen.findByText("Possible (2)"));
    const groups = screen.getAllByTestId("duplicate-group");
    fireEvent.click(within(groups[4]).getByText("Review and merge"));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).queryByLabelText("Keep")).toBeNull();
    expect(await within(dialog).findByText("Gunnar Sund in Google")).toBeTruthy();
    expect((within(dialog).getByRole("checkbox", { name: "g1@example.com" }) as HTMLInputElement).disabled).toBe(true);
    const theirs = within(dialog).getByRole("checkbox", { name: /gunnar@work.example.org/ }) as HTMLInputElement;
    expect(theirs.disabled).toBe(false);
    fireEvent.click(within(dialog).getByRole("checkbox", { name: /\+46 70 000 00 02/ }));
    fireEvent.click(within(dialog).getByText("Merge"));
    await waitFor(() => expect(api.apiPost).toHaveBeenCalledWith("/contacts/merge", expect.objectContaining({ members: ["g1", "g2"], survivor: "g1" })));
    const body = api.apiPost.mock.calls.find((c) => c[0] === "/contacts/merge")![1] as { fields: MergeFields };
    expect(body.fields.emails.map((e) => e.value)).toEqual(["g1@example.com", "gunnar@work.example.org"]);
    expect(body.fields.phones.map((e) => e.value)).toEqual(["+46 70 000 00 01"]);
  });

  it("remembers Not duplicates and undoes it", async () => {
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    const groups = await screen.findAllByTestId("duplicate-group");
    fireEvent.click(within(groups[0]).getByText("Not duplicates"));
    await waitFor(() => expect(api.apiPost).toHaveBeenCalledWith("/contacts/duplicates/dismiss", { members: ["a", "b"] }));
    fireEvent.click(screen.getByText("Not duplicates (1)"));
    expect(screen.getByText("Eva Nord · Erik Nord")).toBeTruthy();
    fireEvent.click(screen.getAllByText("Undo")[0]);
    await waitFor(() => expect(api.apiDelete).toHaveBeenCalledWith("/contacts/duplicates/dismiss", { members: ["e1", "e2"] }));
  });

  it("reviews a group and merges the fields chosen", async () => {
    api.apiPost.mockResolvedValueOnce({ id: 3, survivor: anna[0], removed: ["b"] });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    const groups = await screen.findAllByTestId("duplicate-group");
    fireEvent.click(within(groups[0]).getByText("Review and merge"));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("Will be deleted: Berg, Anna")).toBeTruthy();
    // Two names to choose from; the suggested one chosen.
    const straight = within(dialog).getByLabelText("Anna Berg") as HTMLInputElement;
    expect(straight.checked).toBeTruthy();
    fireEvent.click(within(dialog).getByLabelText("Berg, Anna"));
    // Keep the other one.
    fireEvent.change(within(dialog).getByLabelText("Keep"), { target: { value: "b" } });
    fireEvent.click(within(dialog).getByText("Merge"));
    await waitFor(() => expect(api.apiPost).toHaveBeenCalledWith("/contacts/merge", expect.objectContaining({ members: ["a", "b"], survivor: "b", token: "a-b" })));
    const body = api.apiPost.mock.calls.find((c) => c[0] === "/contacts/merge")![1] as { fields: MergeFields };
    expect(body.fields.name).toBe("Berg, Anna");
    expect(body.fields.emails.map((e) => e.value)).toEqual(["a@example.com"]);
  });

  it("goes on to the next group after a merge, shows where it is, and skips or stops", async () => {
    api.apiPost.mockResolvedValueOnce({ id: 3, survivor: anna[0], removed: ["b"] });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    const groups = await screen.findAllByTestId("duplicate-group");
    fireEvent.click(within(groups[0]).getByText("Review and merge"));
    let dialog = screen.getByRole("dialog");
    const total = Number(within(dialog).getByText(/^1 of \d+$/).textContent!.split(" of ")[1]);
    expect(total).toBeGreaterThan(2);
    fireEvent.click(within(dialog).getByText("Merge"));
    // The next group opens, saying so.
    await screen.findByText(`Next duplicate (2 of ${total})`);
    dialog = screen.getByRole("dialog");
    expect(within(dialog).queryByText("Cancel")).toBeNull();
    fireEvent.click(within(dialog).getByText("Skip"));
    await screen.findByText(`Next duplicate (3 of ${total})`);
    // Only one merge was made: Skip changes nothing.
    expect(api.apiPost.mock.calls.filter((c) => c[0] === "/contacts/merge")).toHaveLength(1);
    fireEvent.click(within(screen.getByRole("dialog")).getByText("Done"));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("undoes a recent merge, and asks when the contact changed since", async () => {
    api.apiPost.mockImplementation(async (path: string, body: unknown) => {
      if (path === "/contacts/merges/7/undo" && !(body as { mode?: string }).mode) {
        const { ApiRequestError } = await import("@/lib/apiErrors");
        throw new ApiRequestError({ code: "CONTACT_MERGE_CHANGED", message: "changed" }, 409);
      }
      return { survivor: null, restored: ["f2"] };
    });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    fireEvent.click(await screen.findByText("Recent merges (1)"));
    const row = screen.getByTestId("contact-merge");
    expect(within(row).getByText("Vik, Filip merged into Filip Vik")).toBeTruthy();
    fireEvent.click(within(row).getByText("Undo"));
    expect(await screen.findByText("Filip Vik was changed after the merge.")).toBeTruthy();
    fireEvent.click(screen.getByText("Keep the changes"));
    await waitFor(() => expect(api.apiPost).toHaveBeenCalledWith("/contacts/merges/7/undo", { mode: "keep" }));
  });
});

describe("DuplicatesView with chat people", () => {
  it("shows people in chats who look like a contact, also without duplicates", async () => {
    state.view = { ...state.view, groups: [], dismissed: [] };
    state.chat = {
      available: true,
      suggestions: [
        { person: { user_id: "@slack_t1-u1:chat.example.com", name: "Sara Holm", network: "slack" }, contact: { id: "s", name: "Sara Holm", email: "" }, score: 50, certain: false, reasons: ["same_name"] },
      ],
      dismissed: [],
      links: [],
    };
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    expect(await screen.findByText("People in chats who look like a contact (1)")).toBeTruthy();
    expect(screen.queryByText("No duplicates found.")).toBeNull();
  });
});

describe("DuplicatesView: a chat person matching duplicate contacts", () => {
  it("shows one hint to merge them first instead of each as a suggestion, after the duplicates", async () => {
    state.view = { ...state.view, groups: [group(cecilia, { likely: true }), group(anna)], dismissed: [] };
    api.apiPost.mockResolvedValueOnce({ id: 4, survivor: cecilia[0], removed: [cecilia[1].id] });
    const person = { user_id: "@slack_t1-u2:chat.example.com", name: "Cecilia Holm", network: "slack" };
    state.chat = {
      available: true,
      suggestions: [
        { person, contact: { id: "c1", name: "Cecilia Holm", email: "c1@example.com" }, score: 50, certain: false, reasons: ["same_name"] },
        { person, contact: { id: "c2", name: "Cecilia Holm", email: "c2@example.com" }, score: 50, certain: false, reasons: ["same_name"] },
      ],
      dismissed: [],
      links: [],
    };
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    const hint = await screen.findByTestId("chat-suggestion-duplicates");
    expect(within(hint).getByText("These contacts look like duplicates: merge them first, then link the one left.")).toBeTruthy();
    const suggestion = screen.getByTestId("chat-suggestion");
    expect(within(suggestion).queryByText("Link")).toBeNull();
    // The duplicates come first in the view.
    const dupGroup = screen.getAllByTestId("duplicate-group")[0];
    expect(dupGroup.compareDocumentPosition(suggestion) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // Review and merge from the hint opens the merge dialog for that group.
    fireEvent.click(within(hint).getByText("Review and merge"));
    const dialog = screen.getByRole("dialog");
    // Opened from the hint: that group only, no walk through the others.
    expect(within(dialog).queryByText("Skip")).toBeNull();
    expect(within(dialog).queryByText(/of \d+/)).toBeNull();
    fireEvent.click(within(dialog).getByText("Merge"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});

describe("DuplicatesView: contacts of different address books", () => {
  // Ida in Nextcloud (book 3) and in Google (book 4): linked, not merged.
  const ida = [
    contact("i1", "Ida Berg", { book_id: 3, source: "carddav", phones: [{ value: "+46 70 000 00 03", types: [] }] }),
    contact("i2", "Ida B", { email: "ida@example.org", book_id: 4, source: "carddav", phones: [{ value: "070-000 00 03", types: [] }] }),
  ];
  beforeEach(() => {
    state.view = { ...state.view, groups: [group(ida, { mergeable: false, linkable: true, blocked: "books", conflicts: ["name"] })] };
    state.merges = [
      { id: 8, created_at: 1, batch: null, kind: "link", state: "done", survivor: { id: "i1", name: "Ida Berg", email: "" }, removed: [{ id: "i2", name: "Ida B", email: "" }], can_undo: true },
    ];
  });

  it("offers to link them as one person, and links with the contact chosen to show it as", async () => {
    api.apiPost.mockResolvedValueOnce({ id: 11, person: "p1", primary: ida[1], members: ["i1", "i2"] });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    const [g] = await screen.findAllByTestId("duplicate-group");
    expect(within(g).getByText(/In different address books: linked as one person in Rave/)).toBeTruthy();
    expect(within(g).queryByText(/comes in a later version/)).toBeNull();
    expect(within(g).getByRole("checkbox")).toBeTruthy();
    fireEvent.click(within(g).getByText("Review and link"));
    const dialog = screen.getByRole("dialog", { name: "Link as one person" });
    expect(within(dialog).queryByText("Will be deleted", { exact: false })).toBeNull();
    expect(await within(dialog).findByText(/Nextcloud · Cloud, Google · Google/)).toBeTruthy();
    fireEvent.click(within(dialog).getAllByRole("radio")[1]);
    fireEvent.click(within(dialog).getByRole("button", { name: "Link" }));
    await waitFor(() => expect(api.apiPost).toHaveBeenCalledWith("/contacts/link", { members: ["i1", "i2"], primary: "i2", token: "i1-i2" }));
    expect(api.apiPost.mock.calls.some((c) => c[0] === "/contacts/merge")).toBe(false);
    const { toast } = await import("sonner");
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith("Linked as one person: Ida B", expect.anything()));
  });

  it("links them in Merge all likely, said so in the confirmation", async () => {
    expect(bulkGroups(state.view.groups).map((g) => g.token)).toEqual(["i1-i2"]);
    api.apiPost.mockResolvedValueOnce({ batch: "run", results: [{ members: ["i1", "i2"], id: 12, linked: true }] });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    fireEvent.click(await screen.findByText("Merge all likely (1)"));
    const confirm = screen.getByRole("alertdialog");
    expect(within(confirm).getByText("(linked)")).toBeTruthy();
    expect(within(confirm).getByText(/linked as one person instead of merged/)).toBeTruthy();
    fireEvent.click(within(confirm).getByText("Merge"));
    await waitFor(() => expect(api.apiPost).toHaveBeenCalledWith("/contacts/merge/all", { groups: [{ members: ["i1", "i2"], token: "i1-i2" }], chosen: false }));
    const { toast } = await import("sonner");
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith("Linked 1 group", expect.anything()));
  });

  it("lists a link under Recent merges with its own Undo", async () => {
    api.apiPost.mockResolvedValueOnce({ survivor: ida[0], restored: ["i2"] });
    render(<DuplicatesView onBack={() => {}} />, { wrapper });
    fireEvent.click(await screen.findByText("Recent merges (1)"));
    const row = screen.getByTestId("contact-merge");
    expect(within(row).getByText("Ida B linked with Ida Berg")).toBeTruthy();
    fireEvent.click(within(row).getByText("Undo"));
    await waitFor(() => expect(api.apiPost).toHaveBeenCalledWith("/contacts/merges/8/undo", {}));
  });
});

describe("mergedFields", () => {
  it("keeps the entries ticked, the main address first", () => {
    const g = group(anna, {
      defaults: fields({
        name: "Anna Berg",
        emails: [{ value: "a@example.com", types: [] }, { value: "anna@example.org", types: ["work"] }],
        phones: [{ value: "070-000 00 01", types: [] }, { value: "08-1", types: [] }],
        addresses: [{ street: "Storgatan 1", city: "Lund", region: "", postal_code: "", country: "", types: [] }],
      }),
    });
    const f = mergedFields(g, {
      name: "Anna Berg",
      company: "",
      birthday: "",
      notes: "",
      photo: "",
      main: "anna@example.org",
      emails: new Set(["a@example.com", "anna@example.org"]),
      phones: new Set(["08-1"]),
      addresses: new Set<number>(),
    });
    expect(f.emails.map((e) => e.value)).toEqual(["anna@example.org", "a@example.com"]);
    expect(f.phones.map((p) => p.value)).toEqual(["08-1"]);
    expect(f.addresses).toEqual([]);
  });
});
