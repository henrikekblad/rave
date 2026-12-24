import { render, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";

// The shortcut set picked on the onboarding page is saved to the account the
// first time the preferences load after sign-in (#250).

const { mutate, prefs } = vi.hoisted(() => ({ mutate: vi.fn(), prefs: { data: undefined as Record<string, unknown> | undefined } }));
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useDisplayPreferences: () => ({ data: prefs.data }),
  useUpdateDisplayPreferences: () => ({ mutate }),
}));
vi.mock("@/hooks/useSenderImage", () => ({ useSenderImageSettings: () => {} }));
vi.mock("@/hooks/useRelaySenders", () => ({ useRelaySenderSettings: () => {} }));
vi.mock("@/hooks/useMailSources", () => ({ useMailSourceSettings: () => {} }));
vi.mock("@/components/mail/SelectHint", () => ({ useSelectHintSync: () => {} }));

import { PreferencesLoader } from "../PreferencesLoader";
import { ONBOARDING_SHORTCUTS_KEY, rememberOnboardingShortcuts } from "@/lib/shortcuts/onboardingChoice";
import { useUiStore } from "@/stores/useUiStore";
import { useAuthStore } from "@/stores/useAuthStore";

const signedIn = (email: string) => useAuthStore.setState({ accounts: [{ id: email, email, imapHost: "", smtpHost: "" }], activeAccountId: email });

const client = new QueryClient();
const tree = () => (
  <QueryClientProvider client={client}>
    <PreferencesLoader />
  </QueryClientProvider>
);
const show = () => render(tree());

describe("PreferencesLoader: the onboarding shortcut set", () => {
  afterEach(() => {
    mutate.mockReset();
    localStorage.removeItem(ONBOARDING_SHORTCUTS_KEY);
    prefs.data = undefined;
    useAuthStore.setState({ accounts: [], activeAccountId: null });
  });

  it("saves the set picked on the onboarding page once the preferences have loaded", async () => {
    rememberOnboardingShortcuts("outlook", "new@example.com");
    signedIn("New@example.com");
    prefs.data = undefined;
    const view = show();
    expect(mutate).not.toHaveBeenCalled();
    prefs.data = { theme: "system", density: "comfortable", keyboard_shortcuts: "gmail" };
    view.rerender(tree());
    await waitFor(() => expect(mutate).toHaveBeenCalledWith({ keyboard_shortcuts: "outlook" }));
    expect(useUiStore.getState().shortcutPreset).toBe("outlook");
    expect(localStorage.getItem(ONBOARDING_SHORTCUTS_KEY)).toBeNull();
  });

  it("leaves the choice alone for another account signing in on the same browser", () => {
    rememberOnboardingShortcuts("outlook", "new@example.com");
    signedIn("other@example.com");
    prefs.data = { theme: "system", density: "comfortable", keyboard_shortcuts: "thunderbird" };
    show();
    expect(mutate).not.toHaveBeenCalled();
    expect(useUiStore.getState().shortcutPreset).toBe("thunderbird");
    expect(localStorage.getItem(ONBOARDING_SHORTCUTS_KEY)).not.toBeNull();
  });

  it("changes nothing without a choice", () => {
    prefs.data = { theme: "system", density: "comfortable", keyboard_shortcuts: "thunderbird" };
    show();
    expect(mutate).not.toHaveBeenCalled();
    expect(useUiStore.getState().shortcutPreset).toBe("thunderbird");
  });
});
