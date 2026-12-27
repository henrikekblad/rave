// SnappyMail's adapter for the client suite (3.3, its default theme and
// settings). SnappyMail keeps no copy of the mail: lists, searches and
// messages are read from Dovecot when shown (with its own short-lived
// cache). It is a Knockout app: the message list's view model is
// ko.dataFor(.messageList).messageList, whose loading() is false and
// endHash() is "<folder>|<search>|<thread>|<page>" once a list is shown;
// each row's model (ko.dataFor(.messageListItem)) has its folder and uid.
// Views are in the URL hash (#/mailbox/<folder>[/<search>], #/mailbox/<folder>/m<uid>).
// The list is paged (20 rows a page), so the scroll metrics do not apply.

import type { Adapter, OpenTarget, Page, RunContext } from "../../client/adapter.ts";

// --- Probes: run inside the page, so each one is self-contained -------------

/** The list of `folder` (no search) is shown: `min` rows, a full page, or the whole folder. */
function rowsShown(arg: { min: number; folder: string; minTopUid?: number }): boolean {
  const ko = (window as any).ko;
  const listEl = document.querySelector(".messageList");
  if (!ko || !listEl) return false;
  const ml = ko.dataFor(listEl)?.messageList;
  if (!ml || ml.loading() || !String(ml.endHash() || "").startsWith(`${arg.folder}||`)) return false;
  const rows = Array.from(document.querySelectorAll<HTMLElement>(".messageListItem"));
  if (!rows.length || !(rows[0].textContent || "").trim()) return false;
  const top = ko.dataFor(rows[0]);
  if (!top || top.folder !== arg.folder) return false;
  if (arg.minTopUid !== undefined && !(Number(top.uid) >= arg.minTopUid)) return false;
  // 20 rows a page is SnappyMail's default (messages_per_page).
  return rows.length >= Math.min(arg.min, 20, Number(ml.count() || arg.min));
}

/** The search's list is shown (endHash carries the search), first row painted. */
function searchHit(): boolean | string {
  const ko = (window as any).ko;
  const listEl = document.querySelector(".messageList");
  const ml = ko && listEl ? ko.dataFor(listEl)?.messageList : null;
  if (!ml || ml.loading()) return false;
  const parts = String(ml.endHash() || "").split("|");
  if (!parts[1]) return false;
  const rows = document.querySelectorAll(".messageListItem");
  if (rows.length && (rows[0].textContent || "").trim()) return true;
  return "dnf: no results in SnappyMail's default search scope (this folder)";
}

/** SnappyMail shows no number of results for a search, only pages. */
function searchCount(): string {
  return "dnf: SnappyMail shows no result count for a search (only its pages)";
}

function searchCountText(): string {
  const ko = (window as any).ko;
  const listEl = document.querySelector(".messageList");
  const ml = ko && listEl ? ko.dataFor(listEl)?.messageList : null;
  // Not shown on screen; kept in the note to check the queries.
  return ml ? `${ml.count()} results (not shown)` : "";
}

/** The message view shows the message: its body text and every attachment. */
function messageShown(arg: { uid: number; names: string[] }): boolean {
  if (!decodeURIComponent(location.hash).endsWith(`/m${arg.uid}`)) return false;
  const body = document.querySelector<HTMLElement>(".messageView .bodyText");
  if (!body || !(body.innerText || "").trim()) return false;
  const atts = Array.from(document.querySelectorAll<HTMLElement>(".messageView .attachmentItem .attachmentName")).map((e) => e.textContent || "");
  return arg.names.every((n) => atts.some((a) => a.includes(n)));
}

function signedIn(): boolean {
  return !!document.querySelector(".b-folders .selectable");
}

// --- The adapter ----------------------------------------------------------

/** SnappyMail's search syntax (MailSo/Imap/SearchCriterias.php). */
function mapQuery(q: string): string {
  return (
    q
      // Rave's after: is since: in SnappyMail.
      .replace(/\bafter:/g, "since:")
      // No file-name search: text: (the whole message, MIME headers included)
      // is the nearest, as Dovecot's FTS indexes attachment names there.
      .replace(/\bfilename:(\S+)/g, "text:$1")
  );
}

function folderLabel(folder: string): string {
  return folder === "INBOX" ? "Inbox" : folder;
}

function folderLink(page: Page, folder: string) {
  const label = folderLabel(folder).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return page.locator(".b-folders a.selectable", { hasText: new RegExp(`^\\s*${label}\\s*\\d*\\s*$`) }).first();
}

/** First sign-in of an account: SnappyMail asks for the identity's name; give it and save. */
async function answerIdentity(page: Page, ctx: RunContext): Promise<void> {
  const dlg = page.locator("#V-PopupsIdentity[open]");
  for (let i = 0; i < 8; i++) {
    if (await dlg.count()) {
      await dlg.locator('input[type="text"]').first().fill(ctx.user.user);
      await dlg.locator("button", { hasText: "Save" }).first().click();
      await page.waitForFunction(() => !document.querySelector("dialog[open]"), undefined, { timeout: ctx.timeoutMs });
      return;
    }
    await page.waitForTimeout(500);
  }
}

const ROWS_MIN = 25;

export const adapter: Adapter = {
  product: "snappymail",
  defaultBase: `http://127.0.0.1:${process.env.BENCH_SM_PORT || 3003}`,
  probes: { rowsShown, searchHit, searchCount, searchCountText, messageShown, signedIn },
  rowSelector: ".messageListItem",
  // The JSON action MessageList (in the URL of a cached GET, or in a POST body).
  isListRequest: (r) => /MessageList/.test(r.url) || /"Action":"MessageList"/.test(r.postData),
  renewSession: true,
  scrollUnsupported: "paged list (20 rows a page, SnappyMail's default): no continuous scroll",
  mapQuery,

  async signIn(page: Page, ctx: RunContext) {
    await page.goto(ctx.base + "/");
    await page.locator('input[name="Email"]').fill(ctx.user.login);
    await page.locator('input[name="Password"]').fill(ctx.password);
    const login = page.waitForResponse((r) => r.request().method() === "POST" && (r.request().postData() || "").includes('"Action":"Login"'));
    await page.locator('input[name="Password"]').press("Enter");
    const resp = await login;
    const body = await resp.json().catch(() => null);
    if (!body?.Result) throw new Error(`sign-in failed: ${JSON.stringify(body).slice(0, 200)}`);
    await page.waitForFunction(signedIn, undefined, { timeout: ctx.timeoutMs });
    await answerIdentity(page, ctx);
    return { inboxUrl: ctx.base + "/#/mailbox/INBOX", state: {} };
  },

  // SnappyMail asks Dovecot on every view: nothing to wait for.
  async waitSynced() {
    return null;
  },

  inboxReady: () => ({ probe: "rowsShown", arg: { min: ROWS_MIN, folder: "INBOX" } }),

  async clickFolder(page: Page, folder: string) {
    await folderLink(page, folder).click();
  },

  folderReady: (folder: string, ctx: RunContext) => {
    const count = ctx.user.folders[folder] ?? 0;
    // Newest first by UID (SnappyMail's default order), so the top row of
    // this folder has a UID close to its count.
    return { probe: "rowsShown", arg: { min: ROWS_MIN, folder, minTopUid: Math.floor(count * 0.98) } };
  },

  scrollInfo: { probe: "rowsShown" },
  blankRows: { probe: "rowsShown" },

  async resetView(page: Page, folder: string, ctx: RunContext) {
    await page.evaluate((f) => {
      location.hash = `#/mailbox/${encodeURIComponent(f)}`;
    }, folder);
    try {
      await page.waitForFunction(rowsShown, { min: 1, folder }, { timeout: ctx.timeoutMs });
    } catch {
      throw new Error(`reset to ${folder}: timeout (hash ${await page.evaluate(() => location.hash)})`);
    }
  },

  async typeSearch(page: Page, query: string) {
    const input = page.locator(".inputSearch").first();
    await input.click();
    await input.fill(mapQuery(query));
  },

  async submitSearch(page: Page) {
    await page.locator(".inputSearch").first().press("Enter");
  },

  searchFirstResult: () => ({ probe: "searchHit" }),
  searchCount: () => ({ probe: "searchCount" }),

  async clickMessage(page: Page, target: OpenTarget) {
    // Rows carry no uid in the DOM; mark the target's row from its model.
    const found = await page.evaluate((uid) => {
      const ko = (window as any).ko;
      for (const el of Array.from(document.querySelectorAll<HTMLElement>(".messageListItem"))) {
        if (Number(ko.dataFor(el)?.uid) === uid) {
          el.setAttribute("data-bench-uid", String(uid));
          return true;
        }
      }
      return false;
    }, target.uid);
    if (!found) throw new Error(`no row for uid ${target.uid} on the first page of ${target.folder}`);
    await page.locator(`.messageListItem[data-bench-uid="${target.uid}"]`).first().click();
  },

  messageReady: (target: OpenTarget, ctx: RunContext) => ({
    probe: "messageShown",
    arg: { uid: target.uid, names: ctx.attachmentNames },
  }),
};
