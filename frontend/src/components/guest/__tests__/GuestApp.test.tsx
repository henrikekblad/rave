import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { ApiRequestError } from "@/lib/apiErrors";
import { useUiStore } from "@/stores/useUiStore";
import { fakeViewport, resetViewport } from "@/test/viewport";
import { GuestApp } from "../GuestApp";

const api = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn(), put: vi.fn(), del: vi.fn(), accounts: vi.fn() }));
vi.mock("@/lib/api", () => ({
  apiGet: api.get,
  apiPost: api.post,
  apiPut: api.put,
  apiPatch: vi.fn(),
  apiDelete: api.del,
  apiLinkUrl: (p: string) => `/api${p}`,
  fetchAccounts: api.accounts,
}));

let client: QueryClient;

function wrap(ui: ReactNode) {
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return renderWithIntl(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

const guest = { id: "g1", email: "books@example.net", imapHost: "", smtpHost: "", external: true };
const folder = { id: 5, name: "Receipts", kind: "folder", file_type: "folder", size: 0, mime: "", modified_at: 1_700_000_000 };
const a = { id: 6, name: "january.pdf", kind: "file", file_type: "pdf", size: 1200, mime: "application/pdf", modified_at: 1_700_000_000 };
const b = { id: 7, name: "february.pdf", kind: "file", file_type: "pdf", size: 1300, mime: "application/pdf", modified_at: 1_700_500_000 };

const report = { id: 9, name: "report.pdf", kind: "file", file_type: "pdf", size: 900, mime: "application/pdf", modified_at: 1_700_000_000 };
const folderShare = { id: "s1", owner: "alice@example.com", created_at: 1, item: folder };
const fileShare = { id: "s2", owner: "alice@example.com", created_at: 2, item: report };

/** Signed in, with these shares (by default a folder and a file, so the page starts at *Shared with you*). */
function signedIn(shares: object[] = [folderShare, fileShare]) {
  api.accounts.mockResolvedValue({ accounts: [guest] });
  api.get.mockImplementation((path: string) => {
    if (path === "/external/me") return Promise.resolve({ email: guest.email, name: "Bea Books", shared_by: ["alice@example.com"], last_login_at: 1_700_600_000, previous_login_at: 1_700_400_000 });
    if (path === "/health") return Promise.resolve({ status: "ok", capabilities: [] });
    if (path === "/files/shared-with-me") return Promise.resolve({ items: shares });
    if (path.startsWith("/files/shared-with-me/s1/items?"))
      return Promise.resolve({ path: [{ id: 5, name: "Receipts" }], items: [a, b].map((x) => ({ ...x, etag: `e${x.id}`, created_at: 1 })), total: 2, fields: true });
    if (path.startsWith("/files/shared-with-me/s1/marks")) return Promise.resolve({ allowed_tags: [{ id: "t1", name: "Booked", color: "#00aa00" }], tags: { "6": ["t1"] }, new: [7], seen: [], since: 1_700_400_000 });
    if (path === "/files/shared-with-me/s1/new") return Promise.resolve({ since: 1_700_400_000, items: [b] });
    if (path === "/files/shared-with-me/s1/filters") return Promise.resolve({ fields: true, correspondents: [], types: [], tags: [] });
    if (path.startsWith("/files/shared-with-me/s1/search?"))
      return Promise.resolve({ items: [{ ...a, etag: "e6", created_at: 1, path: "Receipts", snippet: "paid in january", snippet_highlights: [[0, 4]] }], total: 1, fields: true });
    if (path.startsWith("/files/shared-with-me/s1/zip?")) return Promise.resolve({ files: 2, bytes: 2500, name: "Receipts.zip" });
    if (path === "/files/shared-with-me/s1/details?file=6")
      return Promise.resolve({
        item: { ...a, etag: "e6", created_at: 1, document: { correspondent: "Example Supplies" } },
        fields_shown: true,
        fields: [{ name: "Amount", kind: "monetary", value: "12.50", currency: "EUR" }],
        versions: 2,
        version_at: 1_700_000_000,
      });
    if (path === "/files/shared-with-me/s1/details?file=5") return Promise.resolve({ item: { ...folder, etag: "e5", created_at: 1 }, fields_shown: true, fields: [], versions: 0, version_at: null });
    if (path === "/files/shared-with-me/s1/payment?file=6")
      return Promise.resolve({
        file_id: 6,
        items: [{ role: "amount", value: "12.50", copy: "12.50", kind: null, currency: "EUR", bic: null, source: "qr", saved: false, other: null }],
        strong: true,
      });
    if (path === "/files/shared-with-me/s1/text?file=6") return Promise.resolve({ state: "ready", text: "paid in january", truncated: false, total_bytes: 15, version_id: 1, version_created_at: 1_700_000_000, reading_again: false });
    if (path === "/external/sessions") return Promise.resolve({ sessions: [{ id: "x1", user_agent: "Mozilla/5.0 (X11; Linux x86_64) Firefox/140.0", created_at: 1_700_000_000, last_active: 1_700_600_000, current: true }, { id: "x2", user_agent: "", created_at: 1_699_000_000, last_active: 1_699_500_000, current: false }] });
    return Promise.reject(new Error(`unexpected ${path}`));
  });
}

/** Every API path asked for: only the share's own routes, the account's and the server's health, never the owner's Files. */
function onlyGuestRoutes() {
  for (const [path] of api.get.mock.calls) expect(String(path)).toMatch(/^\/(files\/shared-with-me|external\/|health$)/);
}

const row = (name: string) => screen.getAllByTestId("file-row").find((r) => within(r).getByTestId("file-name").textContent === name)!;

describe("The page of people outside Rave", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    window.history.replaceState(null, "", "/guest");
    act(() => useUiStore.setState({ filesShowDetails: false, filesPreviewPane: false }));
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    resetViewport();
  });

  it("shows the Files details, read only: document fields, the text, versions and the allowed tags", async () => {
    fakeViewport(1280, 800);
    signedIn();
    api.put.mockResolvedValue({ ok: true });
    window.history.replaceState(null, "", "/guest?share=s1");
    wrap(<GuestApp />);
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(2));
    fireEvent.click(screen.getByTestId("files-details-toggle"));
    // Nothing selected: the folder open.
    const pane = await screen.findByTestId("files-details-pane");
    await within(pane).findByRole("heading", { name: "Receipts" });
    expect(within(pane).getByText(/alice@example.com/)).toBeDefined();
    fireEvent.click(within(row("january.pdf")).getByRole("checkbox"));
    await within(pane).findByRole("heading", { name: "january.pdf" });
    const details = within(pane).getByTestId("file-details");
    expect(within(details).getByText("Example Supplies")).toBeDefined();
    expect(within(details).getByText("12.50 EUR")).toBeDefined();
    expect(within(details).getByTestId("guest-details-versions").textContent).toContain("2 versions");
    // Nothing to change but the tags the share allows.
    expect(within(details).queryByRole("textbox")).toBeNull();
    expect(within(details).queryByTestId("file-read-again")).toBeNull();
    expect(within(details).queryByTestId("file-review-done")).toBeNull();
    fireEvent.click(within(details).getByRole("button", { name: /Remove Booked|Booked/ }));
    await waitFor(() => expect(api.del).toHaveBeenCalledWith("/files/shared-with-me/s1/tags/t1?file=6"));
    // The text the owner's search read, from the share's own route.
    fireEvent.click(within(details).getByTestId("file-text-toggle"));
    expect((await within(details).findByTestId("file-text-body")).textContent).toBe("paid in january");
    // The payment details found in it, from the share's own route: copy only.
    expect((await within(details).findByTestId("file-payment-amount-value")).textContent).toBe("12.50 EUR");
    expect(within(details).getByTestId("file-payment-amount-copy")).toBeDefined();
    expect(within(details).queryByTestId("file-payment-save")).toBeNull();
    // The previous and next file, as in Files.
    expect(within(details).getByTestId("file-details-position").textContent).toBe("1 / 2");
    onlyGuestRoutes();
  });

  it("shows no payment details, nor asks for them, when the share hides document fields", async () => {
    fakeViewport(1280, 800);
    signedIn();
    const shown = api.get.getMockImplementation()!;
    api.get.mockImplementation((path: string) =>
      path === "/files/shared-with-me/s1/details?file=6"
        ? Promise.resolve({ item: { ...a, etag: "e6", created_at: 1 }, fields_shown: false, fields: [], versions: 1, version_at: null })
        : shown(path),
    );
    window.history.replaceState(null, "", "/guest?share=s1");
    wrap(<GuestApp />);
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(2));
    fireEvent.click(screen.getByTestId("files-details-toggle"));
    const pane = await screen.findByTestId("files-details-pane");
    fireEvent.click(within(row("january.pdf")).getByRole("checkbox"));
    await within(pane).findByRole("heading", { name: "january.pdf" });
    await within(pane).findByTestId("guest-details-versions");
    expect(within(pane).queryByTestId("file-payment")).toBeNull();
    expect(api.get.mock.calls.some(([p]) => String(p).includes("/payment"))).toBe(false);
  });

  it("shows the Files preview pane beside the list, and a file shown there is seen", async () => {
    fakeViewport(1400, 900);
    signedIn();
    api.post.mockResolvedValue({ ok: true });
    window.history.replaceState(null, "", "/guest?share=s1");
    wrap(<GuestApp />);
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(2));
    fireEvent.click(screen.getByTestId("files-preview-pane-toggle"));
    const pane = await screen.findByTestId("files-preview-pane");
    // The pane turns the details on too, as in Files; beside the shared folder's details the pane still says what to do.
    expect(screen.getByTestId("files-details-pane")).toBeDefined();
    expect(within(pane).getByTestId("files-preview-pane-empty")).toBeDefined();
    expect(within(pane).queryByTestId("attachment-preview-embedded")).toBeNull();
    fireEvent.click(within(row("february.pdf")).getByRole("checkbox"));
    await waitFor(() => expect(within(pane).getByTestId("attachment-preview-embedded")).toBeDefined());
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/files/shared-with-me/s1/seen", { file_ids: [7], seen: true }));
    onlyGuestRoutes();
  });

  it("has working header buttons in the grid: sort, list, grid, preview pane and details", async () => {
    fakeViewport(1538, 830);
    signedIn();
    localStorage.setItem("rav-guest-view:books@example.net", JSON.stringify({ view: "grid", sort: "name", order: "asc" }));
    window.history.replaceState(null, "", "/guest?share=s1");
    wrap(<GuestApp />);
    await waitFor(() => expect(screen.getAllByTestId("file-tile")).toHaveLength(2));
    const header = screen.getByTestId("guest-share").querySelector("header")!;
    for (const id of ["files-sort", "guest-view-list", "guest-view-grid", "files-preview-pane-toggle", "files-details-toggle"]) {
      const b = within(header).getByTestId(id);
      expect((b as HTMLButtonElement).disabled, id).toBe(false);
    }
    // Sort opens its menu.
    fireEvent.pointerDown(within(header).getByTestId("files-sort"), { button: 0, pointerType: "mouse" });
    fireEvent.click(await screen.findByRole("menuitemradio", { name: "Size" }));
    await waitFor(() => expect(api.get).toHaveBeenCalledWith("/files/shared-with-me/s1/items?sort=size", expect.anything()));
    // List and back to the grid.
    fireEvent.click(within(header).getByTestId("guest-view-list"));
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(2));
    expect(within(header).getByTestId("guest-view-list").getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(within(header).getByTestId("guest-view-grid"));
    await waitFor(() => expect(screen.getAllByTestId("file-tile")).toHaveLength(2));
    // The details of the folder open, then off.
    fireEvent.click(within(header).getByTestId("files-details-toggle"));
    await within(await screen.findByTestId("files-details-pane")).findByRole("heading", { name: "Receipts" });
    fireEvent.click(within(header).getByTestId("files-details-toggle"));
    await waitFor(() => expect(screen.queryByTestId("files-details-pane")).toBeNull());
    // The preview pane, on and off.
    fireEvent.click(within(header).getByTestId("files-preview-pane-toggle"));
    expect(await screen.findByTestId("files-preview-pane")).toBeDefined();
    fireEvent.click(within(header).getByTestId("files-preview-pane-toggle"));
    await waitFor(() => expect(screen.queryByTestId("files-preview-pane")).toBeNull());
  });

  it("shows thumbnails in the list from the share", async () => {
    signedIn();
    const fetchMock = vi.fn(() => Promise.resolve(new Response(new Blob(["x"], { type: "image/png" }), { status: 200, headers: { "content-type": "image/png" } })));
    vi.stubGlobal("fetch", fetchMock);
    window.history.replaceState(null, "", "/guest?share=s1");
    wrap(<GuestApp />);
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(2));
    await waitFor(() => expect(screen.getAllByTestId("file-row-thumb")).toHaveLength(2));
    const asked = fetchMock.mock.calls.map((c) => String((c as unknown[])[0]));
    expect(asked).toContain("/api/files/shared-with-me/s1/thumb?file=6&v=e6");
    expect(asked.every((u) => u.startsWith("/api/files/shared-with-me/s1/"))).toBe(true);
  });

  it("signs in with email and password on its own endpoint", async () => {
    api.accounts.mockResolvedValueOnce({ accounts: [] });
    api.post.mockResolvedValue({ ok: true });
    wrap(<GuestApp />);
    const form = await screen.findByTestId("guest-signin");
    fireEvent.change(within(form).getByLabelText("Email address"), { target: { value: "books@example.net" } });
    fireEvent.change(within(form).getByLabelText("Password"), { target: { value: "correct horse battery" } });
    api.accounts.mockResolvedValue({ accounts: [] });
    fireEvent.click(within(form).getByRole("button", { name: "Sign in" }));
    await waitFor(() =>
      expect(api.post).toHaveBeenCalledWith("/auth/external/login", { email: "books@example.net", password: "correct horse battery" }),
    );
  });

  it("takes the invitation token out of the address and sets a password", async () => {
    window.history.replaceState(null, "", "/guest#invite=" + "a".repeat(43));
    api.post.mockImplementation((path: string) => {
      if (path === "/auth/external/invitation") return Promise.resolve({ valid: true, email: "books@example.net", name: "Bea Books", invited_by: ["Alice Example (alice@example.com)"], password_set: false, min_password: 10 });
      if (path === "/auth/external/onboard") return Promise.resolve({ ok: true });
      return Promise.reject(new Error(path));
    });
    signedIn();
    wrap(<GuestApp />);
    expect(window.location.hash).toBe("");
    const form = await screen.findByTestId("guest-onboard");
    expect(screen.getByText("Welcome, Bea Books")).toBeDefined();
    expect(screen.getByText("Alice Example (alice@example.com) shared files with you. Choose a password to see them.")).toBeDefined();
    expect(screen.getByText("You sign in with books@example.net.")).toBeDefined();
    fireEvent.change(within(form).getByLabelText("Choose a password"), { target: { value: "long enough pw" } });
    fireEvent.change(within(form).getByLabelText("Repeat the password"), { target: { value: "long enough pw" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save and sign in" }));
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/auth/external/onboard", { token: "a".repeat(43), password: "long enough pw" }));
    await screen.findByTestId("guest-shares");
  });

  it("shows only the shared files: New marks, allowed tags, seen on download, new since last visit", async () => {
    signedIn();
    api.put.mockResolvedValue({ ok: true });
    api.post.mockResolvedValue({ ok: true });
    const clicks = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    wrap(<GuestApp />);
    fireEvent.click(await screen.findByRole("button", { name: /Receipts/ }));
    await screen.findByTestId("guest-share");
    expect(window.location.search).toBe("?share=s1");
    await screen.findByTestId("guest-new-badge");
    expect(within(row("february.pdf")).getByTestId("guest-new-badge")).toBeDefined();
    expect(within(row("january.pdf")).queryByTestId("guest-new-badge")).toBeNull();
    // The allowed tag, from the row's menu: set on january, not on february.
    fireEvent.pointerDown(screen.getByRole("button", { name: "Actions for february.pdf" }), { button: 0, pointerType: "mouse" });
    fireEvent.click(await screen.findByRole("menuitem", { name: "Add the tag Booked" }));
    await waitFor(() => expect(api.put).toHaveBeenCalledWith("/files/shared-with-me/s1/tags/t1?file=7", {}));
    // A download marks the file seen.
    fireEvent.pointerDown(screen.getByRole("button", { name: "Actions for february.pdf" }), { button: 0, pointerType: "mouse" });
    fireEvent.click(await screen.findByRole("menuitem", { name: "Download" }));
    expect((clicks.mock.contexts.at(-1) as HTMLAnchorElement).getAttribute("href")).toBe("/api/files/shared-with-me/s1/content?file=7");
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/files/shared-with-me/s1/seen", { file_ids: [7], seen: true }));
    fireEvent.click(screen.getByTestId("guest-only-new"));
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(1));
    // Nothing of the mail app.
    expect(screen.queryByText(/Inbox/)).toBeNull();
    clicks.mockRestore();
  });

  it("opens the only shared folder at once, and keeps it in the address", async () => {
    signedIn([folderShare]);
    wrap(<GuestApp />);
    await screen.findByTestId("guest-share");
    expect(window.location.search).toBe("?share=s1");
    expect(screen.queryByTestId("guest-shares")).toBeNull();
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(2));
    // Back still leads to Shared with you.
    fireEvent.click(screen.getByTestId("guest-back"));
    await screen.findByTestId("guest-shares");
    expect(window.location.search).toBe("");
  });

  it("starts at Shared with you with one shared file, or when the address names a place", async () => {
    signedIn([fileShare]);
    wrap(<GuestApp />);
    await screen.findByTestId("guest-shares");
    expect(window.location.search).toBe("");
  });

  it("selects files for one zip, searches the share, and switches to the grid", async () => {
    signedIn();
    const clicks = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    window.history.replaceState(null, "", "/guest?share=s1");
    wrap(<GuestApp />);
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(2));
    // The Files selection bar: one selected, Select all for the rest; only the guest's actions.
    fireEvent.click(within(row("january.pdf")).getByRole("checkbox"));
    const one = await screen.findByTestId("guest-selection-bar");
    expect(within(one).getByText("1 selected")).toBeDefined();
    expect(within(one).queryByRole("button", { name: /Move|trash|Tag/i })).toBeNull();
    fireEvent.click(within(one).getByTestId("selection-select-all"));
    const bar = await screen.findByTestId("guest-selection-bar");
    expect(within(bar).getByText("2 selected")).toBeDefined();
    fireEvent.click(within(bar).getByTestId("guest-download-zip"));
    await waitFor(() => expect(api.get).toHaveBeenCalledWith("/files/shared-with-me/s1/zip?files=6,7&check=1"));
    await waitFor(() => expect((clicks.mock.contexts.at(-1) as HTMLAnchorElement).getAttribute("href")).toBe("/api/files/shared-with-me/s1/zip?files=6,7"));
    fireEvent.change(screen.getByTestId("guest-search"), { target: { value: "january" } });
    await screen.findByTestId("guest-search-count");
    expect(api.get.mock.calls.some(([p]) => String(p).startsWith("/files/shared-with-me/s1/search?") && String(p).includes("q=january"))).toBe(true);
    expect(screen.getAllByTestId("file-row")).toHaveLength(1);
    fireEvent.change(screen.getByTestId("guest-search"), { target: { value: "" } });
    await waitFor(() => expect(screen.getAllByTestId("file-row")).toHaveLength(2));
    fireEvent.click(screen.getByTestId("guest-view-grid"));
    await waitFor(() => expect(screen.queryByTestId("file-table")).toBeNull());
    // The order is set in the grid too, and kept with the view.
    fireEvent.pointerDown(screen.getByTestId("files-sort"), { button: 0, pointerType: "mouse" });
    fireEvent.click(await screen.findByRole("menuitemradio", { name: "Size" }));
    fireEvent.pointerDown(screen.getByTestId("files-sort"), { button: 0, pointerType: "mouse" });
    fireEvent.click(await screen.findByRole("menuitemradio", { name: "Descending" }));
    await waitFor(() => expect(api.get).toHaveBeenCalledWith("/files/shared-with-me/s1/items?sort=size&desc=1", expect.anything()));
    expect(JSON.parse(localStorage.getItem("rav-guest-view:books@example.net") ?? "{}")).toEqual({ view: "grid", sort: "size", order: "desc" });
    clicks.mockRestore();
  });

  it("has settings for language, theme and password, and signs out", async () => {
    signedIn();
    api.post.mockResolvedValue({ ok: true });
    wrap(<GuestApp />);
    await screen.findByTestId("guest-shares");
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    const settings = await screen.findByTestId("guest-settings");
    expect(within(settings).getByLabelText("Language")).toBeDefined();
    expect(within(settings).getByLabelText("Theme")).toBeDefined();
    expect(within(settings).getByLabelText("Date format")).toBeDefined();
    // Their own browsers, this one marked.
    const devices = await within(settings).findAllByTestId("guest-device");
    expect(devices).toHaveLength(2);
    expect(within(devices[0]).getByText("This device")).toBeDefined();
    const pw = within(settings).getByTestId("guest-password");
    fireEvent.change(within(pw).getByLabelText("Current password"), { target: { value: "old password 1" } });
    fireEvent.change(within(pw).getByLabelText("New password"), { target: { value: "new password 22" } });
    fireEvent.change(within(pw).getByLabelText("Repeat the password"), { target: { value: "new password 22" } });
    fireEvent.click(within(pw).getByRole("button", { name: "Change password" }));
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/external/password", { current_password: "old password 1", new_password: "new password 22" }));
    expect(client.getQueryCache().getAll().length).toBeGreaterThan(0);
    api.accounts.mockResolvedValue({ accounts: [] });
    fireEvent.click(screen.getByRole("button", { name: "Sign out" }));
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/auth/logout", {}));
    // Nothing of theirs is kept for whoever signs in next in this browser.
    await screen.findByText("You are signed out.");
    expect(client.getQueryCache().find({ queryKey: ["files", "shared-with-me"] })).toBeUndefined();
  });

  it("says what is wrong with the password on save instead of a button that does nothing", async () => {
    window.history.replaceState(null, "", "/guest#invite=" + "b".repeat(43));
    api.post.mockImplementation((path: string) => {
      if (path === "/auth/external/invitation") return Promise.resolve({ valid: true, email: "books@example.net", name: "Bea Books", invited_by: ["Alice Example (alice@example.com)"], password_set: false, min_password: 10 });
      if (path === "/auth/external/onboard") return Promise.resolve({ ok: true });
      return Promise.reject(new Error(path));
    });
    signedIn();
    wrap(<GuestApp />);
    const form = await screen.findByTestId("guest-onboard");
    const save = within(form).getByRole("button", { name: "Save and sign in" });
    expect(within(form).getByText("At least 10 characters.")).toBeDefined();
    // Nine characters, twice: the button still works and says why not.
    fireEvent.change(within(form).getByLabelText("Choose a password"), { target: { value: "ninechars" } });
    expect(within(form).getByText("9 characters of at least 10.")).toBeDefined();
    fireEvent.change(within(form).getByLabelText("Repeat the password"), { target: { value: "ninechars" } });
    expect((save as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(save);
    expect(within(form).getByRole("alert").textContent).toBe("Too short: 9 characters, at least 10 needed.");
    expect(within(form).getByLabelText("Choose a password").getAttribute("aria-invalid")).toBe("true");
    expect(api.post).not.toHaveBeenCalledWith("/auth/external/onboard", expect.anything());
    // Long enough but not the same.
    fireEvent.change(within(form).getByLabelText("Choose a password"), { target: { value: "ninechars1" } });
    fireEvent.click(save);
    expect(within(form).getByRole("alert").textContent).toBe("The passwords are not the same.");
    expect(api.post).not.toHaveBeenCalledWith("/auth/external/onboard", expect.anything());
    fireEvent.change(within(form).getByLabelText("Repeat the password"), { target: { value: "ninechars1" } });
    fireEvent.click(save);
    await waitFor(() => expect(api.post).toHaveBeenCalledWith("/auth/external/onboard", { token: "b".repeat(43), password: "ninechars1" }));
  });

  it("shows the link as not working when it ran out meanwhile, and a server not reached as such", async () => {
    window.history.replaceState(null, "", "/guest#invite=" + "c".repeat(43));
    let reachable = false;
    api.post.mockImplementation((path: string) => {
      if (path === "/auth/external/invitation") return reachable ? Promise.resolve({ valid: true, email: "books@example.net", name: "Bea Books", invited_by: [], min_password: 10 }) : Promise.reject(new TypeError("Failed to fetch"));
      if (path === "/auth/external/onboard") return Promise.reject(new ApiRequestError({ code: "FILES_EXTERNAL_INVITE_INVALID", message: "This link does not work any more" }, 400));
      return Promise.reject(new Error(path));
    });
    api.accounts.mockResolvedValue({ accounts: [] });
    wrap(<GuestApp />);
    expect(await screen.findByText("Could not open the link")).toBeDefined();
    expect(screen.queryByText("This link does not work")).toBeNull();
    reachable = true;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    const form = await screen.findByTestId("guest-onboard");
    expect(screen.getByText("Files were shared with you. Choose a password to see them.")).toBeDefined();
    fireEvent.change(within(form).getByLabelText("Choose a password"), { target: { value: "long enough pw" } });
    fireEvent.change(within(form).getByLabelText("Repeat the password"), { target: { value: "long enough pw" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save and sign in" }));
    expect(await screen.findByText("This link does not work")).toBeDefined();
    expect(screen.getByRole("button", { name: "Go to sign-in" })).toBeDefined();
  });

  it("checks the password change in the settings on save, too", async () => {
    signedIn();
    api.post.mockResolvedValue({ ok: true });
    wrap(<GuestApp />);
    await screen.findByTestId("guest-shares");
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    const pw = await screen.findByTestId("guest-password");
    const save = within(pw).getByRole("button", { name: "Change password" });
    fireEvent.change(within(pw).getByLabelText("New password"), { target: { value: "short" } });
    fireEvent.change(within(pw).getByLabelText("Repeat the password"), { target: { value: "short" } });
    expect((save as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(save);
    const alerts = within(pw).getAllByRole("alert").map((a) => a.textContent);
    expect(alerts).toEqual(["Enter your current password.", "Too short: 5 characters, at least 10 needed."]);
    expect(api.post).not.toHaveBeenCalledWith("/external/password", expect.anything());
  });

  it("sends a browser signed in to a mailbox to the mail app", async () => {
    api.accounts.mockResolvedValue({ accounts: [{ id: "1", email: "alice@example.com", imapHost: "", smtpHost: "" }] });
    wrap(<GuestApp />);
    expect(await screen.findByText("You are signed in to mail")).toBeDefined();
  });
});
