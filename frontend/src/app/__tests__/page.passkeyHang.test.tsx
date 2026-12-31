import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Mock } from "vitest";
import type { ReactNode } from "react";
import { renderWithIntl } from "@/test/intl";
import { PASSKEY_PROMPT_TIMEOUT_MS } from "@/lib/webauthn";
import type * as WebauthnLib from "@/lib/webauthn";

const { apiPost, push } = vi.hoisted(() => ({ apiPost: vi.fn(), push: vi.fn() }));

vi.mock("next/navigation", () => ({
  useRouter: () => ({ replace: vi.fn(), push }),
  useSearchParams: () => new URLSearchParams(window.location.search),
}));
vi.mock("@/lib/api", () => ({
  apiPost,
  apiGet: vi.fn(async () => ({ capabilities: [] })),
  fetchAccounts: vi.fn(async () => ({ accounts: [] })),
}));
vi.mock("@/hooks/useUrlSync", () => ({ applyViewFromHash: vi.fn() }));
vi.mock("@/lib/persistCache", () => ({ dropCache: vi.fn() }));
vi.mock("@/lib/webauthn", async (importOriginal) => {
  const actual = await importOriginal<typeof WebauthnLib>();
  return {
    ...actual,
    webauthnAvailable: () => true,
    prepareRequestOptions: (o: unknown) => o,
    serializeAssertion: () => ({ id: "late-cred" }),
  };
});

import Home from "../page";

const CHALLENGE = { nonce: "n1", options: { publicKey: { challenge: "AQ", userVerification: "preferred" } } };
const PASSKEY_AND_TOTP = {
  mfa_required: true,
  mfa_type: "passkey",
  mfa_methods: ["passkey", "totp"],
  passkey: CHALLENGE,
};

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>;
}

function mockCredentialsGet(get: () => Promise<Credential | null>): Mock {
  const fn = vi.fn(get);
  Object.defineProperty(navigator, "credentials", {
    configurable: true,
    value: { get: fn },
  });
  return fn;
}

beforeEach(() => {
  apiPost.mockImplementation(async (path: string, body?: Record<string, unknown>) => {
    if (path === "/auth/mfa/passkey/login/begin") {
      return { nonce: "n0", options: { publicKey: { challenge: "AA" } } };
    }
    if (path === "/auth/login" && !body?.passkey_assertion && !body?.totp_code) {
      return PASSKEY_AND_TOTP;
    }
    if (path === "/auth/login") {
      return { account: { id: "acc1" } };
    }
    throw new Error(`unexpected ${path}`);
  });
});

afterEach(() => {
  vi.useRealTimers();
  apiPost.mockReset();
  push.mockReset();
});

describe("sign-in passkey prompt never settling (Android CredentialManager hang)", () => {
  it("falls back to the password step on timeout even when the browser ignores abort", async () => {
    // Never resolves or rejects, like the broken OEM CredentialManager.
    mockCredentialsGet(() => Promise.withResolvers<Credential | null>().promise);
    renderWithIntl(<Home />, { wrapper });
    fireEvent.change(await screen.findByLabelText("Email address"), { target: { value: "alice@example.com" } });

    vi.useFakeTimers();
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    // Let the /login/begin promise resolve and the credential prompt open.
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(screen.getByRole("button", { name: "Checking…" })).toBeTruthy();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(PASSKEY_PROMPT_TIMEOUT_MS);
    });
    expect(screen.getByLabelText("Password")).toBeTruthy();
    expect(apiPost.mock.calls.filter(([p]) => p === "/auth/mfa/passkey/login/complete")).toHaveLength(0);
  });

  it("Use password instead switches away mid-ceremony immediately and drops a late answer", async () => {
    const pending = Promise.withResolvers<Credential | null>();
    mockCredentialsGet(() => pending.promise);
    renderWithIntl(<Home />, { wrapper });
    fireEvent.change(await screen.findByLabelText("Email address"), { target: { value: "alice@example.com" } });
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));

    const skip = (await screen.findByRole("button", { name: "Use password instead" })) as HTMLButtonElement;
    await waitFor(() => expect(skip.disabled).toBe(false));
    fireEvent.click(skip);

    expect(await screen.findByLabelText("Password")).toBeTruthy();

    // The stuck OS prompt answers late with a valid passkey: must not complete login or hijack the step.
    await act(async () => {
      pending.resolve({ id: "late-cred" } as unknown as Credential);
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(apiPost.mock.calls.filter(([p]) => p === "/auth/mfa/passkey/login/complete")).toHaveLength(0);
    expect(screen.getByLabelText("Password")).toBeTruthy();
    expect(push).not.toHaveBeenCalled();
  });

  it("Use password instead skips the passkey ceremony from the idle email step", async () => {
    const get = mockCredentialsGet(() => Promise.reject(new Error("should not be called")));
    renderWithIntl(<Home />, { wrapper });
    fireEvent.click(await screen.findByRole("button", { name: "Use password instead" }));

    expect(await screen.findByLabelText("Password")).toBeTruthy();
    expect(get).not.toHaveBeenCalled();
    expect(apiPost.mock.calls.filter(([p]) => p === "/auth/mfa/passkey/login/begin")).toHaveLength(0);
  });

  it("keeps the TOTP fallback clickable on the second-factor passkey step while loading", async () => {
    mockCredentialsGet(() => Promise.withResolvers<Credential | null>().promise);
    renderWithIntl(<Home />, { wrapper });

    fireEvent.click(await screen.findByRole("button", { name: "Use password instead" }));
    fireEvent.change(await screen.findByLabelText("Password"), { target: { value: "secret" } });
    fireEvent.click(screen.getByRole("button", { name: "Sign in" }));

    expect(await screen.findByText("Confirm your sign-in with your passkey.")).toBeTruthy();
    const totpButton = screen.getByRole("button", { name: "Use the authenticator app instead" }) as HTMLButtonElement;
    expect(totpButton.disabled).toBe(false);
    fireEvent.click(totpButton);

    expect(await screen.findByLabelText("Verification code")).toBeTruthy();
    expect(apiPost.mock.calls.filter(([p, b]) => p === "/auth/login" && (b as Record<string, unknown>)?.passkey_assertion)).toHaveLength(0);
  });
});
