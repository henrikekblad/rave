import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";

const { apiGet, assign } = vi.hoisted(() => ({ apiGet: vi.fn(), assign: vi.fn() }));
vi.mock("@/lib/api", () => ({ apiGet }));

import OnboardingPage from "../onboarding/page";
import { ONBOARDING_SHORTCUTS_KEY, takeOnboardingShortcuts } from "@/lib/shortcuts/onboardingChoice";

afterEach(() => {
  apiGet.mockReset();
  assign.mockReset();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

describe("SSO onboarding page", () => {
  it("shows the invited login and the pinned provider and starts the flow", async () => {
    window.history.replaceState(null, "", "/onboarding?token=abc&error=email_mismatch");
    vi.stubGlobal("location", { ...window.location, assign });
    apiGet.mockImplementation(async (path: string) => {
      if (path === "/auth/invitations/abc")
        return {
          valid: true,
          reason: null,
          login: "new@example.com",
          provider: { id: "idp", display_name: "Example IdP" },
        };
      throw new Error(`unexpected ${path}`);
    });
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText("Continue with your identity provider to link new@example.com.")).toBeTruthy();
    expect(await screen.findByText(/different email address/i)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Continue with Example IdP" }));
    await waitFor(() => expect(assign).toHaveBeenCalledWith("/api/auth/invitations/abc/start?provider=idp"));
    expect(apiGet).toHaveBeenCalledTimes(1);
    expect(apiGet).toHaveBeenCalledWith("/auth/invitations/abc");
  });

  it("explains an expired invitation without revealing a login and strips the token from the address bar", async () => {
    window.history.replaceState(null, "", "/onboarding?token=old");
    apiGet.mockImplementation(async (path: string) => {
      if (path === "/auth/invitations/old") return { valid: false, reason: "expired", login: null, provider: null };
      throw new Error(`unexpected ${path}`);
    });
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/expired/i)).toBeTruthy();
    expect(window.location.search).toBe("");
  });

  it("explains a provider email that was not verified", async () => {
    window.history.replaceState(null, "", "/onboarding?error=email_unverified");
    apiGet.mockImplementation(async () => {
      throw new Error("no request expected without a token");
    });
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/did not confirm your email address/i)).toBeTruthy();
  });

  it("shows the provider sign-in error from the callback", async () => {
    window.history.replaceState(null, "", "/onboarding?error=email_mismatch");
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/different email address/i)).toBeTruthy();
  });

  it("explains an already linked account", async () => {
    window.history.replaceState(null, "", "/onboarding?error=already_linked");
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/already linked to this SSO provider/i)).toBeTruthy();
  });

  it("explains that an account used since the invitation cannot be linked by it", async () => {
    window.history.replaceState(null, "", "/onboarding?error=account_used");
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/already been used, so this invitation can no longer link it/i)).toBeTruthy();
  });

  it("explains when the pinned provider is unavailable", async () => {
    window.history.replaceState(null, "", "/onboarding?token=abc");
    apiGet.mockImplementation(async (path: string) => {
      if (path === "/auth/invitations/abc") return { valid: false, reason: "provider", login: null, provider: null };
      throw new Error(`unexpected ${path}`);
    });
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/No SSO provider is available/i)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Continue with/ })).toBeNull();
  });

  it("lets the user retry the pinned provider from the callback error with the token", async () => {
    window.history.replaceState(null, "", "/onboarding?token=abc&error=email_mismatch");
    vi.stubGlobal("location", { ...window.location, assign });
    apiGet.mockImplementation(async (path: string) => {
      if (path === "/auth/invitations/abc")
        return {
          valid: true,
          reason: null,
          login: "new@example.com",
          provider: { id: "idp", display_name: "Example IdP" },
        };
      throw new Error(`unexpected ${path}`);
    });
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/different email address/i)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Continue with Example IdP" }));
    await waitFor(() => expect(assign).toHaveBeenCalledWith("/api/auth/invitations/abc/start?provider=idp"));
  });
});

describe("SSO onboarding: the shortcut set (#250)", () => {
  afterEach(() => localStorage.removeItem(ONBOARDING_SHORTCUTS_KEY));

  function invited() {
    window.history.replaceState(null, "", "/onboarding?token=abc");
    vi.stubGlobal("location", { ...window.location, assign });
    apiGet.mockImplementation(async () => ({ valid: true, reason: null, login: "new@example.com", provider: { id: "idp", display_name: "Example IdP" } }));
    renderWithIntl(<OnboardingPage />);
  }

  it("keeps the set picked until the account is signed in, and says where to change it", async () => {
    invited();
    expect(await screen.findByText(/Skip this to keep Gmail's keys/)).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: /Outlook/ }));
    expect(screen.getByText("You can change this later in Settings → Keyboard shortcuts.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Continue with Example IdP" }));
    await waitFor(() => expect(assign).toHaveBeenCalled());
    // For the invited account only.
    expect(takeOnboardingShortcuts("someone@example.com")).toBeNull();
    expect(takeOnboardingShortcuts("new@example.com")).toBe("outlook");
  });

  it("can be skipped, or the choice taken back: the default set stays", async () => {
    invited();
    fireEvent.click(await screen.findByRole("radio", { name: /Thunderbird/ }));
    fireEvent.click(screen.getByRole("button", { name: "Clear the choice" }));
    expect((screen.getByRole("radio", { name: /Thunderbird/ }) as HTMLInputElement).checked).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "Continue with Example IdP" }));
    await waitFor(() => expect(assign).toHaveBeenCalled());
    expect(localStorage.getItem(ONBOARDING_SHORTCUTS_KEY)).toBeNull();
  });

  it("is not offered when the invitation cannot be used", async () => {
    window.history.replaceState(null, "", "/onboarding?token=old");
    apiGet.mockImplementation(async () => ({ valid: false, reason: "expired", login: null, provider: null }));
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/expired/i)).toBeTruthy();
    expect(screen.queryByTestId("onboarding-shortcuts")).toBeNull();
  });
});
