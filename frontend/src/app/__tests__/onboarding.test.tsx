import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";

const { apiGet, assign } = vi.hoisted(() => ({ apiGet: vi.fn(), assign: vi.fn() }));
vi.mock("@/lib/api", () => ({ apiGet }));

import OnboardingPage from "../onboarding/page";

afterEach(() => {
  apiGet.mockReset();
  assign.mockReset();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

describe("SSO onboarding page", () => {
  it("shows the invited login and starts the provider flow", async () => {
    window.history.replaceState(null, "", "/onboarding?token=abc");
    vi.stubGlobal("location", { ...window.location, assign });
    apiGet.mockImplementation(async (path: string) => {
      if (path === "/auth/invitations/abc") return { valid: true, reason: null, login: "new@example.com" };
      if (path === "/auth/providers") return { providers: [{ id: "idp", display_name: "Example IdP" }] };
      throw new Error(`unexpected ${path}`);
    });
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText("Continue with your identity provider to link new@example.com.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Continue with Example IdP" }));
    await waitFor(() => expect(assign).toHaveBeenCalledWith("/api/auth/invitations/abc/start?provider=idp"));
  });

  it("explains an expired invitation", async () => {
    window.history.replaceState(null, "", "/onboarding?token=old");
    apiGet.mockImplementation(async (path: string) => {
      if (path === "/auth/invitations/old") return { valid: false, reason: "expired", login: "new@example.com" };
      if (path === "/auth/providers") return { providers: [] };
      throw new Error(`unexpected ${path}`);
    });
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/expired/i)).toBeTruthy();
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

  it("lets the user retry a provider from the callback error with the token", async () => {
    window.history.replaceState(null, "", "/onboarding?token=abc&error=email_mismatch");
    vi.stubGlobal("location", { ...window.location, assign });
    apiGet.mockImplementation(async (path: string) => {
      if (path === "/auth/invitations/abc") return { valid: true, reason: null, login: "new@example.com" };
      if (path === "/auth/providers") return { providers: [{ id: "idp", display_name: "Example IdP" }] };
      throw new Error(`unexpected ${path}`);
    });
    renderWithIntl(<OnboardingPage />);
    expect(await screen.findByText(/different email address/i)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Continue with Example IdP" }));
    await waitFor(() => expect(assign).toHaveBeenCalledWith("/api/auth/invitations/abc/start?provider=idp"));
  });
});
