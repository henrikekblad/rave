// @vitest-environment node
/**
 * The service worker's notification buttons (public/sw.js, #170): Mark as read, Archive and
 * Delete on mail as the user chose them, Mark as read on chat, done without opening Rave as the account the push is for; Rave
 * opens instead when that fails.
 */
import { readFileSync } from "node:fs";
import path from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";

const SCOPE = "https://mail.example.com/rave/";
const source = readFileSync(path.resolve(__dirname, "../../public/sw.js"), "utf8");
// web_push::short_key(hash_email("alice@example.com")), as the app's test has it.
const ALICE = "39b74a37f3";
const LABELS = { read: "Markera som läst", archive: "Arkivera", delete: "Radera" };

type Opts = { tag: string; data: Record<string, unknown>; actions: { action: string; title: string }[] };
let listeners: Record<string, (e: unknown) => void>;
let showNotification: ReturnType<typeof vi.fn>;
let shown: Record<string, { data: unknown }[]>;
let openWindow: ReturnType<typeof vi.fn>;
/** Requests the worker made: method, path and JSON body. */
let calls: { method: string; url: string; headers: Record<string, string>; body: unknown }[];
let accounts: unknown;
let failPath: string | null;

beforeEach(() => {
  listeners = {};
  shown = {};
  calls = [];
  failPath = null;
  accounts = { accounts: [{ id: "a1", email: "bob@example.com" }, { id: "a2", email: "alice@example.com" }] };
  showNotification = vi.fn(async (_title: string, opts: Opts) => {
    shown[opts.tag] = [{ data: opts.data }];
  });
  openWindow = vi.fn(async () => undefined);
  const self = {
    registration: { scope: SCOPE, showNotification, getNotifications: async ({ tag }: { tag: string }) => shown[tag] ?? [] },
    location: new URL(SCOPE),
    crypto: globalThis.crypto,
    navigator: {},
    clients: { matchAll: async () => [], openWindow },
    addEventListener: (type: string, fn: (e: unknown) => void) => (listeners[type] = fn),
    skipWaiting: () => {},
  };
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: { method?: string; headers?: Record<string, string>; body?: string }) => {
      calls.push({ method: init?.method ?? "GET", url, headers: init?.headers ?? {}, body: init?.body ? JSON.parse(init.body) : undefined });
      if (url.endsWith("/api/auth/accounts")) return { ok: true, json: async () => accounts };
      return { ok: url !== failPath, json: async () => ({}) };
    }),
  );
  new Function("self", "caches", source)(self, {});
});

async function push(data: Record<string, unknown>) {
  let done: Promise<unknown> | undefined;
  listeners.push({ data: { json: () => data }, waitUntil: (p: Promise<unknown>) => (done = p) });
  await done;
  return showNotification.mock.lastCall![1] as Opts;
}

async function click(opts: Opts, action: string) {
  let done: Promise<unknown> | undefined;
  listeners.notificationclick({ action, notification: { data: opts.data, close: () => {} }, waitUntil: (p: Promise<unknown>) => (done = p) });
  await done;
}

const mail = (uid: number, more: Record<string, unknown> = {}) => ({
  title: "Ann – Hi",
  body: "Inbox",
  tag: "rav-INBOX",
  hash: `#/mail/INBOX/${uid}`,
  count: 1,
  folder: "INBOX",
  uids: [uid],
  account: ALICE,
  actions: LABELS,
  ...more,
});

describe("the service worker's notification buttons", () => {
  it("offers Mark as read and Archive on one mail, and only Mark as read on several", async () => {
    let opts = await push(mail(3));
    expect(opts.actions).toEqual([
      { action: "read", title: "Markera som läst" },
      { action: "archive", title: "Arkivera" },
    ]);
    opts = await push(mail(4));
    expect(opts.actions).toEqual([{ action: "read", title: "Markera som läst" }]);
    expect(opts.data.mails).toEqual([
      ["INBOX", 4],
      ["INBOX", 3],
    ]);
  });

  it("offers nothing when a mail it adds up is not named, or without labels", async () => {
    await push(mail(3));
    const opts = await push({ title: "Bo – Re", body: "Inbox", tag: "rav-INBOX", count: 1, actions: LABELS });
    expect(opts.actions).toEqual([]);
    shown = {};
    expect((await push(mail(5, { actions: undefined }))).actions).toEqual([]);
  });

  it("marks the mails read as the push's account, without opening Rave", async () => {
    await push(mail(3));
    const opts = await push(mail(9, { folder: "Work", uids: [9, 8], count: 2 }));
    await click(opts, "read");
    const posts = calls.filter((c) => c.method === "POST");
    expect(posts.map((c) => c.body)).toEqual([
      { action: "read", folder: "Work", uids: [9, 8] },
      { action: "read", folder: "INBOX", uids: [3] },
    ]);
    expect(posts.every((c) => c.url === "/rave/api/push/actions/mail")).toBe(true);
    expect(posts[0].headers).toMatchObject({ "X-Active-Account": "a2", "X-Requested-With": "XMLHttpRequest" });
    expect(openWindow).not.toHaveBeenCalled();
  });

  it("archives one mail", async () => {
    await click(await push(mail(3)), "archive");
    expect(calls.at(-1)?.body).toEqual({ action: "archive", folder: "INBOX", uids: [3] });
    expect(openWindow).not.toHaveBeenCalled();
  });

  it("shows the buttons the user chose, without Reply, two at most (#170)", async () => {
    let opts = await push(mail(3, { mail_actions: ["reply", "delete", "read", "archive"] }));
    expect(opts.actions).toEqual([
      { action: "delete", title: "Radera" },
      { action: "read", title: "Markera som läst" },
    ]);
    // Several mails: only Mark as read, if chosen.
    opts = await push(mail(4, { mail_actions: ["delete", "read"] }));
    expect(opts.actions).toEqual([{ action: "read", title: "Markera som läst" }]);
    shown = {};
    expect((await push(mail(5, { mail_actions: ["reply"] }))).actions).toEqual([]);
    shown = {};
    expect((await push(mail(6, { mail_actions: [] }))).actions).toEqual([]);
    shown = {};
    expect((await push(mail(7, { mail_actions: ["archive", "star", "archive"] }))).actions).toEqual([{ action: "archive", title: "Arkivera" }]);
  });

  it("deletes one mail to the trash", async () => {
    await click(await push(mail(3, { mail_actions: ["delete"] })), "delete");
    expect(calls.at(-1)?.body).toEqual({ action: "trash", folder: "INBOX", uids: [3] });
    expect(openWindow).not.toHaveBeenCalled();
  });

  it("marks a chat read up to its message", async () => {
    const opts = await push({ title: "Bo in Family", body: "Hej", tag: "rav-chat-!r", kind: "chat", hash: "#/chat/!fam%3Aexample.org", event: "$e1", account: ALICE, actions: { read: "Mark as read" } });
    expect(opts.actions).toEqual([{ action: "read", title: "Mark as read" }]);
    await click(opts, "read");
    expect(calls.at(-1)).toMatchObject({ method: "POST", url: "/rave/api/chat/rooms/!fam%3Aexample.org/read", body: { event_id: "$e1" } });
  });

  it("opens Rave at the message when signed out or when it fails", async () => {
    const opts = await push(mail(3));
    accounts = { accounts: [], browserSessionExpired: true };
    await click(opts, "read");
    expect(openWindow).toHaveBeenLastCalledWith("/rave/mail#/mail/INBOX/3");
    expect(calls.some((c) => c.method === "POST")).toBe(false);

    accounts = { accounts: [{ id: "a1", email: "bob@example.com" }] };
    await click(opts, "read");
    expect(openWindow).toHaveBeenCalledTimes(2);
    expect(calls.some((c) => c.method === "POST")).toBe(false);

    accounts = { accounts: [{ id: "a2", email: "alice@example.com" }] };
    failPath = "/rave/api/push/actions/mail";
    await click(opts, "archive");
    expect(openWindow).toHaveBeenCalledTimes(3);
  });

  it("a plain click still only opens the message", async () => {
    await click(await push(mail(3)), "");
    expect(calls).toEqual([]);
    expect(openWindow).toHaveBeenCalledWith("/rave/mail#/mail/INBOX/3");
  });
});
