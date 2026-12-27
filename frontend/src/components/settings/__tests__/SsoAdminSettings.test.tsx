import { fireEvent, render, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";

const { apiGet } = vi.hoisted(() => ({ apiGet: vi.fn() }));

vi.mock("@/lib/api", () => ({
  apiGet,
  apiPost: vi.fn(),
  apiPut: vi.fn(),
  apiDelete: vi.fn(),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: () => true }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

import { SsoAdminSettings } from "../SsoSettingsCard";
import { useAuthStore } from "@/stores/useAuthStore";

function wrapper({ children }: { children: ReactNode }) {
  return (
    <QueryClientProvider
      client={
        new QueryClient({ defaultOptions: { queries: { retry: false } } })
      }
    >
      {children}
    </QueryClientProvider>
  );
}

beforeEach(() => {
  useAuthStore.setState({
    accounts: [
      {
        id: "1",
        email: "alice@example.com",
        imapHost: "",
        smtpHost: "",
        isAdmin: true,
      },
    ],
    activeAccountId: "1",
  });
  apiGet.mockImplementation(async (path: string) => {
    if (path === "/admin/sso/providers")
      return { providers: [], suggestedRedirectUriTemplate: null };
    if (path === "/admin/sso/policy")
      return {
        ssoOnly: false,
        active: false,
        override: false,
        canEnable: false,
        currentSessionOidc: false,
        currentAdminQualified: false,
        qualifyingAdmins: 0,
        enabledProviders: 0,
        publicUrlConfigured: true,
        directoryConfigured: true,
        mailboxConfigured: true,
        unlinkedAdmins: [],
        unlinkedUsers: [],
      };
    throw new Error(`unexpected ${path}`);
  });
});

afterEach(() => {
  apiGet.mockReset();
  useAuthStore.setState({ accounts: [], activeAccountId: null });
});

describe("Settings → Security → SSO providers", () => {
  it("shows the redirect URI hint as text, with the provider id once one is typed", async () => {
    render(<SsoAdminSettings />, { wrapper });
    const add = await screen.findByRole("button", { name: "Add provider" });
    await vi.waitFor(() =>
      expect((add as HTMLButtonElement).disabled).toBe(false),
    );
    fireEvent.click(add);

    expect(
      screen.queryByText("settings.security.sso.redirectUriHint"),
    ).toBeNull();
    expect(
      screen.getByText(/\/api\/auth\/oidc\/\{provider\}\/callback/),
    ).toBeTruthy();

    fireEvent.change(screen.getByLabelText("Provider ID"), {
      target: { value: "Keycloak" },
    });
    expect(
      screen.getByText(/\/api\/auth\/oidc\/keycloak\/callback/),
    ).toBeTruthy();
  });
});
