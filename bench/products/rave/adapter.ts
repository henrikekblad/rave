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

// --- The adapter ----------------------------------------------------------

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
  probes: { rowsShown, scrollInfo, blankRows, searchHit, searchCount, noSearch, noMessageOpen, messageShown },

  async signIn(page: Page, ctx: RunContext) {
    await page.goto(ctx.base + "/");
    await page.locator("#email").fill(ctx.user.login);
    await page.locator('form button[type="submit"]').click();
    await page.locator("#password").fill(ctx.password);
    const remember = page.locator("#remember");
    if (!(await remember.isChecked())) await remember.check();
    const login = page.waitForResponse((r) => r.url().endsWith("/api/auth/login") && r.request().method() === "POST");
    await page.locator('form button[type="submit"]').click();
    const body = await (await login).json();
    const accountId = body?.account?.id;
    if (!accountId) throw new Error(`sign-in failed: ${JSON.stringify(body).slice(0, 200)}`);
    await page.waitForURL(/\/mail/, { timeout: ctx.timeoutMs });
    await page.waitForFunction(rowsShown, { min: 1 }, { timeout: ctx.timeoutMs });
    return { inboxUrl: ctx.base + "/mail#/mail/INBOX", state: { accountId } };
  },

  async waitSynced(page: Page, ctx: RunContext, state: Record<string, unknown>) {
    // Rave syncs every folder into its own cache and index once signed in,
    // and reads attachment text. Done when the cache holds every message
    // Dovecot has, the index has every searched one, and no attachment is
    // waiting.
    const expected = ctx.user.messages;
    const deadline = Date.now() + Number(process.env.BENCH_SYNC_TIMEOUT_S || 7200) * 1000;
    let last = "";
    let stableSince = 0;
    let lastKey = "";
    while (Date.now() < deadline) {
      const res = await page.request.get(ctx.base + "/api/status", {
        headers: { ...API_HEADERS, "X-Active-Account": String(state.accountId) },
      });
      if (res.ok()) {
        const s = await res.json();
        const cached = s.storage?.messages_cached ?? 0;
        const indexed = s.storage?.indexed ?? 0;
        const att = s.search?.attachments ?? { messages: 0, done: 0 };
        const key = `${cached}/${indexed}/${att.done}/${att.messages}`;
        if (key !== lastKey) {
          lastKey = key;
          stableSince = Date.now();
        }
        last = `cached ${cached}/${expected}, indexed ${indexed}, attachments ${att.done}/${att.messages}`;
        ctx.log(`  sync: ${last}`);
        // Trash and Junk are cached but not searched, so not indexed.
        const toIndex = expected - (ctx.user.folders.Trash ?? 0) - (ctx.user.folders.Junk ?? 0);
        const complete = cached >= expected && indexed >= toIndex && att.done >= att.messages;
        if (complete) return last;
        // Some servers report a little less than Dovecot's count (folders
        // Rave does not sync); accept a plateau of 2 minutes above 95 %.
        if (cached >= expected * 0.95 && att.done >= att.messages && Date.now() - stableSince > 120_000) {
          return `${last} (plateau, accepted)`;
        }
      }
      await page.waitForTimeout(5000);
    }
    throw new Error(`sync did not finish: ${last}`);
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
