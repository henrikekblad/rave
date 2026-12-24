import { afterEach, describe, expect, it } from "vitest";
import { ONBOARDING_SHORTCUTS_KEY, ONBOARDING_SHORTCUTS_TTL_MS, rememberOnboardingShortcuts, takeOnboardingShortcuts } from "../onboardingChoice";

// The set picked on the onboarding page waits in the browser until the
// invited account is signed in, and is taken once, by that account (#250).
describe("onboarding shortcut choice", () => {
  afterEach(() => localStorage.removeItem(ONBOARDING_SHORTCUTS_KEY));

  it("is taken once", () => {
    rememberOnboardingShortcuts("thunderbird", "new@example.com", 1000);
    expect(takeOnboardingShortcuts("New@Example.com", 2000)).toBe("thunderbird");
    expect(takeOnboardingShortcuts("new@example.com", 2000)).toBeNull();
  });

  it("is only for the invited account: another one signing in neither gets it nor uses it up", () => {
    rememberOnboardingShortcuts("outlook", "new@example.com", 1000);
    expect(takeOnboardingShortcuts("other@example.com", 2000)).toBeNull();
    expect(takeOnboardingShortcuts("new@example.com", 3000)).toBe("outlook");
  });

  it("is dropped when stale, not a set, or for no account", () => {
    rememberOnboardingShortcuts("off", "new@example.com", 0);
    expect(takeOnboardingShortcuts("new@example.com", ONBOARDING_SHORTCUTS_TTL_MS + 1)).toBeNull();
    expect(localStorage.getItem(ONBOARDING_SHORTCUTS_KEY)).toBeNull();
    localStorage.setItem(ONBOARDING_SHORTCUTS_KEY, JSON.stringify({ preset: "emacs", login: "new@example.com", at: 0 }));
    expect(takeOnboardingShortcuts("new@example.com", 1)).toBeNull();
    // A choice kept before it was tied to an account is nobody's.
    localStorage.setItem(ONBOARDING_SHORTCUTS_KEY, JSON.stringify({ preset: "gmail", at: 0 }));
    expect(takeOnboardingShortcuts("other@example.com", 1)).toBeNull();
    expect(localStorage.getItem(ONBOARDING_SHORTCUTS_KEY)).toBeNull();
    localStorage.setItem(ONBOARDING_SHORTCUTS_KEY, "{");
    expect(takeOnboardingShortcuts("new@example.com", 1)).toBeNull();
    rememberOnboardingShortcuts("gmail", " ", 1);
    expect(localStorage.getItem(ONBOARDING_SHORTCUTS_KEY)).toBeNull();
  });
});
