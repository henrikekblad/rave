// Nextcloud's adapter for the client suite: the Mail app (5.13) in Nextcloud
// 35 from AIO, as provisioned by setup.sh. Nextcloud Mail keeps its own copy
// of the message headers in Nextcloud's database: when Mail is opened, its
// web app asks for the first page of every folder, and the server then
// syncs each folder from Dovecot (the "Indexing your messages" state). So
// the first sync here is: open Mail and wait until the database holds every
// message of every folder. Mail has no API that tells how far that is, so
// this adapter reads it from the database (docker exec into AIO's
// PostgreSQL); the client therefore runs on the bench host, as by default.
//
// Nextcloud is served by the reverse proxy (proxy.yml) on its domain with a
// local certificate: the browser maps the domain to 127.0.0.1 and accepts
// the certificate. Views: /apps/mail/box/<mailbox id>[/thread/<message id>];
// message rows are <li class="envelope" data-envelope-id="<message id>">
// (database ids, not IMAP UIDs). The list loads more rows as it is scrolled.

import { execFileSync } from "node:child_process";
import type { Adapter, OpenTarget, Page, RunContext } from "../../client/adapter.ts";

const DOMAIN = process.env.BENCH_NC_DOMAIN || "nextcloud.bench.test";

// --- The database (sync state and ids) ------------------------------------

/** One query on AIO's database; rows of "|"-separated fields. */
function sql(query: string): string[][] {
  const out = execFileSync(
    "docker",
    ["exec", "nextcloud-aio-database", "sh", "-c", 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -At -F "|" -c "$0"', query],
    { stdio: ["ignore", "pipe", "pipe"] },
  ).toString();
  return out
    .split("\n")
    .filter((l) => l.length)
    .map((l) => l.split("|"));
}

const quote = (s: string) => `'${s.replace(/'/g, "''")}'`;

/** The user's Mail account and its mailboxes (name -> id), once Mail has provisioned them. */
function boxesOf(user: string): { accountId: number; boxes: Record<string, number> } | null {
  const acc = sql(`select id from oc_mail_accounts where user_id = ${quote(user)} order by id limit 1`);
  if (!acc.length) return null;
  const accountId = Number(acc[0][0]);
  const boxes: Record<string, number> = {};
  for (const [id, name] of sql(`select id, name from oc_mail_mailboxes where account_id = ${accountId}`)) boxes[name] = Number(id);
  return boxes.INBOX ? { accountId, boxes } : null;
}

const boxCache: Record<string, { accountId: number; boxes: Record<string, number> }> = {};
function boxes(user: string): Record<string, number> {
  if (!boxCache[user]) {
    const b = boxesOf(user);
    if (!b) throw new Error(`no Mail account for ${user} yet`);
    boxCache[user] = b;
  }
  return boxCache[user].boxes;
}

/** Messages in Mail's database per mailbox name. */
function cachedCounts(accountId: number): Record<string, number> {
  const out: Record<string, number> = {};
  for (const [name, n] of sql(
    `select b.name, count(m.id) from oc_mail_mailboxes b left join oc_mail_messages m on m.mailbox_id = b.id where b.account_id = ${accountId} group by b.name`,
  ))
    out[name] = Number(n);
  return out;
}

// --- Probes: run inside the page, so each one is self-contained -------------

/** Rows of mailbox `box` shown: `min` rows, or fewer that already fill the list to its bottom. */
function rowsShown(arg: { min: number; box: number }): boolean {
  if (!location.pathname.replace(/\/$/, "").endsWith(`/box/${arg.box}`)) return false;
  const rows = Array.from(document.querySelectorAll<HTMLElement>("li.envelope")).filter((r) =>
    (r.querySelector("a")?.getAttribute("href") || "").includes(`/box/${arg.box}/`),
  );
  if (!rows.length || !(rows[0].textContent || "").trim()) return false;
  if (rows.length >= arg.min) return true;
  let sc: HTMLElement | null = rows[0].parentElement;
  while (sc && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  if (!sc) return false;
  const last = rows[rows.length - 1].getBoundingClientRect();
  return last.bottom >= sc.getBoundingClientRect().bottom - 2;
}

function scrollInfo(): { x: number; y: number; rowHeight: number; viewHeight: number } | null {
  const row = document.querySelector<HTMLElement>("li.envelope");
  if (!row) return null;
  let sc: HTMLElement | null = row.parentElement;
  while (sc && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  if (!sc) return null;
  const r = sc.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2, rowHeight: row.getBoundingClientRect().height, viewHeight: r.height };
}

function blankRows(): number {
  const rows = Array.from(document.querySelectorAll<HTMLElement>("li.envelope"));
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

/**
 * The search's answer is shown: Mail's request with the filter has its
 * response, and the rows are those of the result (typeSearch marked the rows
 * shown before it). Mail also starts the search a moment after typing
 * stops; the request may start just before the Enter that starts the clock.
 */
function searchHit(): boolean | string {
  const t0 = (window as any).__bench?.t0;
  if (t0 == null) return false;
  const done = (performance.getEntriesByType("resource") as PerformanceResourceTiming[]).find(
    (e) => e.name.includes("/apps/mail/api/messages") && e.name.includes("filter=") && e.responseEnd > 0,
  );
  if (!done) return false;
  const rows = Array.from(document.querySelectorAll<HTMLElement>("li.envelope"));
  if (rows.some((r) => !r.hasAttribute("data-bench-old") && (r.textContent || "").trim())) return true;
  // Vue may keep a row element that is in both lists: after a moment, the
  // rows shown are the result's.
  if (rows.length && performance.now() - done.responseEnd > 100) return true;
  if (!rows.length && performance.now() - done.responseEnd > 100) {
    return "dnf: no results in Nextcloud Mail's default search scope (sender, recipients and subject, this folder)";
  }
  return false;
}

function searchCount(): string {
  return "dnf: Nextcloud Mail shows no result count for a search";
}

function searchCountText(): string {
  return `${document.querySelectorAll("li.envelope").length} rows shown`;
}

/** The thread view shows the message: its body text and every attachment. */
function messageShown(arg: { id: number; names: string[] }): boolean {
  if (!location.pathname.endsWith(`/thread/${arg.id}`)) return false;
  const body = document.querySelector<HTMLElement>(".mail-message-body");
  let text = (body?.innerText || "").trim();
  if (!text) {
    // HTML mail is shown in an iframe of the same origin.
    for (const f of Array.from(document.querySelectorAll<HTMLIFrameElement>("iframe"))) {
      try {
        text = (f.contentDocument?.body?.innerText || "").trim();
      } catch {}
      if (text) break;
    }
  }
  if (!text) return false;
  const atts = Array.from(document.querySelectorAll<HTMLElement>(".attachment .attachment-name")).map((e) => e.textContent || "");
  return arg.names.every((n) => atts.some((a) => a.includes(n)));
}

function mailShown(): boolean {
  return !!document.querySelector(".app-navigation-entry a[title='Inbox']") || !!document.querySelector("li.envelope");
}

// --- The adapter ----------------------------------------------------------

function folderTitle(folder: string): string {
  return folder === "INBOX" ? "Inbox" : folder;
}

async function showAllFolders(page: Page): Promise<void> {
  const more = page.getByText("Show all folders", { exact: true });
  if (await more.count()) {
    await more.first().click();
    await page.waitForTimeout(200);
  }
}

const ROWS_MIN = 25;

export const adapter: Adapter = {
  product: "nextcloud",
  defaultBase: `https://${DOMAIN}`,
  contextOptions: { ignoreHTTPSErrors: true },
  launchArgs: [`--host-resolver-rules=MAP ${DOMAIN} 127.0.0.1`],
  probes: { rowsShown, scrollInfo, blankRows, searchHit, searchCount, searchCountText, messageShown, mailShown },
  rowSelector: "li.envelope",
  // GET /apps/mail/api/messages?mailboxId=<box>&limit=..., the envelopes.
  isListRequest: (r, folder, ctx) =>
    /\/apps\/mail\/api\/messages\?/.test(r.url) && new URL(r.url).searchParams.get("mailboxId") === String(boxes(ctx.user.user)[folder]),

  async signIn(page: Page, ctx: RunContext) {
    const user = ctx.user.user;
    await page.goto(ctx.base + "/login");
    await page.locator("#user").fill(user);
    await page.locator("#password").fill(ctx.password);
    const remember = page.locator("#rememberme");
    if ((await remember.count()) && !(await remember.isChecked())) await remember.check({ force: true });
    await Promise.all([
      page.waitForURL(/\/apps\//, { timeout: ctx.timeoutMs, waitUntil: "commit" }),
      page.locator('form button[type="submit"]').first().click(),
    ]);
    // Opening Mail provisions the user's account (setup.sh) and starts the sync.
    await page.goto(ctx.base + "/apps/mail/", { waitUntil: "commit" });
    await page.waitForFunction(mailShown, undefined, { timeout: ctx.timeoutMs });
    let info = null;
    for (let i = 0; i < 60 && !info; i++) {
      info = boxesOf(user);
      if (!info) await page.waitForTimeout(1000);
    }
    if (!info) throw new Error(`sign-in: Mail provisioned no account for ${user}`);
    boxCache[user] = info;
    return { inboxUrl: `${ctx.base}/apps/mail/box/${info.boxes.INBOX}`, state: { accountId: info.accountId } };
  },

  async waitSynced(page: Page, ctx: RunContext, state: Record<string, unknown>) {
    // Mail syncs the inbox, Sent and Trash in the background; any other
    // folder is synced when it is first opened (ImapToDbSynchronizer). So the
    // client opens every folder of the mailbox once, as a user going through
    // them would, largest last, and waits until Mail's database holds all of
    // its messages before the next. The whole time is the first sync.
    const expected = ctx.user.folders;
    const accountId = Number(state.accountId);
    const total = Object.values(expected).reduce((a, b) => a + b, 0);
    const deadline = Date.now() + Number(process.env.BENCH_SYNC_TIMEOUT_S || 21600) * 1000;
    const all = boxes(ctx.user.user);
    const order = Object.keys(expected)
      .filter((f) => all[f] !== undefined)
      .sort((a, b) => expected[a] - expected[b]);
    const status = () => {
      const have = cachedCounts(accountId);
      const cached = Object.keys(expected).reduce((a, f) => a + Math.min(have[f] ?? 0, expected[f]), 0);
      const done = Object.keys(expected).filter((f) => (have[f] ?? 0) >= expected[f]).length;
      return { have, cached, line: `cached ${cached}/${total}, folders complete ${done}/${Object.keys(expected).length}` };
    };
    for (const folder of order) {
      let st = status();
      if ((st.have[folder] ?? 0) >= expected[folder]) continue;
      await showAllFolders(page);
      await page.locator(`.app-navigation-entry a[title="${folderTitle(folder)}"]`).first().click();
      let lastN = -1;
      let stableSince = Date.now();
      for (;;) {
        if (Date.now() > deadline) throw new Error(`sync did not finish: ${st.line}`);
        await page.waitForTimeout(expected[folder] > 1000 ? 3000 : 1000);
        st = status();
        const n = st.have[folder] ?? 0;
        if (n >= expected[folder]) break;
        if (n !== lastN) {
          lastN = n;
          stableSince = Date.now();
        } else if (Date.now() - stableSince > 120_000) {
          // Stuck: open the folder again (a reload asks Mail to sync it again).
          ctx.log(`  ${folder}: ${n}/${expected[folder]} for 2 minutes; opening it again`);
          await page.goto(`${ctx.base}/apps/mail/box/${all[folder]}`, { waitUntil: "commit" });
          stableSince = Date.now();
        }
      }
      ctx.log(`  ${folder} synced; ${st.line}`);
    }
    return status().line;
  },

  inboxReady: (ctx: RunContext) => ({ probe: "rowsShown", arg: { min: ROWS_MIN, box: boxes(ctx.user.user).INBOX } }),

  async prepareFolder(page: Page) {
    await showAllFolders(page);
  },

  async clickFolder(page: Page, folder: string) {
    await page.locator(`.app-navigation-entry a[title="${folderTitle(folder)}"]`).first().click();
  },

  folderReady: (folder: string, ctx: RunContext) => ({
    probe: "rowsShown",
    arg: { min: ROWS_MIN, box: boxes(ctx.user.user)[folder] },
  }),

  scrollInfo: { probe: "scrollInfo" },
  blankRows: { probe: "blankRows" },

  async resetView(page: Page, folder: string, ctx: RunContext) {
    const box = boxes(ctx.user.user)[folder];
    const input = page.locator(".search-messages--input").first();
    if ((await input.count()) && (await input.inputValue())) {
      // After a search, clearing the field or switching folders leaves the
      // list empty: open the folder again with a reload (untimed).
      await page.goto(`${ctx.base}/apps/mail/box/${box}`, { waitUntil: "commit" });
    } else if (!(await page.evaluate((b) => location.pathname.replace(/\/$/, "").endsWith(`/box/${b}`), box))) {
      await showAllFolders(page);
      await page.locator(`.app-navigation-entry a[title="${folderTitle(folder)}"]`).first().click();
    }
    try {
      await page.waitForFunction(rowsShown, { min: 1, box }, { timeout: ctx.timeoutMs });
    } catch {
      throw new Error(`reset to ${folder}: timeout`);
    }
  },

  async typeSearch(page: Page, query: string) {
    await page.evaluate(() => {
      document.querySelectorAll("li.envelope").forEach((r) => r.setAttribute("data-bench-old", ""));
      // Mail makes many requests (a page of every folder on start): with the
      // resource timing buffer full (250 entries) the search's would be lost.
      performance.clearResourceTimings();
      performance.setResourceTimingBufferSize(2000);
    });
    const input = page.locator(".search-messages--input").first();
    await input.click();
    await input.fill(query);
  },

  async submitSearch(page: Page) {
    await page.locator(".search-messages--input").first().press("Enter");
  },

  searchFirstResult: () => ({ probe: "searchHit" }),
  searchCount: () => ({ probe: "searchCount" }),

  async clickMessage(page: Page, target: OpenTarget) {
    const id = messageId(target);
    await page.locator(`li.envelope[data-envelope-id="${id}"]`).first().click();
  },

  messageReady: (target: OpenTarget, ctx: RunContext) => ({
    probe: "messageShown",
    arg: { id: messageId(target), names: ctx.attachmentNames },
  }),
};

const idCache = new Map<string, number>();
/** Mail's database id of an IMAP message. */
function messageId(target: OpenTarget): number {
  const key = `${target.user}/${target.folder}/${target.uid}`;
  if (!idCache.has(key)) {
    const box = boxes(target.user)[target.folder];
    const rows = sql(`select id from oc_mail_messages where mailbox_id = ${box} and uid = ${Number(target.uid)}`);
    if (!rows.length) throw new Error(`message ${key} is not in Mail's database`);
    idCache.set(key, Number(rows[0][0]));
  }
  return idCache.get(key)!;
}
