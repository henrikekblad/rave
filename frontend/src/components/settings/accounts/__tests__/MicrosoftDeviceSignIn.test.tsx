import { fireEvent, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { ApiRequestError } from "@/lib/apiErrors";
import { AddAccountForm } from "../AddAccountForm";
import { MicrosoftDeviceSignIn } from "../MicrosoftDeviceSignIn";
import type { AccountsContext } from "../model";

const api = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn(), put: vi.fn(), del: vi.fn() }));
vi.mock("@/lib/api", () => ({ apiGet: api.get, apiPost: api.post, apiPut: api.put, apiDelete: api.del }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const DEVICE = "/fetch-accounts/oauth/microsoft/device";
const opts = { name: "Outlook", fetch_spam: false, apply_filters: true, cleanup_days: null, backfill_days: null };
const pending = { id: 1, state: "pending", user_code: "ABCD-EFGH", verification_uri: "https://microsoft.com/devicelogin", expires_at: 2_000_000_000 };

function wrap(node: ReactNode) {
  return renderWithIntl(<QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>{node}</QueryClientProvider>);
}

/** The status the server answers to the browser's polls. */
function polls(...answers: object[]) {
  api.get.mockImplementation((path: string) => {
    if (!path.startsWith(DEVICE)) return Promise.resolve({ accounts: [], lmtp: false, allow_plain: false, oauth: ["microsoft"], oauth_device: ["microsoft"] });
    return Promise.resolve(answers.length > 1 ? answers.shift() : answers[0]);
  });
}

describe("MicrosoftDeviceSignIn", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    api.post.mockResolvedValue(pending);
    api.del.mockResolvedValue({ cancelled: true });
  });

  it("shows the code and Microsoft's page while waiting, with the status in a live region", async () => {
    polls(pending);
    wrap(<MicrosoftDeviceSignIn options={{ ...opts, login_hint: "alice@outlook.example" }} onConnected={vi.fn()} onCancel={vi.fn()} />);
    const code = await screen.findByTestId("ms-device-code");
    expect(code.textContent).toBe("ABCD-EFGH");
    await waitFor(() => expect(document.activeElement).toBe(code));
    expect(api.post).toHaveBeenCalledWith(DEVICE, { ...opts, login_hint: "alice@outlook.example" });
    const link = screen.getByRole("link", { name: /microsoft\.com\/devicelogin/ });
    expect(link.getAttribute("href")).toBe("https://microsoft.com/devicelogin");
    expect(link.getAttribute("target")).toBe("_blank");
    const status = screen.getByRole("status");
    expect(status.getAttribute("aria-live")).toBe("polite");
    expect(status.textContent).toMatch(/Waiting for you to sign in at Microsoft/);
    expect(screen.getByRole("button", { name: "Copy code" })).toBeTruthy();
  });

  it("says when the account is added", async () => {
    polls({ state: "connected", email: "alice@outlook.example" });
    const onConnected = vi.fn();
    wrap(<MicrosoftDeviceSignIn options={opts} onConnected={onConnected} onCancel={vi.fn()} />);
    await waitFor(() => expect(onConnected).toHaveBeenCalledWith("alice@outlook.example"));
    expect(onConnected).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("status").textContent).toMatch(/Signed in as alice@outlook\.example/);
  });

  it.each([
    [{ state: "declined" }, /declined at Microsoft/],
    [{ state: "expired" }, /code expired/],
    [{ state: "failed", reason: "imap" }, /refused IMAP access/],
    [{ state: "failed", reason: "other_account" }, /different account/],
    [{ state: "failed", reason: "refused" }, /Microsoft refused this sign-in/],
    // The server forgot it (a restart).
    [{ state: "none" }, /no longer waiting.*Start over/],
  ])("ends with a clear message and a way to start over (%o)", async (answer, message) => {
    polls(answer);
    wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={vi.fn()} />);
    expect((await screen.findByRole("alert")).textContent).toMatch(message);
    expect(screen.queryByTestId("ms-device-code")).toBeNull();
    api.post.mockResolvedValueOnce({ ...pending, id: 2 });
    polls({ ...pending, id: 2 });
    fireEvent.click(screen.getByRole("button", { name: "Start over" }));
    expect(await screen.findByTestId("ms-device-code")).toBeTruthy();
    expect(api.post).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows why it could not start, and starts over", async () => {
    api.post.mockRejectedValueOnce(new ApiRequestError({ code: "FETCH_PROTOCOL", message: "Microsoft refused to start the sign-in", status: 502, detail: "400 invalid_client" }));
    polls(pending);
    wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={vi.fn()} />);
    expect((await screen.findByRole("alert")).textContent).toMatch(/400 invalid_client/);
    fireEvent.click(screen.getByRole("button", { name: "Start over" }));
    expect(await screen.findByTestId("ms-device-code")).toBeTruthy();
  });

  it("names Microsoft's refusal and points to the administrator's own app", async () => {
    api.post.mockRejectedValueOnce(new ApiRequestError({ code: "FETCH_OAUTH_REFUSED", message: "Microsoft refused this sign-in", status: 400, detail: "unauthorized_client" }));
    polls(pending);
    wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={vi.fn()} />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toMatch(/Microsoft refused this sign-in \(unauthorized_client\)/);
    expect(screen.getByRole("link", { name: /own Microsoft app/ }).getAttribute("href")).toMatch(/other-accounts#microsoft-without-your-own-app-sign-in-with-a-code$/);
    expect(screen.queryByText(/answered unexpectedly/)).toBeNull();
  });

  it("ends the server's sign-in when the panel closes while a code is pending", async () => {
    polls(pending);
    const { unmount } = wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={vi.fn()} />);
    await screen.findByTestId("ms-device-code");
    unmount();
    await waitFor(() => expect(api.del).toHaveBeenCalledWith(`${DEVICE}?id=1`));
  });

  it("ends a code that arrives after the panel closed", async () => {
    let answer: (v: unknown) => void = () => undefined;
    api.post.mockReturnValueOnce(new Promise((r) => (answer = r)));
    polls(pending);
    const { unmount } = wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={vi.fn()} />);
    await waitFor(() => expect(api.post).toHaveBeenCalled());
    unmount();
    expect(api.del).not.toHaveBeenCalled();
    answer(pending);
    await waitFor(() => expect(api.del).toHaveBeenCalledWith(`${DEVICE}?id=1`));
  });

  it("ends nothing when it closes after the account was added", async () => {
    polls({ state: "connected", email: "alice@outlook.example" });
    const onConnected = vi.fn();
    const { unmount } = wrap(<MicrosoftDeviceSignIn options={opts} onConnected={onConnected} onCancel={vi.fn()} />);
    await waitFor(() => expect(onConnected).toHaveBeenCalled());
    unmount();
    expect(api.del).not.toHaveBeenCalled();
  });

  it("stops waiting on Cancel", async () => {
    polls(pending);
    const onCancel = vi.fn();
    wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={onCancel} />);
    await screen.findByTestId("ms-device-code");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(onCancel).toHaveBeenCalled());
    expect(api.del).toHaveBeenCalledWith(`${DEVICE}?id=1`);
  });

  it("asks for the start it showed, by its id", async () => {
    polls(pending);
    wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={vi.fn()} />);
    await screen.findByTestId("ms-device-code");
    await waitFor(() => expect(api.get).toHaveBeenCalledWith(`${DEVICE}?id=1`));
  });

  it("says the account is being added when Cancel comes after Microsoft signed in", async () => {
    polls(pending);
    api.del.mockResolvedValue({ cancelled: false, state: "finishing" });
    const onCancel = vi.fn();
    wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={onCancel} />);
    await screen.findByTestId("ms-device-code");
    polls({ id: 1, state: "finishing" });
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect((await screen.findByText(/adding the account/)).textContent).toMatch(/Signed in at Microsoft/);
    expect(onCancel).not.toHaveBeenCalled();
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
  });

  it("closed and opened again at once: the old start is ended by its id, the new one is asked for by its own", async () => {
    polls(pending);
    const first = wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={vi.fn()} />);
    await screen.findByTestId("ms-device-code");
    first.unmount();
    const second = { ...pending, id: 2, user_code: "WXYZ-1234" };
    api.post.mockResolvedValueOnce(second);
    polls(second);
    wrap(<MicrosoftDeviceSignIn options={opts} onConnected={vi.fn()} onCancel={vi.fn()} />);
    expect((await screen.findByTestId("ms-device-code")).textContent).toBe("WXYZ-1234");
    expect(api.del).toHaveBeenCalledWith(`${DEVICE}?id=1`);
    expect(api.del).not.toHaveBeenCalledWith(`${DEVICE}?id=2`);
    await waitFor(() => expect(api.get).toHaveBeenCalledWith(`${DEVICE}?id=2`));
  });
});

describe("AddAccountForm: Sign in with Microsoft with a code", () => {
  const ctx: AccountsContext = {
    fetchEnabled: true,
    identitySmtp: false,
    lmtp: false,
    allowPlain: false,
    oauth: ["microsoft"],
    oauthDevice: ["microsoft"],
    googleConfigured: false,
    spamScan: false,
    smtpDefault: false,
    identities: [],
  };
  const outlook = {
    server: { source: "provider", host: "outlook.office365.com", port: 993, security: "tls", username: "alice@outlook.example" },
    provider: "microsoft",
    hint: "oauth",
  };

  beforeEach(() => {
    vi.clearAllMocks();
    api.post.mockResolvedValue(pending);
    api.get.mockImplementation((path: string) =>
      Promise.resolve(
        path.startsWith("/fetch-accounts/autoconfig")
          ? outlook
          : path.startsWith(DEVICE)
            ? pending
            : { accounts: [], lmtp: false, allow_plain: false, oauth: ["microsoft"], oauth_device: ["microsoft"], capabilities: [] },
      ),
    );
  });

  it("shows the code instead of leaving for Microsoft, without the setup hint", async () => {
    wrap(<AddAccountForm ctx={ctx} onDone={() => undefined} />);
    fireEvent.change(screen.getByPlaceholderText("you@example.com"), { target: { value: "alice@outlook.example" } });
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(screen.queryByText(/not set up on this server/)).toBeNull();
    expect(await screen.findByText(/on Microsoft's own page with a code/)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: /Sign in with Microsoft/ }));
    expect((await screen.findByTestId("ms-device-code")).textContent).toBe("ABCD-EFGH");
    const [path, body] = api.post.mock.calls[0];
    expect(path).toBe(DEVICE);
    expect(body).toMatchObject({ login_hint: "alice@outlook.example", receive: true });
    expect(api.post.mock.calls.some(([p]) => String(p).includes("/start"))).toBe(false);
  });
});
