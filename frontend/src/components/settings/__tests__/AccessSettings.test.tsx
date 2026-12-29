import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { answerConfirm } from "@/test/confirm";
import { AccessSettings, byLastUse } from "../access/AccessSettings";
import { mcpEndpoint, offeredScopes, setupSnippets } from "../access/agents";
import { endOfDay, expiryAt, expiryOf, localDay } from "../access/ExpiryField";
import { useUiStore } from "@/stores/useUiStore";
import { installFakeBridge } from "@/test/fakeNativeBridge";
import { accessKind, phoneScope, widensExpiry, type AppToken } from "@/hooks/useAppTokens";

const h = vi.hoisted(() => ({
  createMcp: vi.fn(),
  createBadge: vi.fn(),
  createWebdav: vi.fn(),
  createCaldav: vi.fn(),
  revoke: vi.fn(),
  update: vi.fn(),
  tokens: [] as unknown[],
  audit: [] as unknown[],
  caps: new Set<string>(),
  chat: false,
  files: false,
  sharedMailboxes: [] as unknown[],
}));

vi.mock("@/hooks/useAppTokens", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useAppTokens")>()),
  useAppTokens: () => ({ data: h.tokens, isLoading: false, isError: false }),
  useMcpAudit: () => ({ data: h.audit, isLoading: false, isError: false }),
  useCreateMcpToken: () => ({ mutate: h.createMcp, isPending: false }),
  useCreateAppToken: () => ({ mutate: h.createBadge, isPending: false }),
  useCreateWebdavPassword: () => ({ mutate: h.createWebdav, isPending: false }),
  useCreateCaldavPassword: () => ({ mutate: h.createCaldav, isPending: false }),
  useRevokeAppToken: () => ({ mutate: h.revoke, isPending: false }),
  useUpdateAppToken: () => ({ mutate: h.update, isPending: false }),
  useTokenSharedMailboxes: () => ({ data: h.sharedMailboxes }),
}));
vi.mock("@/hooks/useOAuthClients", () => ({
  useOAuthClients: () => ({ data: { clients: [], mcp_url: "https://mail.example.com/api/mcp" } }),
  useCreateHomeAssistantClient: () => ({ mutate: vi.fn(), isPending: false }),
  useDeleteOAuthClient: () => ({ mutate: vi.fn(), isPending: false }),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: (cap: string) => h.caps.has(cap) }));
vi.mock("@/hooks/useSettingsRequirements", () => ({ useSettingsRequirements: () => (r: string) => h.caps.has(r) }));
vi.mock("@/hooks/useMfa", () => ({ useMfaStatus: () => ({ data: { totp_enabled: false, passkey_count: 0, second_factor_count: 0 } }) }));
vi.mock("@/hooks/useChat", () => ({ useChatAvailable: () => h.chat, useChatSettingsShown: () => h.chat }));
vi.mock("@/hooks/useFiles", () => ({ useFilesEnabled: () => h.files }));
vi.mock("@/stores/useAuthStore", () => ({
  useAuthStore: (sel: (s: unknown) => unknown) => sel({ activeAccountId: "a1", accounts: [{ id: "a1", email: "alice@example.com" }] }),
}));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));
// The webhooks section is tested on its own; here it says how often a new webhook was asked for.
vi.mock("../WebhooksSettings", () => ({
  WebhooksSection: ({ addRequest = 0 }: { addRequest?: number }) => (
    <section id="setting-webhooks" data-testid="webhooks-section" data-add={addRequest} />
  ),
}));

const now = Math.floor(Date.now() / 1000);
/** A choice in the Give access… chooser, or null. */
const give = (kind: string) => document.querySelector<HTMLElement>(`[data-testid="give-chooser"] [data-choice="${kind}"]`);
const DAY = 86_400;
const TOKEN = "rave_0a1b2c3d4e5f60718a_c2VjcmV0LXNlY3JldC1zZWNyZXQtc2VjcmV0LXNlY3JldA";

const token = (t: Partial<AppToken> & Pick<AppToken, "id" | "name" | "scope">): AppToken =>
  ({ created_at: now - DAY, last_used_at: null, ...t }) as AppToken;

describe("AccessSettings", () => {
  beforeEach(() => {
    for (const f of [h.createMcp, h.createBadge, h.createWebdav, h.createCaldav, h.revoke, h.update]) f.mockReset();
    h.caps = new Set(["mcp", "files_webdav", "calendar_dav", "webhooks"]);
    h.chat = false;
    h.files = false;
    h.sharedMailboxes = [];
    h.tokens = [
      token({ id: "aa", name: "Claude laptop", scope: "mail.read mail.draft calendar.read", kind: "agent", last_used_at: now - 600 }),
      token({ id: "bb", name: "Badge script", scope: "unread:read", kind: "badge", created_at: now - 100 }),
      token({ id: "cc", name: "Claude", scope: "mail.read", kind: "connection", oauth: true, last_used_at: now - 60, expires_at: now + 30 * DAY }),
      token({ id: "dd", name: "My phone", scope: "calendar:dav files:webdav", kind: "caldav", created_at: now - 300 * DAY, last_used_at: now - 200 * DAY }),
      token({ id: "ee", name: "Old agent", scope: "mail.read", kind: "agent", created_at: now - 100 * DAY, expires_at: now - 5 * DAY, expired: true }),
    ];
    h.audit = [
      { id: 2, at: now - 60, token_id: "aa", token_name: "Claude laptop", tool: "search_mail", args_summary: '{"query":"invoice"}', outcome: "ok", result_count: 3, error: null, duration_ms: 12 },
    ];
  });

  it("lists everything with access in one list, most recently used first, each with its kind", () => {
    render(<AccessSettings />);
    const rows = screen.getAllByTestId("access-row");
    expect(rows.map((r) => r.getAttribute("data-kind"))).toEqual(["connection", "badge", "agent", "agent", "caldav"]);
    expect(within(rows[0]).getByTestId("access-kind").textContent).toBe("Connected app");
    expect(within(rows[0]).getByTestId("access-expires").textContent).toMatch(/Expires/);
    expect(within(rows[1]).getByText(/Never used/)).toBeDefined();
    expect(within(rows[2]).getByText("Write drafts")).toBeDefined();
    expect(within(rows[2]).getByText(/Last used 10 min ago/)).toBeDefined();
    expect(within(rows[2]).queryByTestId("access-expires")).toBeNull();
    expect(within(rows[3]).getByTestId("access-expired").textContent).toMatch(/^Expired .*later date/);
    expect(within(rows[4]).getByText(/calendars, also Files/)).toBeDefined();
    // No filter for a short list.
    expect(screen.queryByRole("group", { name: "Show" })).toBeNull();
  });

  it("shows the addresses apps connect to", () => {
    render(<AccessSettings />);
    expect(screen.getByTestId("mcp-endpoint").textContent).toBe(mcpEndpoint());
    expect(screen.getByTestId("caldav-url").textContent).toMatch(/\/dav\//);
    expect(screen.getByTestId("webdav-url")).toBeDefined();
    expect(screen.getByTestId("rave-url")).toBeDefined();
    h.caps = new Set();
    render(<AccessSettings />);
    expect(screen.getAllByTestId("mcp-endpoint")).toHaveLength(1);
  });

  it("filters a long list by kind", () => {
    h.tokens = Array.from({ length: 9 }, (_, i) =>
      token({ id: `t${i}`, name: `Token ${i}`, scope: i % 2 ? "unread:read" : "calendar:dav", kind: i % 2 ? "badge" : "caldav", created_at: now - i }),
    );
    render(<AccessSettings />);
    const filter = screen.getByRole("group", { name: "Show" });
    expect(within(filter).queryByRole("button", { name: "AI agent" })).toBeNull();
    fireEvent.click(within(filter).getByRole("button", { name: "Unread counter" }));
    expect(screen.getAllByTestId("access-row")).toHaveLength(4);
  });

  it("has the webhooks below the list, saying they send out, and only where the server has them", () => {
    Element.prototype.scrollIntoView = vi.fn();
    const { unmount } = render(<AccessSettings />);
    const section = screen.getByTestId("webhooks-section");
    // After the list of what has access.
    expect(document.getElementById("setting-access")!.compareDocumentPosition(section) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Webhooks, further down, send news out/ }));
    expect(useUiStore.getState().settingsTab).not.toBe("webhooks");
    unmount();
    h.caps = new Set(["mcp"]);
    render(<AccessSettings />);
    expect(screen.queryByTestId("webhooks-section")).toBeNull();
    expect(screen.queryByRole("button", { name: /Webhooks, further down/ })).toBeNull();
  });

  it("asks what the access is for in the same chooser as Accounts' + Add, offering only what the server has", () => {
    h.caps = new Set(["calendar_dav"]);
    render(<AccessSettings />);
    fireEvent.click(screen.getByTestId("give-access"));
    const chooser = screen.getByTestId("give-chooser");
    expect(within(chooser).getByText("What is it for?")).toBeDefined();
    expect(within(chooser).getAllByTestId("add-group").map((g) => g.getAttribute("data-group"))).toEqual(["apps", "unread"]);
    expect(give("caldav")).toBeTruthy();
    expect(give("badge")).toBeTruthy();
    expect(give("agent")).toBeNull();
    expect(give("webdav")).toBeNull();
    expect(give("webhook")).toBeNull();
    fireEvent.keyDown(chooser, { key: "Escape" });
    expect(screen.queryByTestId("give-chooser")).toBeNull();
    // The page top stays as it was: no inline chooser.
    expect(screen.queryByText("What is it for?")).toBeNull();
  });

  it("groups every kind, webhooks last, and picking Webhook opens the webhooks section's form", () => {
    Element.prototype.scrollIntoView = vi.fn();
    render(<AccessSettings />);
    fireEvent.click(screen.getByTestId("give-access"));
    const chooser = screen.getByTestId("give-chooser");
    const groups = within(chooser).getAllByTestId("add-group");
    expect(groups.map((g) => g.getAttribute("data-group"))).toEqual(["agents", "apps", "unread", "out"]);
    expect(groups.map((g) => g.querySelector("h3")?.textContent)).toEqual(["AI agents", "Calendars, contacts & files in other apps", "Unread count", "Sending out"]);
    expect(within(groups[1]).getAllByTestId("add-choice").map((c) => c.getAttribute("data-choice"))).toEqual(["caldav", "webdav"]);
    expect(give("webhook")!.textContent).toMatch(/nothing gets in/);
    expect(screen.getByTestId("webhooks-section").getAttribute("data-add")).toBe("0");
    fireEvent.click(give("webhook")!);
    expect(screen.queryByTestId("give-chooser")).toBeNull();
    expect(screen.getByTestId("webhooks-section").getAttribute("data-add")).toBe("1");
    // No access form of its own for it.
    expect(document.getElementById("setting-give-form")).toBeNull();
  });

  it("creates an agent token with the default permissions and an end date, then shows it once with setup snippets", () => {
    render(<AccessSettings />);
    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("agent")!);
    const form = screen.getByTestId("mcp-token-form");
    const box = (label: string) => within(form).getByRole("checkbox", { name: new RegExp(label) });
    expect(box("Read mail").getAttribute("aria-checked")).toBe("true");
    expect(box("Send drafts").getAttribute("aria-checked")).toBe("false");
    expect(within(form).getByText(/stops working after a long time unused/)).toBeDefined();
    const create = within(form).getByRole("button", { name: "Create" }) as HTMLButtonElement;
    expect(create.disabled).toBe(true);
    fireEvent.change(within(form).getByLabelText("Token name"), { target: { value: " Claude " } });
    fireEvent.click(within(form).getByRole("button", { name: "30 days" }));
    fireEvent.click(create);
    const body = h.createMcp.mock.calls[0][0];
    expect(body.name).toBe("Claude");
    expect(body.scopes).toEqual(["mail.read", "mail.draft", "calendar.read", "tasks.read", "contacts.read", "settings.read"]);
    expect(Math.abs(body.expires_at - (now + 30 * DAY))).toBeLessThan(60);

    act(() => h.createMcp.mock.calls[0][1].onSuccess({ id: "ff", name: "Claude", scope: "mail.read", created_at: now, last_used_at: null, token: TOKEN }));
    const shown = screen.getByTestId("new-mcp-token");
    expect(within(shown).getByText(TOKEN)).toBeDefined();
    expect(within(shown).getByText(/shown only once/)).toBeDefined();
    expect(screen.getByText(new RegExp(`Header: Authorization: Bearer ${TOKEN}`))).toBeDefined();
    expect(screen.queryByTestId("mcp-token-form")).toBeNull();
    fireEvent.click(within(shown).getByRole("button", { name: "Done" }));
    expect(screen.queryByText(TOKEN)).toBeNull();
  });

  it("keeps the agent form open without an error when the password prompt for a new token is cancelled, as when editing", async () => {
    const { toast } = await import("sonner");
    const { ApiRequestError } = await import("@/lib/apiErrors");
    vi.mocked(toast.error).mockClear();
    render(<AccessSettings />);
    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("agent")!);
    const form = screen.getByTestId("mcp-token-form");
    fireEvent.change(within(form).getByLabelText("Token name"), { target: { value: "Sender" } });
    fireEvent.click(within(form).getByRole("button", { name: "Create" }));
    act(() => h.createMcp.mock.calls[0][1].onError(new ApiRequestError({ code: "REAUTH_REQUIRED", message: "Enter your password again to continue" }, 401)));
    expect(toast.error).not.toHaveBeenCalled();
    expect(screen.getByTestId("mcp-token-form")).toBeDefined();
    act(() => h.createMcp.mock.calls[0][1].onError(new ApiRequestError({ code: "TOKEN_LIMIT", message: "At most 25 app tokens; revoke one first" }, 400)));
    expect(toast.error).toHaveBeenCalledTimes(1);
  });

  it("needs a name, a permission and a day not yet over", () => {
    render(<AccessSettings />);
    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("agent")!);
    const form = screen.getByTestId("mcp-token-form");
    const create = within(form).getByRole("button", { name: "Create" }) as HTMLButtonElement;
    fireEvent.change(within(form).getByLabelText("Token name"), { target: { value: "x" } });
    expect(create.disabled).toBe(false);
    fireEvent.click(within(form).getByRole("button", { name: "On a date" }));
    expect(within(form).getByText(/until the end of that day/)).toBeDefined();
    fireEvent.change(within(form).getByLabelText("Last day"), { target: { value: "2020-01-01" } });
    expect(within(form).getByText(/That day is over/)).toBeDefined();
    expect(create.disabled).toBe(true);
    fireEvent.change(within(form).getByLabelText("Last day"), { target: { value: localDay(now + 3 * DAY) } });
    expect(create.disabled).toBe(false);
    for (const label of ["Read mail", "Write drafts", "Read calendar", "Read tasks", "Read contacts", "Read settings"]) {
      fireEvent.click(within(form).getByRole("checkbox", { name: new RegExp(label) }));
    }
    expect(create.disabled).toBe(true);
    expect(within(form).getByText("Tick at least one permission.")).toBeDefined();
  });

  it("creates app passwords for calendars and files, and a badge token, each with an end date", () => {
    render(<AccessSettings />);
    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("caldav")!);
    let form = screen.getByTestId("caldav-form");
    fireEvent.change(within(form).getByRole("textbox", { name: /name/i }), { target: { value: "Phone" } });
    fireEvent.click(within(form).getByRole("switch"));
    fireEvent.click(within(form).getByRole("button", { name: "Create" }));
    expect(h.createCaldav).toHaveBeenCalledWith({ name: "Phone", calendars: true, contacts: false, withFiles: true, expires_at: null }, expect.anything());
    act(() => h.createCaldav.mock.calls[0][1].onSuccess({ id: "p", name: "Phone", scope: "calendar:dav", created_at: now, last_used_at: null, token: "pw", login: "alice@example.com" }));
    expect(within(screen.getByTestId("new-caldav-password")).getByTestId("caldav-password").textContent).toContain("pw");

    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("webdav")!);
    form = screen.getByTestId("webdav-form");
    fireEvent.change(within(form).getByRole("textbox", { name: /name/i }), { target: { value: "Laptop" } });
    fireEvent.click(within(form).getByRole("button", { name: "7 days" }));
    fireEvent.click(within(form).getByRole("button", { name: "Create" }));
    expect(h.createWebdav.mock.calls[0][0].name).toBe("Laptop");
    expect(Math.abs(h.createWebdav.mock.calls[0][0].expires_at - (now + 7 * DAY))).toBeLessThan(60);

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("badge")!);
    form = screen.getByTestId("badge-token-form");
    // The badge token is never idle-expired: no hint about long unused.
    expect(within(form).queryByText(/long time unused/)).toBeNull();
    fireEvent.change(within(form).getByRole("textbox", { name: /name/i }), { target: { value: "Panel" } });
    fireEvent.click(within(form).getByRole("button", { name: "Create" }));
    expect(h.createBadge).toHaveBeenCalledWith({ name: "Panel", expires_at: null }, expect.anything());
  });

  it("makes a phone's app password for calendars, contacts or both, where the server offers them", () => {
    h.caps = new Set(["calendar_dav", "contacts_dav"]);
    h.tokens = [token({ id: "ph", name: "Phone", scope: "contacts:dav", kind: "caldav" })];
    render(<AccessSettings />);
    expect(within(screen.getByTestId("access-row")).getByText(/· contacts/)).toBeDefined();
    expect(screen.getByTestId("carddav-url").textContent).toMatch(/\/dav\/$/);
    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("caldav")!);
    const form = screen.getByTestId("caldav-form");
    expect(within(form).getByText(/Add CardDAV Account/)).toBeDefined();
    fireEvent.change(within(form).getByRole("textbox", { name: /name/i }), { target: { value: "Phone" } });
    const create = within(form).getByRole("button", { name: "Create" }) as HTMLButtonElement;
    fireEvent.click(within(form).getByRole("switch", { name: "Calendars" }));
    fireEvent.click(within(form).getByRole("switch", { name: "Contacts" }));
    expect(create.disabled).toBe(true);
    expect(within(form).getByText("Pick calendars, contacts or both.")).toBeDefined();
    fireEvent.click(within(form).getByRole("switch", { name: "Contacts" }));
    fireEvent.click(create);
    expect(h.createCaldav).toHaveBeenCalledWith({ name: "Phone", calendars: false, contacts: true, withFiles: false, expires_at: null }, expect.anything());
  });

  it("has a Home Assistant section, saying when apps cannot sign in", () => {
    Element.prototype.scrollIntoView = vi.fn();
    render(<AccessSettings />);
    expect(screen.getByTestId("ha-oauth-off")).toBeDefined();
    fireEvent.click(screen.getByTestId("give-access"));
    expect(give("homeassistant")).toBeNull();
  });

  it("offers Home Assistant in Give access where apps may sign in, and leads to its section", () => {
    Element.prototype.scrollIntoView = vi.fn();
    h.caps = new Set(["mcp", "mcp_oauth", "calendar_dav"]);
    render(<AccessSettings />);
    expect(screen.getByTestId("ha-mcp-url").textContent).toBe("https://mail.example.com/api/mcp");
    fireEvent.click(screen.getByTestId("give-access"));
    expect(give("homeassistant")!.textContent).toMatch(/client ID and secret/);
    fireEvent.click(give("homeassistant")!);
    expect(screen.queryByTestId("give-chooser")).toBeNull();
    // Its CalDAV part opens the phone app password form.
    fireEvent.click(screen.getByTestId("ha-app-password"));
    expect(document.getElementById("setting-give-form")).not.toBeNull();
  });

  it("revokes after confirming, saying a connected app is disconnected", async () => {
    render(<AccessSettings />);
    fireEvent.click(screen.getByRole("button", { name: "Revoke Claude laptop" }));
    expect(await answerConfirm("Cancel")).toMatch(/Revoke “Claude laptop”/);
    expect(h.revoke).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Revoke Claude" }));
    expect(await answerConfirm("Revoke")).toMatch(/Disconnect “Claude”/);
    expect(h.revoke).toHaveBeenCalledWith("cc", expect.anything());
  });

  it("edits an agent's permissions and name, noting that more asks for the password", () => {
    render(<AccessSettings />);
    fireEvent.click(screen.getByRole("button", { name: "Edit Claude laptop" }));
    const form = screen.getByTestId("access-edit-form");
    const box = (label: string) => within(form).getByRole("checkbox", { name: new RegExp(label) });
    expect(within(form).queryByText(/password again/)).toBeNull();
    fireEvent.click(box("Read calendar"));
    expect(within(form).queryByText(/password again/)).toBeNull();
    fireEvent.click(box("Send drafts"));
    expect(within(form).getByRole("alert").textContent).toMatch(/send mail in your name/);
    expect(within(form).getByText(/password again/)).toBeDefined();
    fireEvent.change(within(form).getByRole("textbox", { name: "Name" }), { target: { value: "Claude work" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    expect(h.update).toHaveBeenCalledWith({ id: "aa", name: "Claude work", scopes: ["mail.read", "mail.draft", "mail.send"] }, expect.anything());
    act(() => h.update.mock.calls[0][1].onSuccess());
    expect(screen.queryByTestId("access-edit-form")).toBeNull();
  });

  it("offers shared mailboxes on an agent token only when asked, and only those that allow agents", () => {
    h.sharedMailboxes = [
      { id: 3, name: "Team", address: "team@example.com", role: "send", agents_allowed: true },
      { id: 4, name: "Board", address: "board@example.com", role: "read", agents_allowed: true },
      { id: 5, name: "Family", address: "family@example.com", role: "send", agents_allowed: false },
    ];
    render(<AccessSettings />);
    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("agent")!);
    const form = screen.getByTestId("mcp-token-form");
    const include = within(form).getByRole("checkbox", { name: /Include shared mailboxes/ });
    expect(include.getAttribute("aria-checked")).toBe("false");
    // Off by default: the mailboxes are not even listed.
    expect(within(form).queryByRole("checkbox", { name: /Team/ })).toBeNull();
    fireEvent.click(include);
    expect(within(form).getByRole("checkbox", { name: /Board/ }).textContent).toMatch(/only read it/);
    const family = within(form).getByRole("checkbox", { name: /Family/ });
    expect(family.hasAttribute("disabled")).toBe(true);
    expect(family.textContent).toMatch(/administrator has not allowed/);
    fireEvent.click(within(form).getByRole("checkbox", { name: /Team/ }));
    fireEvent.change(within(form).getByLabelText("Token name"), { target: { value: "Team agent" } });
    fireEvent.click(within(form).getByRole("button", { name: "Create" }));
    expect(h.createMcp.mock.calls[0][0]).toMatchObject({ name: "Team agent", shared_mailboxes: [3] });
  });

  it("shows a token's shared mailboxes and unticks them without asking for the password", () => {
    h.sharedMailboxes = [{ id: 3, name: "Team", address: "team@example.com", role: "send", agents_allowed: true }];
    h.tokens = [token({ id: "aa", name: "Claude laptop", scope: "mail.read", kind: "agent", shared_mailboxes: [3] })];
    render(<AccessSettings />);
    expect(screen.getByTestId("agent-shared-chips").textContent).toBe("Shared: Team");
    fireEvent.click(screen.getByRole("button", { name: "Edit Claude laptop" }));
    const form = screen.getByTestId("access-edit-form");
    const team = within(form).getByRole("checkbox", { name: /Team/ });
    expect(team.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(team);
    expect(within(form).queryByText(/password again/)).toBeNull();
    fireEvent.click(team);
    fireEvent.click(team);
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    expect(h.update).toHaveBeenCalledWith({ id: "aa", shared_mailboxes: [] }, expect.anything());
  });

  it("edits an app password's end date only, with no permissions to tick", () => {
    render(<AccessSettings />);
    fireEvent.click(screen.getByRole("button", { name: "Edit My phone" }));
    const form = screen.getByTestId("access-edit-form");
    expect(within(form).queryByRole("checkbox")).toBeNull();
    // Saving untouched changes nothing.
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    expect(h.update).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Edit My phone" }));
    const again = screen.getByTestId("access-edit-form");
    fireEvent.click(within(again).getByRole("button", { name: "90 days" }));
    // From never to a date is shorter: no password needed.
    expect(within(again).queryByText(/password again/)).toBeNull();
    fireEvent.click(within(again).getByRole("button", { name: "Save" }));
    const change = h.update.mock.calls[0][0];
    expect(change.id).toBe("dd");
    expect(Object.keys(change).sort()).toEqual(["expires_at", "id"]);
  });

  it("notes that moving an end date later asks for the password", () => {
    render(<AccessSettings />);
    fireEvent.click(screen.getByRole("button", { name: "Edit Claude" }));
    const form = screen.getByTestId("access-edit-form");
    expect(within(form).getByLabelText("Last day")).toBeDefined();
    fireEvent.click(within(form).getByRole("button", { name: "Never" }));
    expect(within(form).getByText(/password again/)).toBeDefined();
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    expect(h.update).toHaveBeenCalledWith({ id: "cc", expires_at: null }, expect.anything());
  });

  it("asks for the password when the server wants a re-authentication", async () => {
    const { useAccessReauthStore } = await import("@/hooks/useReauth");
    render(<AccessSettings />);
    expect(screen.queryByRole("dialog")).toBeNull();
    let answer: Promise<boolean> | undefined;
    act(() => {
      answer = useAccessReauthStore.getState().ask();
    });
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText(/give an app or agent access/)).toBeDefined();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await expect(answer).resolves.toBe(false);
  });

  it("shows the agents' activity log where agents are on", () => {
    render(<AccessSettings />);
    const rows = screen.getAllByTestId("mcp-audit-row");
    expect(within(rows[0]).getByText("search_mail")).toBeDefined();
    h.caps = new Set();
    const { container } = render(<AccessSettings />);
    expect(within(container).queryByTestId("mcp-audit-row")).toBeNull();
  });

  it("leaves out the Linux badge script in the app", () => {
    const { unmount } = render(<AccessSettings />);
    fireEvent.click(screen.getByTestId("give-access"));
    expect(give("badge")!.textContent).toMatch(/rave-badge script/);
    unmount();
    const bridge = installFakeBridge();
    try {
      render(<AccessSettings />);
      fireEvent.click(screen.getByTestId("give-access"));
      expect(give("badge")!.textContent).not.toMatch(/rave-badge/);
      expect(give("badge")!.textContent).toMatch(/cannot read or send mail/);
    } finally {
      bridge.remove();
    }
  });

  it("speaks Swedish", () => {
    renderWithIntl(<AccessSettings />, { locale: "sv" });
    expect(screen.getByText("Appar och åtkomst")).toBeDefined();
    expect(screen.getByRole("button", { name: /Ge åtkomst/ })).toBeDefined();
    expect(screen.getAllByText("Ansluten app").length).toBeGreaterThan(0);
    fireEvent.click(screen.getByTestId("give-access"));
    fireEvent.click(give("agent")!);
    expect(screen.getByRole("button", { name: "30 dagar" })).toBeDefined();
  });
});

describe("helpers", () => {
  it("orders by last use, a never-used one by when it was made", () => {
    const a = token({ id: "a", name: "a", scope: "unread:read", created_at: 10, last_used_at: 50 });
    const b = token({ id: "b", name: "b", scope: "unread:read", created_at: 40, last_used_at: null });
    const c = token({ id: "c", name: "c", scope: "unread:read", created_at: 60, last_used_at: null });
    expect([a, b, c].sort(byLastUse).map((t) => t.id)).toEqual(["c", "a", "b"]);
  });

  it("tells the kinds apart, also for an older server without kind", () => {
    expect(accessKind({ scope: "mail.read", oauth: true })).toBe("connection");
    expect(accessKind({ scope: "mail.read" })).toBe("agent");
    expect(accessKind({ scope: "files:webdav calendar:dav" })).toBe("caldav");
    expect(accessKind({ scope: "contacts:dav" })).toBe("caldav");
    expect(phoneScope({ calendars: true, contacts: true, files: true })).toBe("files:webdav calendar:dav contacts:dav");
    expect(phoneScope({ calendars: false, contacts: true, files: false })).toBe("contacts:dav");
    expect(accessKind({ scope: "files:webdav" })).toBe("webdav");
    expect(accessKind({ scope: "unread:read" })).toBe("badge");
  });

  it("turns the choice into an end date", () => {
    expect(expiryAt({ choice: "never", date: "" })).toBeNull();
    expect(expiryAt({ choice: "7", date: "" }, 1000)).toBe(1000 + 7 * DAY);
    expect(expiryAt({ choice: "date", date: "" })).toBeUndefined();
    expect(expiryAt({ choice: "date", date: "2020-01-01" })).toBeUndefined();
    const day = localDay(now + 10 * DAY);
    expect(expiryAt({ choice: "date", date: day })).toBe(endOfDay(day));
    expect(new Date((endOfDay(day) as number) * 1000).getHours()).toBe(23);
    expect(endOfDay("soon")).toBeNull();
    expect(expiryOf(null).choice).toBe("never");
    expect(expiryOf(now + 3 * DAY)).toEqual({ choice: "date", date: localDay(now + 3 * DAY) });
  });

  it("knows which end dates give more time", () => {
    expect(widensExpiry(null, 100)).toBe(false);
    expect(widensExpiry(100, null)).toBe(true);
    expect(widensExpiry(100, 200)).toBe(true);
    expect(widensExpiry(200, 100)).toBe(false);
  });

  it("builds setup snippets and offers chat and files only where the server has them", () => {
    const s = setupSnippets("https://mail.example.com/api/mcp", "T");
    expect(s.claudeCode).toContain('--header "Authorization: Bearer $RAVE_MCP_TOKEN"');
    expect(JSON.parse(s.claudeDesktop).mcpServers.rave.env.AUTH_HEADER).toBe("Bearer T");
    expect(offeredScopes(false).some((x) => x.startsWith("chat."))).toBe(false);
    expect(offeredScopes(true)).toContain("chat.send");
    expect(offeredScopes(false, true)).toContain("files.read");
    expect(offeredScopes(false).some((x) => x.startsWith("notes."))).toBe(false);
    expect(offeredScopes(false, false, true)).toEqual(expect.arrayContaining(["notes.read", "notes.write"]));
  });

  it("has the new texts in all thirteen languages", () => {
    const all = import.meta.glob("@/messages/*.json", { eager: true, import: "default" }) as Record<string, { settings: { access: Record<string, unknown>; tabs: Record<string, string> } }>;
    expect(Object.keys(all)).toHaveLength(13);
    for (const [file, m] of Object.entries(all)) {
      expect(m.settings.tabs.access, file).toBeTruthy();
      for (const k of ["title", "give", "widenNote", "reauthDescription", "kinds", "expiry"]) expect(m.settings.access[k], `${file} ${k}`).toBeTruthy();
    }
  });
});
