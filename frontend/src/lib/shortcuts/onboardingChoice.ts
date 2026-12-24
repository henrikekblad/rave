/**
 * The shortcut set picked on the onboarding page (board card #250, issue
 * #168). The page is shown before the account is signed in, so the choice
 * waits in this browser (the SSO flow comes back to it) and is saved to the
 * account, the same setting as Settings → Keyboard shortcuts, by the first
 * load of the preferences after sign-in (PreferencesLoader). No choice
 * keeps the default set.
 */
import { isShortcutPreset, type ShortcutPresetId } from "./presets";

export const ONBOARDING_SHORTCUTS_KEY = "rav-onboarding-shortcuts";
/** A choice older than this is dropped: an invitation lasts 7 days. */
export const ONBOARDING_SHORTCUTS_TTL_MS = 8 * 24 * 3600 * 1000;

/** Keep the set picked on the onboarding page until the account is signed in. */
export function rememberOnboardingShortcuts(preset: ShortcutPresetId, now = Date.now()): void {
  try {
    localStorage.setItem(ONBOARDING_SHORTCUTS_KEY, JSON.stringify({ preset, at: now }));
  } catch {
    // Storage blocked: the default set stays, and Settings can change it.
  }
}

/** The set picked on the onboarding page, once (it is forgotten here); null without one or when stale. */
export function takeOnboardingShortcuts(now = Date.now()): ShortcutPresetId | null {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(ONBOARDING_SHORTCUTS_KEY);
    if (raw !== null) localStorage.removeItem(ONBOARDING_SHORTCUTS_KEY);
  } catch {
    return null;
  }
  if (!raw) return null;
  try {
    const v = JSON.parse(raw) as { preset?: unknown; at?: unknown };
    if (!isShortcutPreset(v.preset) || typeof v.at !== "number" || now - v.at > ONBOARDING_SHORTCUTS_TTL_MS) return null;
    return v.preset;
  } catch {
    return null;
  }
}
