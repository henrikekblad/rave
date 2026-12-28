// Roundcube's adapter for the client suite (1.7, Elastic skin, its default
// settings). Roundcube keeps no copy of the mail: every list, search and
// message is read from Dovecot when it is shown. The app's own state is in
// the global `rcmail` (program/js/app.js): rcmail.env.mailbox is the folder
// shown, rcmail.busy is set while a request runs, and message rows are
// <tr id="rcmrow<uid, base64>"> in #messagelist. The list is paged (50 rows
// a page, mail_pagesize), so the scroll metrics do not apply.

import type { Adapter, OpenTarget, Page, RunContext } from "../../client/adapter.ts";

// --- Probes: run inside the page, so each one is self-contained -------------

/** The folder's rows are shown: `min` rows, or the whole folder when it has fewer. */
function rowsShown(arg: { min: number; folder: string; minTopUid?: number }): boolean {
  const rc = (window as any).rcmail;
  if (!rc || rc.busy || rc.env.mailbox !== arg.folder || rc.env.search_request) return false;
  const rows = Array.from(document.querySelectorAll<HTMLElement>("#messagelist tbody tr.message"));
  if (!rows.length || !(rows[0].textContent || "").trim()) return false;
  if (arg.minTopUid !== undefined) {
    // Row ids are "rcmrow" + base64(uid) without padding; the top row is the newest.
    const uid = Number(atob(rows[0].id.replace(/^rcmrow/, "")));
    if (!(uid >= arg.minTopUid)) return false;
  }
  const count = Number(rc.env.messagecount || 0);
  return rows.length >= Math.min(arg.min, count || arg.min);
}

/** A search was answered (typeSearch hooks rcmail's response event) and its first row is shown. */
function searchHit(): boolean | string {
  const b = (window as any).__benchRc;
  if (!b || !b.searchDone) return false;
  const rows = document.querySelectorAll("#messagelist tbody tr.message");
  if (rows.length && (rows[0].textContent || "").trim()) return true;
  return "dnf: no results in Roundcube's default search scope (subject and sender, this folder)";
}

/** The count of a search's results is shown (#rcmcountdisplay). */
function searchCount(): boolean {
  const b = (window as any).__benchRc;
  if (!b || !b.searchDone) return false;
  const text = document.querySelector("#rcmcountdisplay")?.textContent || "";
  return /\d/.test(text) || document.querySelectorAll("#messagelist tbody tr.message").length === 0;
}

function searchCountText(): string {
  return (document.querySelector("#rcmcountdisplay")?.textContent || "").replace(/\s+/g, " ").trim().slice(0, 60);
}

/** The preview pane shows the message: its body text and every attachment. */
function messageShown(arg: { uid: number; folder: string; names: string[] }): boolean {
  const frame = document.querySelector<HTMLIFrameElement>("#messagecontframe");
  if (!frame || !frame.contentDocument) return false;
  const url = new URL(frame.contentWindow?.location.href || "about:blank");
  if (url.searchParams.get("_uid") !== String(arg.uid) || url.searchParams.get("_mbox") !== arg.folder) return false;
  const doc = frame.contentDocument;
  if (doc.readyState !== "complete" && doc.readyState !== "interactive") return false;
  const body = doc.querySelector<HTMLElement>("#messagebody");
  if (!body || !(body.innerText || "").trim()) return false;
  const atts = Array.from(doc.querySelectorAll<HTMLElement>("#attachment-list li")).map((e) => e.innerText || "");
  return arg.names.every((n) => atts.some((a) => a.includes(n)));
}

function hasLoginForm(): boolean {
  return !!document.querySelector("#rcmloginuser");
}

// --- The adapter ----------------------------------------------------------

/** Roundcube's quick search understands Gmail-style operators (program/actions/mail/search.php). */
function mapQuery(q: string): string {
  return (
    q
      // Rave's after:/before: are since:/before: in Roundcube.
      .replace(/\bafter:/g, "since:")
      // No file-name search: TEXT (whole message, MIME headers included)
      // is the nearest, as Dovecot's FTS indexes attachment names there.
      .replace(/\bfilename:(\S+)/g, "text:$1")
  );
}

function rowId(uid: number): string {
  return "rcmrow" + btoa(String(uid)).replace(/=+$/, "");
}

async function waitIdle(page: Page, folder: string, ctx: RunContext): Promise<void> {
  await page.waitForFunction(
    (f) => {
      const rc = (window as any).rcmail;
      return !!rc && !rc.busy && rc.env.mailbox === f && !rc.env.search_request;
    },
    folder,
    { timeout: ctx.timeoutMs },
  );
}

const ROWS_MIN = 25;

export const adapter: Adapter = {
  product: "roundcube",
  defaultBase: `http://127.0.0.1:${process.env.BENCH_RC_PORT || 3002}`,
  probes: { rowsShown, searchHit, searchCount, searchCountText, messageShown, hasLoginForm },
  rowSelector: "#messagelist tbody tr.message",
  // The list comes from ?_task=mail&_action=list&_mbox=<folder>&_remote=1.
  isListRequest: (r, folder) => /[?&]_action=list(&|$)/.test(r.url) && new URL(r.url).searchParams.get("_mbox") === folder,
  // session_lifetime is 10 minutes in Roundcube's defaults.
  renewSession: true,
  scrollUnsupported: "paged list (50 rows a page, Roundcube's default): no continuous scroll",
  mapQuery,

  async signIn(page: Page, ctx: RunContext) {
    await page.goto(ctx.base + "/");
    await page.locator("#rcmloginuser").fill(ctx.user.login);
    await page.locator("#rcmloginpwd").fill(ctx.password);
    await Promise.all([page.waitForURL(/_task=mail/, { timeout: ctx.timeoutMs, waitUntil: "commit" }), page.locator("#rcmloginsubmit").click()]);
    await page.waitForFunction(() => !!(window as any).rcmail?.env?.mailbox, undefined, { timeout: ctx.timeoutMs });
    if (await page.evaluate(hasLoginForm)) throw new Error("sign-in failed: still on the login form");
    return { inboxUrl: ctx.base + "/?_task=mail&_mbox=INBOX", state: {} };
  },

  // Roundcube asks Dovecot on every view: nothing to wait for.
  async waitSynced() {
    return null;
  },

  inboxReady: () => ({ probe: "rowsShown", arg: { min: ROWS_MIN, folder: "INBOX" } }),

  async clickFolder(page: Page, folder: string) {
    await page.locator(`#mailboxlist a[rel="${folder}"]`).first().click();
  },

  folderReady: (folder: string, ctx: RunContext) => {
    const count = ctx.user.folders[folder] ?? 0;
    // Newest first by UID (Roundcube's default order: none, descending), so
    // the top row of this folder has a UID close to its count.
    return { probe: "rowsShown", arg: { min: ROWS_MIN, folder, minTopUid: Math.floor(count * 0.98) } };
  },

  scrollInfo: { probe: "rowsShown" },
  blankRows: { probe: "rowsShown" },

  async resetView(page: Page, folder: string, ctx: RunContext) {
    await page.evaluate((f) => {
      const rc = (window as any).rcmail;
      if (rc.env.search_request) rc.command("reset-search");
      if (rc.env.mailbox !== f || rc.env.search_request) rc.list_mailbox(f);
    }, folder);
    await page.waitForTimeout(200);
    try {
      await waitIdle(page, folder, ctx);
      await page.waitForFunction(rowsShown, { min: 1, folder }, { timeout: ctx.timeoutMs });
    } catch {
      throw new Error(`reset to ${folder}: timeout`);
    }
  },

  async typeSearch(page: Page, query: string) {
    // Hook rcmail's response event, so the probes know when this search
    // (and not the folder shown before it) is answered.
    await page.evaluate(() => {
      const w = window as any;
      w.__benchRc = { searchDone: false };
      if (!w.__benchRcHooked) {
        w.rcmail.addEventListener("responseaftersearch", () => {
          if (w.__benchRc) w.__benchRc.searchDone = true;
        });
        w.__benchRcHooked = true;
      }
    });
    const input = page.locator("#mailsearchform").first();
    await input.click();
    await input.fill(mapQuery(query));
  },

  async submitSearch(page: Page) {
    await page.locator("#mailsearchform").first().press("Enter");
  },

  searchFirstResult: () => ({ probe: "searchHit" }),
  searchCount: () => ({ probe: "searchCount" }),

  async clickMessage(page: Page, target: OpenTarget) {
    await page.locator(`#${rowId(target.uid)}`).first().click();
  },

  messageReady: (target: OpenTarget, ctx: RunContext) => ({
    probe: "messageShown",
    arg: { uid: target.uid, folder: target.folder, names: ctx.attachmentNames },
  }),
};
