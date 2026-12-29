import { STACK_NETWORKS } from "@/components/settings/bridgeNetworks";

/**
 * The kinds of account Settings → Accounts → + Add offers, besides chat
 * (each network a bridge serves is `chat-<network>`), with an address to
 * send from and an address sending through another server (SMTP). Every one has an entry
 * in the settings search (settingsRegistry) whose id is `addTargetId(source)`,
 * so a search for "gmail" or "whatsapp" opens the chooser at that choice.
 */
export const ADD_SOURCES = ["gmail", "microsoft", "imap", "jmap", "address", "smtp", "google", "caldav", "subscription", "immich", "rave"] as const;

/** The chat sources: every network the stack can bridge. */
export const CHAT_ADD_SOURCES = STACK_NETWORKS.map((n) => `chat-${n}`);

/** The id a settings-search entry points at to open the chooser at `source` ("setting-add" for the chooser alone). */
export const addTargetId = (source?: string) => (source ? `setting-add-${source}` : "setting-add");
