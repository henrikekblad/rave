"use client";

import { useServerCapability } from "@/hooks/usePgp";
import { useChatSettingsShown } from "@/hooks/useChat";
import { isNativeApp } from "@/lib/nativeBridge";
import type { SettingsRequirement } from "@/lib/settingsRegistry";
import { useAuthStore } from "@/stores/useAuthStore";

type Met = Record<Exclude<SettingsRequirement, "chat">, boolean>;

/** The requirements the server's capabilities and the account answer (all but chat, which asks the chat server). */
function useCapabilityRequirements(): Met {
  const pgp = useServerCapability("pgp");
  const passwordChange = useServerCapability("password_change", false);
  const fetchAccounts = useServerCapability("fetch_accounts", false);
  const identitySmtp = useServerCapability("identity_smtp", false);
  const adminCapable = useServerCapability("admin", false);
  const mcp = useServerCapability("mcp", false);
  const webhooks = useServerCapability("webhooks", false);
  const filesWebdav = useServerCapability("files_webdav", false);
  const calendarDav = useServerCapability("calendar_dav", false);
  const contactsDav = useServerCapability("contacts_dav", false);
  const notebook = useServerCapability("notebook", false);
  const filesSharing = useServerCapability("files_sharing", false);
  const publicLinks = useServerCapability("files_public_links", false);
  const files = useServerCapability("files", false);
  const demo = useServerCapability("demo", false);
  const calendarBooking = useServerCapability("calendar_booking", false);
  const translate = useServerCapability("translate", false);
  const isAdmin = useAuthStore((s) => s.accounts.find((a) => a.id === s.activeAccountId)?.isAdmin ?? false);
  // Mail from a file: part of other accounts, and never in the demo (its routes are hidden there).
  const mailFiles = fetchAccounts && !demo;
  return {
    pgp,
    password_change: passwordChange,
    fetch_accounts: fetchAccounts,
    identity_smtp: identitySmtp,
    admin: adminCapable && isAdmin,
    browser: !isNativeApp(),
    mcp,
    webhooks,
    files_webdav: filesWebdav,
    calendar_dav: calendarDav,
    contacts_dav: contactsDav,
    notebook,
    files_sharing: filesSharing,
    public_links: publicLinks,
    files,
    mail_files: mailFiles,
    takeout: mailFiles || files,
    calendar_booking: calendarBooking,
    translate,
  };
}

/** Whether this server and account have what a settings tab or setting needs (see SettingsRequirement). */
export function useSettingsRequirements(): (r: SettingsRequirement) => boolean {
  const met = useCapabilityRequirements();
  const chat = useChatSettingsShown();
  return (r: SettingsRequirement) => (r === "chat" ? chat : met[r]);
}

/**
 * As `useSettingsRequirements`, for what imports and exports need (never
 * chat): without asking the chat server, so a feature's settings tab that
 * lists its imports does not load chat state.
 */
export function useImportRequirements(): (r: SettingsRequirement) => boolean {
  const met = useCapabilityRequirements();
  return (r: SettingsRequirement) => (r === "chat" ? false : met[r]);
}
