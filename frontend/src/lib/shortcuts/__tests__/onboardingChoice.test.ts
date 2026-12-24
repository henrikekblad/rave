import { afterEach, describe, expect, it } from "vitest";
import { ONBOARDING_SHORTCUTS_KEY, ONBOARDING_SHORTCUTS_TTL_MS, rememberOnboardingShortcuts, takeOnboardingShortcuts } from "../onboardingChoice";

// The set picked on the onboarding page waits in the browser until the
// account is signed in, and is taken once (#250).
describe("onboarding shortcut choice", () => {
  afterEach(() => localStorage.removeItem(ONBOARDING_SHORTCUTS_KEY));

  it("is taken once", () => {
    rememberOnboardingShortcuts("thunderbird", 1000);
    expect(takeOnboardingShortcuts(2000)).toBe("thunderbird");
    expect(takeOnboardingShortcuts(2000)).toBeNull();
  });

  it("is dropped when stale or not a set", () => {
    rememberOnboardingShortcuts("off", 0);
    expect(takeOnboardingShortcuts(ONBOARDING_SHORTCUTS_TTL_MS + 1)).toBeNull();
    expect(localStorage.getItem(ONBOARDING_SHORTCUTS_KEY)).toBeNull();
    localStorage.setItem(ONBOARDING_SHORTCUTS_KEY, JSON.stringify({ preset: "emacs", at: 0 }));
    expect(takeOnboardingShortcuts(1)).toBeNull();
    localStorage.setItem(ONBOARDING_SHORTCUTS_KEY, "{");
    expect(takeOnboardingShortcuts(1)).toBeNull();
  });
});
