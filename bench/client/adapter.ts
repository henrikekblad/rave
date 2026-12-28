// What a product's adapter (bench/products/<name>/adapter.ts) gives the
// runner. The runner owns the clock (metrics.ts); an adapter only knows how
// to drive its product's UI and when a screen counts as "ready".

import type { Page } from "playwright";
import type { Probe } from "./metrics.ts";

// Adapters live outside client/ (no node_modules there): they take the
// Playwright types from here.
export type { Page };

export interface SnapshotUser {
  user: string;
  login: string;
  messages: number;
  folders: Record<string, number>;
}

export interface OpenTarget {
  user: string;
  folder: string;
  uid: number;
  message_id: string;
}

/** corpus/load-dovecot.sh's snapshot.json. */
export interface Snapshot {
  schema: string;
  source: { name: string; sha256: string | null };
  manifest_sha256: string;
  snapshot_sha256: string;
  params: { users: number; large: number; attachments: number; open_targets: number; domain: string };
  users: SnapshotUser[];
  open_targets: OpenTarget[];
}

export interface RunContext {
  base: string;
  /** The product's setup (Rave: A-D). */
  setup: string;
  user: SnapshotUser;
  password: string;
  snapshot: Snapshot;
  /** Names of the attachment pack's files (chips to wait for). */
  attachmentNames: string[];
  timeoutMs: number;
  log: (msg: string) => void;
}

/**
 * A probe call: the name of one of the adapter's probes and its argument. A
 * probe returns true once the screen is ready; a string starting with
 * "dnf:" ends the wait at once as "did not finish" with the rest as the
 * reason (a search that the product says found nothing, for example).
 */
export interface Ready {
  probe: string;
  arg?: unknown;
}

export interface SignInResult {
  /** Where the signed-in app shows the inbox (cold/warm starts load it). */
  inboxUrl: string;
  /** Anything the adapter wants back in waitSynced (account ids ...). */
  state: Record<string, unknown>;
}

export interface Adapter {
  product: string;
  /** Functions run inside the page (self-contained: no closures). */
  probes: Record<string, Probe>;
  /** Where the product listens when run.ts gets no --base-url (default http://127.0.0.1:3001). */
  defaultBase?: string;
  /** Extra Playwright context options (e.g. ignoreHTTPSErrors behind a local certificate). */
  contextOptions?: Record<string, unknown>;
  /** Extra Chromium arguments (e.g. --host-resolver-rules for a local domain). */
  launchArgs?: string[];
  /**
   * Sessions that end on their own after a while (Roundcube: 10 minutes
   * without a request): the web step signs in again (untimed) before its
   * iterations, so a cold start never lands on the sign-in page.
   */
  renewSession?: boolean;
  /**
   * Set when the product's message list cannot be scrolled through (a
   * paged list): the scroll metrics are written as "did not finish" with
   * this reason.
   */
  scrollUnsupported?: string;
  /**
   * The fixed query in the product's own search syntax (what typeSearch
   * types), when it differs; it is kept in the sample's note.
   */
  mapQuery?(query: string): string;

  /** Sign in through the web UI on a fresh page, "keep me signed in" on. */
  signIn(page: Page, ctx: RunContext): Promise<SignInResult>;
  /**
   * Wait until the server has what the user needs (sync, index). Returns a
   * note for the log, or null for a product that keeps no copy of the mail
   * (Roundcube, SnappyMail): then no server.first_sync is written.
   */
  waitSynced(page: Page, ctx: RunContext, state: Record<string, unknown>): Promise<string | null>;
  /**
   * Optional: wait until the product's own full-text index covers the
   * mailbox, for products that build one after the first sync (Rave's deep
   * indexer). Returns a note for the log.
   */
  waitIndexed?(page: Page, ctx: RunContext, state: Record<string, unknown>): Promise<string>;
  /** Optional: what a user of this setup does once synced (Rave B, D: turn the chat on). Returns a log line. */
  afterSync?(page: Page, ctx: RunContext, state: Record<string, unknown>): Promise<string>;

  /** The inbox shows its first rows (cold and warm start end here). */
  inboxReady(ctx: RunContext): Ready;

  /** Optional, untimed: make the folder's entry clickable (Nextcloud: "Show all folders"). */
  prepareFolder?(page: Page, folder: string): Promise<void>;
  /** Click the folder in the folder list (the click starts the clock). */
  clickFolder(page: Page, folder: string): Promise<void>;
  /** The folder's first rows are shown. */
  folderReady(folder: string, ctx: RunContext): Ready;
  /** CSS selector of one message row in the list (web.open_folder_visible checks these). */
  rowSelector: string;
  /**
   * The request that fetches the folder's list (web.open_folder_api). Of the
   * requests matching it after the click, the first one is taken; with no
   * match (or no function), the longest request in the window, noted as such.
   */
  isListRequest?(req: { method: string; url: string; postData: string }, folder: string, ctx: RunContext): boolean;
  /** Optional probe returning the product's animation mode as it applies it (for the log). */
  motionModeProbe?: string;

  /** Probe returning {x, y, rowHeight, viewHeight} of the open message list. */
  scrollInfo: Ready;
  /** Probe returning how many row slots of the list's viewport are blank. */
  blankRows: Ready;

  /** Leave any search and show the folder again (untimed). */
  resetView(page: Page, folder: string, ctx: RunContext): Promise<void>;
  /** Put the query in the search field; `submit` presses the key that starts the clock. */
  typeSearch(page: Page, query: string): Promise<void>;
  submitSearch(page: Page): Promise<void>;
  /** First result row shown. */
  searchFirstResult(query: string): Ready;
  /** The number of results shown. */
  searchCount(query: string): Ready;

  /** Click the target's row in its folder's list (the folder is open). */
  clickMessage(page: Page, target: OpenTarget): Promise<void>;
  /** The message's body text and its attachment chips are shown. */
  messageReady(target: OpenTarget, ctx: RunContext): Ready;
}
