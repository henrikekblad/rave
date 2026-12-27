// Rave's adapter for the client suite. Selectors come from the web app as of
// 0.27.0 (frontend/src): message rows carry data-row-uid, search hits
// data-search-hit, the search field data-search-input, the open message's
// subject data-testid="reading-subject"; views are in the URL hash
// (#/mail/<folder>[/<uid>][?q=...], lib/urlState.ts).

import type { Adapter, OpenTarget, Page, RunContext } from "../../client/adapter.ts";

const API_HEADERS = { "X-Requested-With": "XMLHttpRequest" };

// --- Probes: run inside the page, so each one is self-contained -------------

/** Rows shown: `min` rows, or fewer that already fill the list to its bottom. */
function rowsShown(arg: { min: number; folder?: string; minTopUid?: number }): boolean {
  if (arg.folder !== undefined) {
    const h = decodeURIComponent(location.hash);
    if (!h.startsWith(`#/mail/${arg.folder}`)) return false;
  }
  const rows = Array.from(document.querySelectorAll<HTMLElement>("[data-row-uid]"));
  if (!rows.length || !(rows[0].textContent || "").trim()) return false;
  if (arg.minTopUid !== undefined) {
    // Rows are absolutely placed; the top one is the newest message.
    const top = rows.reduce((a, b) => (b.getBoundingClientRect().top < a.getBoundingClientRect().top ? b : a));
    if (Number(top.dataset.rowUid) < arg.minTopUid) return false;
  }
  if (rows.length >= arg.min) return true;
  let sc: HTMLElement | null = rows[0].parentElement;
  while (sc && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  if (!sc) return false;
  const last = rows[rows.length - 1].getBoundingClientRect();
  return last.bottom >= sc.getBoundingClientRect().bottom - 2;
}

function scrollInfo(): { x: number; y: number; rowHeight: number; viewHeight: number } | null {
  const row = document.querySelector<HTMLElement>("[data-row-uid]");
  if (!row) return null;
  let sc: HTMLElement | null = row.parentElement;
  while (sc && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  if (!sc) return null;
  const r = sc.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2, rowHeight: row.getBoundingClientRect().height, viewHeight: r.height };
}

function blankRows(): number {
  const rows = Array.from(document.querySelectorAll<HTMLElement>("[data-row-uid]"));
  if (!rows.length) return -1;
  let sc: HTMLElement | null = rows[0].parentElement;
  while (sc && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  if (!sc) return -1;
  const view = sc.getBoundingClientRect();
  const h = rows[0].getBoundingClientRect().height || 1;
  const shown = rows.filter((e) => {
    const b = e.getBoundingClientRect();
    return b.bottom > view.top + 1 && b.top < view.bottom - 1 && (e.textContent || "").trim().length > 0;
  }).length;
  return Math.max(0, Math.floor(view.height / h) - shown);
}

function searchHit(): boolean {
  const hit = document.querySelector<HTMLElement>("[data-search-hit]");
  return !!hit && hit.getBoundingClientRect().height > 0 && (hit.textContent || "").trim().length > 0;
}

function searchCount(): boolean {
  const header = document.querySelector<HTMLElement>('[data-testid="search-results-header"]');
  return !!header && /\d/.test(header.textContent || "");
}

function searchCountText(): string {
  const header = document.querySelector<HTMLElement>('[data-testid="search-results-header"]');
  // The header also holds the sort menu and the query's chips: keep the count.
  const text = (header?.textContent || "").replace(/\s+/g, " ");
  return (/[\d][\d ,.]*\+?\s*results?/i.exec(text)?.[0] ?? text.slice(0, 40)).trim();
}

function folderListShown(): boolean {
  return Array.from(document.querySelectorAll("nav button span.truncate")).some((e) => (e.textContent || "").trim() === "Inbox");
}

function noSearch(): boolean {
  return !document.querySelector("[data-search-hit]") && !document.querySelector('[data-testid="search-results-header"]');
}

function noMessageOpen(): boolean {
  return !document.querySelector('[data-testid="reading-subject"]');
}

function messageShown(arg: { uid: number; names: string[] }): boolean {
  if (!location.hash.endsWith(`/${arg.uid}`)) return false;
  if (!document.querySelector('[data-testid="reading-subject"]')) return false;
  const chips = Array.from(document.querySelectorAll<HTMLElement>('button[draggable="true"]')).map((b) => b.textContent || "");
  if (!arg.names.every((n) => chips.some((c) => c.includes(n)))) return false;
  // The body: plain-text mail is a <pre>, HTML mail a same-origin iframe
  // (sandboxed without scripts); either has text.
  if (Array.from(document.querySelectorAll("pre")).some((e) => (e.textContent || "").trim().length > 0)) return true;
  return Array.from(document.querySelectorAll("iframe")).some((f) => {
    try {
      return ((f as HTMLIFrameElement).contentDocument?.body?.innerText || "").trim().length > 0;
    } catch {
      return false;
    }
  });
}

/**
 * The animation mode the list runs in: AnimatedDiv drops the rows'
 * data-testid "message-list-row-transition" when the mode is "off".
 */
function motionMode(): string {
  const row = document.querySelector("[data-row-uid]");
  if (!row) return "unknown (no rows)";
  return row.getAttribute("data-testid") === "message-list-row-transition" ? "animated rows" : "off";
}

// --- The adapter ----------------------------------------------------------

/** Poll /api/status until `check` returns a note, or BENCH_SYNC_TIMEOUT_S (default 6 h) passes (null). */
async function pollStatus(
  page: Page,
  ctx: RunContext,
  state: Record<string, unknown>,
  check: (s: any) => string | null,
  everyMs = 5000,
): Promise<string | null> {
  const deadline = Date.now() + Number(process.env.BENCH_SYNC_TIMEOUT_S || 21600) * 1000;
  let shown = "";
  while (Date.now() < deadline) {
    const res = await page.request.get(ctx.base + "/api/status", {
      headers: { ...API_HEADERS, "X-Active-Account": String(state.accountId) },
    });
    if (res.ok()) {
      const s = await res.json();
      const note = check(s);
      const line = `  status: cached ${s.storage?.messages_cached}, docs ${s.storage?.indexed}, attachments ${s.search?.attachments?.done ?? 0}/${s.search?.attachments?.messages ?? 0}, index complete ${!!s.search?.index_complete}`;
      if (line !== shown) {
        ctx.log(line);
        shown = line;
      }
      if (note !== null) return note;
    }
    await page.waitForTimeout(everyMs);
  }
  return null;
}

function folderButton(page: Page, label: string) {
  return page
    .locator("nav button")
    .filter({ has: page.locator("span.truncate", { hasText: new RegExp(`^${label}$`) }) })
    .first();
}

/** The label Rave shows for an IMAP folder name (special folders are translated). */
function folderLabel(folder: string): string {
  return folder === "INBOX" ? "Inbox" : folder;
}

const ROWS_MIN = 25;

export const adapter: Adapter = {
  product: "rave",
  probes: { rowsShown, scrollInfo, blankRows, searchHit, searchCount, searchCountText, noSearch, noMessageOpen, messageShown, motionMode },
  rowSelector: "[data-row-uid]",
  motionModeProbe: "motionMode",
  // GET /api/folders/<id>/messages?page=0&per_page=..., the list's first
  // page (the per_page=1&refresh=true call next to it only asks for news).
  isListRequest: (r) => /\/api\/folders\/[^/?]+\/messages\?/.test(r.url) && /[?&]page=0(&|$)/.test(r.url) && !/[?&]refresh=true/.test(r.url),

  async signIn(page: Page, ctx: RunContext) {
    await page.goto(ctx.base + "/");
    await page.locator("#email").fill(ctx.user.login);
    await page.locator('form button[type="submit"]').click();
    await page.locator("#password").fill(ctx.password);
    const remember = page.locator("#remember");
    if (!(await remember.isChecked())) await remember.check();
    const login = page.waitForResponse((r) => r.url().endsWith("/api/auth/login") && r.request().method() === "POST");
    await page.locator('form button[type="submit"]').click();
    const resp = await login;
    if (resp.status() === 429) throw new Error("sign-in: 429 Too Many Requests (rate limit per address)");
    const body = await resp.json();
    const accountId = body?.account?.id;
    if (!accountId) throw new Error(`sign-in failed: ${JSON.stringify(body).slice(0, 200)}`);
    // "commit", not "load": while the first sync starts the page's load event
    // can wait on slow requests; the rows below are what counts.
    await page.waitForURL(/\/mail/, { timeout: ctx.timeoutMs, waitUntil: "commit" });
    // The app is up once its folder list shows (some Enron mailboxes have
    // no inbox messages, so no rows to wait for).
    await page.waitForFunction(folderListShown, undefined, { timeout: ctx.timeoutMs });
    return { inboxUrl: ctx.base + "/mail#/mail/INBOX", state: { accountId } };
  },

  async waitSynced(page: Page, ctx: RunContext, state: Record<string, unknown>) {
    // Rave syncs every folder's headers into its own cache and index once
    // signed in: done when the cache holds every message Dovecot has and the
    // index has a document for every searched one (Trash and Junk are cached
    // but not searched). Message bodies and attachment text follow in the
    // deep indexer, newest first, 20 s of work every 40 s: that is
    // waitIndexed below.
    const expected = ctx.user.messages;
    const toIndex = expected - (ctx.user.folders.Trash ?? 0) - (ctx.user.folders.Junk ?? 0);
    let last = "";
    let stableSince = Date.now();
    let lastKey = "";
    const done = await pollStatus(page, ctx, state, (s) => {
      const cached = s.storage?.messages_cached ?? 0;
      const docs = s.storage?.indexed ?? 0;
      const key = `${cached}/${docs}`;
      if (key !== lastKey) {
        lastKey = key;
        stableSince = Date.now();
      }
      last = `cached ${cached}/${expected}, in the index ${docs}/${toIndex}`;
      if (cached >= expected && docs >= toIndex) return last;
      // Some servers report a little less than Dovecot's count (folders
      // Rave does not sync); accept a plateau of 2 minutes above 95 %.
      if (cached >= expected * 0.95 && docs >= toIndex * 0.95 && Date.now() - stableSince > 120_000) {
        return `${last} (plateau, accepted)`;
      }
      return null;
    });
    if (done === null) throw new Error(`sync did not finish: ${last}`);
    return done;
  },

  async waitIndexed(page: Page, ctx: RunContext, state: Record<string, unknown>) {
    // Rave's own index covers the mailbox: every body fetched and indexed,
    // every attachment read or given up on (/api/status search.index_complete,
    // what SERVER_SEARCH=auto goes by).
    let last = "";
    const done = await pollStatus(page, ctx, state, (s) => {
      const att = s.search?.attachments ?? { messages: 0, done: 0 };
      last = `index complete: ${!!s.search?.index_complete}, attachments ${att.done}/${att.messages}`;
      return s.search?.index_complete ? last : null;
    }, 30_000);
    if (done === null) throw new Error(`full-text index did not finish: ${last}`);
    return done;
  },

  async afterSync(page: Page, ctx: RunContext, state: Record<string, unknown>) {
    // Setups B and D: the user turns the chat on (Settings -> Chat), with no
    // network signed in (design §3, §12). Rave then keeps a Matrix client
    // for the user, which is part of what B and D measure.
    if (ctx.setup !== "B" && ctx.setup !== "D") return "no chat in this setup";
    const headers = { ...API_HEADERS, "X-Active-Account": String(state.accountId) };
    const res = await page.request.post(ctx.base + "/api/chat/connect/internal", { headers, data: {} });
    if (!res.ok()) {
      const body = (await res.text()).slice(0, 200);
      // Rave runs at most MATRIX_MAX_CLIENTS chat accounts (20 by default);
      // the bench keeps the default, so with 50 users only the first 20 get
      // the chat. That is the setup as shipped, not a failed sign-in.
      if (res.status() === 400 && /as many Matrix connections as it allows/.test(body)) {
        return `chat not on for ${ctx.user.login}: the server's MATRIX_MAX_CLIENTS (20 by default) is reached`;
      }
      throw new Error(`chat on: HTTP ${res.status()} ${body}`);
    }
    for (let i = 0; i < 60; i++) {
      const st = await page.request.get(ctx.base + "/api/chat/state", { headers });
      if (st.ok() && (await st.json()).connected) return `chat on for ${ctx.user.login}`;
      await page.waitForTimeout(1000);
    }
    throw new Error("chat on: /api/chat/state never said connected");
  },

  inboxReady: () => ({ probe: "rowsShown", arg: { min: ROWS_MIN, folder: "INBOX" } }),

  async clickFolder(page: Page, folder: string) {
    await folderButton(page, folderLabel(folder)).click();
  },

  folderReady: (folder: string, ctx: RunContext) => {
    const count = ctx.user.folders[folder] ?? 0;
    // A fresh Dovecot numbers a folder's messages 1..N oldest first, so the
    // newest (top) row of this folder has a UID close to N; a row from the
    // folder shown before cannot pass for it.
    return { probe: "rowsShown", arg: { min: ROWS_MIN, folder, minTopUid: Math.floor(count * 0.98) } };
  },

  scrollInfo: { probe: "scrollInfo" },
  blankRows: { probe: "blankRows" },

  async resetView(page: Page, folder: string, ctx: RunContext) {
    await page.evaluate((f) => {
      location.hash = `#/mail/${encodeURIComponent(f)}`;
    }, folder);
    const wait = async (what: string, fn: (a: any) => boolean, arg?: unknown) => {
      try {
        await page.waitForFunction(fn, arg, { timeout: ctx.timeoutMs });
      } catch {
        throw new Error(`reset to ${folder}: timeout waiting for ${what} (hash ${await page.evaluate(() => location.hash)})`);
      }
    };
    await wait("search left", noSearch);
    await wait(`${folder} shown`, rowsShown, { min: 1, folder });
    // On a wide screen Rave opens the folder's newest message by itself;
    // Escape closes it, so the next click opens the message from the list.
    await page.waitForTimeout(300);
    if (!(await page.evaluate(noMessageOpen))) {
      await page.keyboard.press("Escape");
      await wait("message closed", noMessageOpen);
    }
  },

  async typeSearch(page: Page, query: string) {
    const input = page.locator("[data-search-input]").first();
    await input.click();
    // One input event, then Enter at once: Enter cancels the typing debounce
    // and runs the search, so the clock covers the whole search.
    await input.fill(query);
  },

  async submitSearch(page: Page) {
    await page.locator("[data-search-input]").first().press("Enter");
  },

  searchFirstResult: () => ({ probe: "searchHit" }),
  searchCount: () => ({ probe: "searchCount" }),

  async clickMessage(page: Page, target: OpenTarget) {
    await page.locator(`[data-row-uid="${target.uid}"]`).first().click();
  },

  messageReady: (target: OpenTarget, ctx: RunContext) => ({
    probe: "messageShown",
    arg: { uid: target.uid, names: ctx.attachmentNames },
  }),
};
