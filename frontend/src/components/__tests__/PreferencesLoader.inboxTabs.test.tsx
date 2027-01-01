import { render } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";

// The split inbox's tabs are cached in the browser so a reload lists the
// right tab at once; tabs cached for another account on a shared browser
// are not used for the one signing in until its preferences have loaded.

const { prefs } = vi.hoisted(() => ({ prefs: { data: undefined as Record<string, unknown> | undefined } }));
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useDisplayPreferences: () => ({ data: prefs.data }),
  useUpdateDisplayPreferences: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/hooks/useSenderImage", () => ({ useSenderImageSettings: () => {} }));
vi.mock("@/hooks/useRelaySenders", () => ({ useRelaySenderSettings: () => {} }));
vi.mock("@/hooks/useMailSources", () => ({ useMailSourceSettings: () => {} }));
vi.mock("@/components/mail/SelectHint", () => ({ useSelectHintSync: () => {} }));

import { PreferencesLoader } from "../PreferencesLoader";
import { useUiStore } from "@/stores/useUiStore";
import { useAuthStore } from "@/stores/useAuthStore";

const client = new QueryClient();
const tree = () => (
  <QueryClientProvider client={client}>
    <PreferencesLoader />
  </QueryClientProvider>
);
const signedIn = (email: string) => useAuthStore.setState({ accounts: [{ id: email, email, imapHost: "", smtpHost: "" }], activeAccountId: email });
const cached = () => JSON.parse(localStorage.getItem("rav-ui-settings") ?? "{}") as { inboxTabs?: unknown; inboxTabsFor?: unknown };

describe("PreferencesLoader: cached inbox tabs", () => {
  afterEach(() => {
    prefs.data = undefined;
    useAuthStore.setState({ accounts: [], activeAccountId: null });
    useUiStore.setState({ inboxTabs: null, inboxView: null });
    localStorage.removeItem("rav-ui-settings");
  });

  it("keeps the account's own tabs from the last visit, and drops another account's until its preferences load", () => {
    signedIn("alice@example.com");
    prefs.data = { theme: "system", density: "comfortable", split_inbox: true, inbox_tabs: "promotions,social" };
    const first = render(tree());
    expect(useUiStore.getState().inboxTabs).toEqual(["promotions", "social"]);
    expect(cached()).toMatchObject({ inboxTabs: ["promotions", "social"], inboxTabsFor: "alice@example.com" });
    first.unmount();

    // Alice again (a reload): her tabs at once, before the preferences.
    prefs.data = undefined;
    const again = render(tree());
    expect(useUiStore.getState().inboxTabs).toEqual(["promotions", "social"]);
    again.unmount();

    // Bob on the same browser: no tabs until his own preferences say.
    signedIn("bob@example.com");
    const view = render(tree());
    expect(useUiStore.getState().inboxTabs).toBeNull();
    prefs.data = { theme: "system", density: "comfortable", split_inbox: true, inbox_tabs: "updates" };
    view.rerender(tree());
    expect(useUiStore.getState().inboxTabs).toEqual(["updates"]);
    expect(cached()).toMatchObject({ inboxTabs: ["updates"], inboxTabsFor: "bob@example.com" });
  });

  it("turns the tabs off for an inbox type other than Default, as Gmail does, and back on for Default", () => {
    signedIn("alice@example.com");
    prefs.data = { theme: "system", density: "comfortable", split_inbox: true, inbox_tabs: "promotions", inbox_type: "unread" };
    const view = render(tree());
    expect(useUiStore.getState().inboxTabs).toBeNull();
    expect(useUiStore.getState().inboxView).toEqual({ type: "unread", sections: [] });
    // Sections without any: the inbox as usual, with its tabs.
    prefs.data = { ...prefs.data, inbox_type: "sections", inbox_sections: [] };
    view.rerender(tree());
    expect(useUiStore.getState().inboxView).toBeNull();
    expect(useUiStore.getState().inboxTabs).toEqual(["promotions"]);
    prefs.data = { ...prefs.data, inbox_sections: [{ kind: "tag", id: "t1", name: "" }] };
    view.rerender(tree());
    expect(useUiStore.getState().inboxView).toEqual({ type: "sections", sections: [{ kind: "tag", id: "t1", name: "" }] });
    expect(useUiStore.getState().inboxTabs).toBeNull();
    prefs.data = { ...prefs.data, inbox_type: "default" };
    view.rerender(tree());
    expect(useUiStore.getState().inboxView).toBeNull();
    expect(useUiStore.getState().inboxTabs).toEqual(["promotions"]);
  });
});
