import { screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import { renderWithIntl } from "@/test/intl";

const { apiGet, assign } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  assign: vi.fn(),
}));

vi.mock("next/navigation", () => ({ useRouter: () => ({ replace: vi.fn(), push: vi.fn() }) }));
vi.mock("@/lib/api", () => ({
  apiPost: vi.fn(),
  apiGet,
  fetchAccounts: vi.fn(async () => ({ accounts: [] })),
}));
vi.mock("@/hooks/useUrlSync", () => ({ applyViewFromHash: vi.fn() }));
vi.mock("@/lib/persistCache", () => ({ dropCache: vi.fn() }));
vi.mock("@/lib/webauthn", () => ({
  webauthnAvailable: () => false,
  prepareRequestOptions: (o: unknown) => o,
  serializeAssertion: (c: unknown) => c,
  answerSecondFactor: vi.fn(),
}));

import Home from "../page";

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>;
}

afterEach(() => {
  vi.unstubAllGlobals();
  apiGet.mockReset();
  assign.mockReset();
  window.history.replaceState(null, "", "/");
});

function server(providers: Array<{ id: string; display_name: string }>) {
  apiGet.mockImplementation(async (path: string) => {
    if (path === "/health") return { capabilities: [] };
    if (path === "/auth/providers") return { providers, ssoOnly: true, ssoOnlyOverride: false };
    throw new Error(`unexpected ${path}`);
  });
}

describe("SSO-only sign-in page", () => {
  it("skips the login form and redirects to the only provider", async () => {
    vi.stubGlobal("location", { ...window.location, assign });
    server([{ id: "idp", display_name: "Example IdP" }]);
    renderWithIntl(<Home />, { wrapper });
    await waitFor(() => expect(assign).toHaveBeenCalledWith("/api/auth/oidc/idp/start"));
    expect(screen.queryByLabelText("Email address")).toBeNull();
  });

  it("shows only a provider choice when several are enabled", async () => {
    vi.stubGlobal("location", { ...window.location, assign });
    server([
      { id: "idp-a", display_name: "IdP A" },
      { id: "idp-b", display_name: "IdP B" },
    ]);
    renderWithIntl(<Home />, { wrapper });
    expect(await screen.findByRole("button", { name: "Continue with IdP A" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Continue with IdP B" })).toBeTruthy();
    expect(screen.queryByLabelText("Email address")).toBeNull();
    expect(assign).not.toHaveBeenCalled();
  });

  it("shows a signed-out page after signing out instead of signing straight back in", async () => {
    window.history.replaceState(null, "", "/?signed_out=1");
    vi.stubGlobal("location", { ...window.location, assign });
    server([{ id: "idp", display_name: "Example IdP" }]);
    renderWithIntl(<Home />, { wrapper });
    expect(await screen.findByText("You are signed out")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Continue with Example IdP" })).toBeTruthy();
    expect(screen.queryByLabelText("Email address")).toBeNull();
    expect(assign).not.toHaveBeenCalled();
  });
});
