/**
 * The shortcut set picked on the onboarding page (board card #250, issue
 * #168). The page is shown before the account is signed in, so the choice
 * waits in this browser (the SSO flow comes back to it) and is saved to the
 * account, the same setting as Settings → Keyboard shortcuts, by the first
 * load of the preferences after sign-in (PreferencesLoader). No choice
 * keeps the default set.
 *
 * The choice is kept with the invited login and is taken only by that
 * account: someone else signing in on the same browser later neither gets
 * it nor uses it up.
 */
import { isShortcutPreset, type ShortcutPresetId } from "./presets";

export const ONBOARDING_SHORTCUTS_KEY = "rav-onboarding-shortcuts";
/** A choice older than this is dropped: an invitation lasts 7 days. */
export const ONBOARDING_SHORTCUTS_TTL_MS = 8 * 24 * 3600 * 1000;

const sameLogin = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** Keep the set picked on the onboarding page for `login` (the invited account) until it is signed in. */
export function rememberOnboardingShortcuts(preset: ShortcutPresetId, login: string, now = Date.now()): void {
  if (!login.trim()) return;
  try {
    localStorage.setItem(ONBOARDING_SHORTCUTS_KEY, JSON.stringify({ preset, login, at: now }));
  } catch {
    // Storage blocked: the default set stays, and Settings can change it.
  }
}

/**
 * The set picked on the onboarding page for `login` (the signed-in
 * account), once (it is forgotten here); null without one, when stale, or
 * when it was picked for another login (then it is left for that one).
 */
export function takeOnboardingShortcuts(login: string, now = Date.now()): ShortcutPresetId | null {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(ONBOARDING_SHORTCUTS_KEY);
  } catch {
    return null;
  }
  if (!raw) return null;
  let v: { preset?: unknown; login?: unknown; at?: unknown };
  try {
    v = JSON.parse(raw) as typeof v;
  } catch {
    v = {};
  }
  const valid = isShortcutPreset(v.preset) && typeof v.login === "string" && typeof v.at === "number" && now - v.at <= ONBOARDING_SHORTCUTS_TTL_MS;
  // Another account's choice stays for it; anything else is used up or dropped.
  if (valid && !sameLogin(v.login as string, login)) return null;
  try {
    localStorage.removeItem(ONBOARDING_SHORTCUTS_KEY);
  } catch {
    // Taken all the same.
  }
  return valid ? (v.preset as ShortcutPresetId) : null;
}
