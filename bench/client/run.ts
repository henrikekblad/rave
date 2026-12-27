// The client suite (design §3, "Client"): Playwright as a library, not the
// test runner. One invocation does one step for one fresh server start:
//
//   --step signin  sign in through the web UI ("keep me signed in"), wait
//                  until the server has synced the mailbox (server.first_sync)
//                  and, with --index-wait full (the default), until its
//                  full-text index covers it (server.full_index), save the
//                  signed-in storage state, close the browser
//   --step web     --iterations times: a new browser context from that
//                  storage state (empty HTTP cache, no service worker, no
//                  IndexedDB), cold start to the inbox, warm start (second
//                  load, same context), open the Large folder, scroll it,
//                  the searches, open the messages with attachments
//
//   --step users   sign in the users of --users FROM-TO (user02..user10 ...)
//                  through the web UI, --users-parallel (4) at a time, each
//                  in a context of its own kept open until the server has
//                  synced that user, then closed (the session is kept);
//                  writes server.first_sync_user per user and
//                  server.first_sync_users.TO (the whole step)
//
//   tsx run.ts --product rave --setup A [--base-url http://127.0.0.1:3001] \
//     --snapshot SNAP/snapshot.json --out RUN_DIR --run 1 --step signin|web|users
//     [--user user01] [--users 2-10] [--index-wait full|sync] [--iterations 10] [--suites cold,warm,folder,scroll,search,open]
//     [--queries ../corpus/queries.json] [--throttle 1] [--timeout-ms 60000]
//     [--scroll-rows 2000] [--reduced-motion reduce|no-preference] [--first-open-done] [--headed]
//
// --reduced-motion (default reduce): the browser's prefers-reduced-motion,
// so the products show no list animations and the times are the work, not
// the choreography. Rave maps "reduce" to its animation mode "off" (unless a
// mode is stored for the user); no-preference shows its default animations.
// --first-open-done: the large folder was opened before in this server
// start (a second web step), so its first open is web.open_folder too.
//
// The folder open is broken down as well: web.open_folder_api (the list
// request: sent -> response end, adapter.isListRequest),
// web.open_folder_api_wait (sent -> first byte, about the server's time),
// web.open_folder_before_api (click -> request sent), web.open_folder_render
// (response end -> ready), and web.open_folder_visible (click -> the rows in
// view fully shown: opacity 1, not moving, no fade or move running on them).
// RUN_DIR/folder-open.jsonl keeps each open's requests and long tasks, in ms
// from the click, for reading afterwards.
//
// Samples go to RUN_DIR/client-samples.csv (metrics.ts, SampleWriter);
// RUN_DIR/client-meta.json says which browser and client CPU measured them.
// A metric that times out is written with an empty value and the reason
// ("did not finish"), never left out.

import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { cpus, totalmem } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import type { Adapter, RunContext, Snapshot } from "./adapter.ts";
import type { NetEntry } from "./metrics.ts";
import {
  arm,
  inputStart,
  installProbes,
  motionSeen,
  percentile,
  probe,
  SampleWriter,
  sleep,
  startNetLog,
  startRecording,
  stopRecording,
  watch,
  watchResult,
} from "./metrics.ts";

const HERE = dirname(fileURLToPath(import.meta.url));
const VIEWPORT = { width: 1600, height: 1000 };

const { values: opt } = parseArgs({
  options: {
    product: { type: "string", default: "rave" },
    setup: { type: "string", default: "A" },
    // Default: the adapter's defaultBase, else http://127.0.0.1:3001.
    "base-url": { type: "string" },
    snapshot: { type: "string" },
    out: { type: "string" },
    run: { type: "string", default: "1" },
    step: { type: "string" },
    user: { type: "string", default: "user01" },
    users: { type: "string", default: "" },
    "users-parallel": { type: "string", default: "4" },
    password: { type: "string", default: process.env.BENCH_PASSWORD || "bench-password" },
    iterations: { type: "string", default: "10" },
    suites: { type: "string", default: "cold,warm,folder,scroll,search,open" },
    queries: { type: "string", default: join(HERE, "..", "corpus", "queries.json") },
    throttle: { type: "string", default: "1" },
    "timeout-ms": { type: "string", default: "60000" },
    "scroll-rows": { type: "string", default: "2000" },
    // full: after the first sync, also wait for the product's full-text index
    // (server.full_index); sync: only the sync (development runs).
    "index-wait": { type: "string", default: "full" },
    // run.sh's phase file: the client marks the full-index wait in it.
    "phase-file": { type: "string" },
    "large-folder": { type: "string", default: "Large" },
    "reduced-motion": { type: "string", default: "reduce" },
    "first-open-done": { type: "boolean", default: false },
    headed: { type: "boolean", default: false },
  },
});

function need(name: keyof typeof opt): string {
  const v = opt[name];
  if (typeof v !== "string" || !v) {
    console.error(`run.ts: --${name} is required`);
    process.exit(2);
  }
  return v;
}

const outDir = resolve(need("out"));
const step = need("step");
const snapshot: Snapshot = JSON.parse(readFileSync(need("snapshot"), "utf8"));
const user = snapshot.users.find((u) => u.user === opt.user);
if (!user) throw new Error(`no ${opt.user} in the snapshot`);
const timeoutMs = Number(opt["timeout-ms"]);
const runId = opt.run!;
const statePath = join(outDir, `storage-run${runId}.json`);
const signinPath = join(outDir, `signin-run${runId}.json`);

const { adapter } = (await import(join(HERE, "..", "products", opt.product!, "adapter.ts"))) as { adapter: Adapter };

const ctx: RunContext = {
  base: (opt["base-url"] || adapter.defaultBase || "http://127.0.0.1:3001").replace(/\/$/, ""),
  setup: opt.setup!,
  user,
  password: opt.password!,
  snapshot,
  attachmentNames: ["report.pdf", "scan.pdf", "notes.docx", "budget.xlsx", "slides.pptx", "photo1.jpg", "photo2.jpg"],
  timeoutMs,
  log: (m) => console.log(m),
};

const firstLine = (e: unknown) =>
  String((e as Error)?.message ?? e)
    .split("\n")[0]
    // A probe's "dnf:" reason comes back wrapped by page.evaluate.
    .replace(/^page\.evaluate: Error: /, "")
    .slice(0, 160);

const reducedMotion = opt["reduced-motion"] as "reduce" | "no-preference";
if (reducedMotion !== "reduce" && reducedMotion !== "no-preference") {
  console.error("run.ts: --reduced-motion is reduce or no-preference");
  process.exit(2);
}

const samples = new SampleWriter(join(outDir, "client-samples.csv"), runId, opt.product!, opt.setup!);

async function newContext(browser: Browser, withState: boolean): Promise<BrowserContext> {
  const context = await browser.newContext({
    viewport: VIEWPORT,
    storageState: withState ? statePath : undefined,
    locale: "en-US",
    timezoneId: "UTC",
    colorScheme: "light",
    reducedMotion,
    ...(adapter.contextOptions ?? {}),
  });
  // Every document starts waiting for the inbox at once (cold and warm
  // start). Before the sign-in a product may not know the inbox yet
  // (Nextcloud: its mailbox id): no such wait then.
  let inbox: { probe: string; arg?: unknown } | null = null;
  try {
    inbox = adapter.inboxReady(ctx);
  } catch {
    inbox = null;
  }
  await installProbes(context, adapter.probes, inbox ? { probe: inbox.probe, arg: inbox.arg, timeoutMs } : undefined);
  context.setDefaultTimeout(timeoutMs);
  return context;
}

async function throttle(page: Page): Promise<void> {
  const rate = Number(opt.throttle);
  if (rate > 1) {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate });
  }
}

/** Run one timed step; a failure becomes a "did not finish" sample. */
async function timed(metric: string, iteration: number, sample: string | number, fn: () => Promise<number>): Promise<boolean> {
  try {
    samples.write(metric, iteration, sample, await fn(), "ms");
    return true;
  } catch (e) {
    samples.write(metric, iteration, sample, null, "ms", firstLine(e));
    return false;
  }
}

async function stepSignin(browser: Browser): Promise<void> {
  const context = await newContext(browser, false);
  const page = await context.newPage();
  const t0 = Date.now();
  const res = await adapter.signIn(page, ctx);
  console.log(`signed in as ${user!.login} in ${Date.now() - t0} ms; waiting for the server's first sync`);
  const s0 = Date.now();
  const note = await adapter.waitSynced(page, ctx, res.state);
  const syncS = (Date.now() - s0) / 1000;
  // null: the product keeps no copy of the mail, so there is no sync to time.
  if (note !== null) samples.write("server.first_sync", 0, "", syncS, "s", note);
  else console.log("no first sync: the product reads the mail server on every view");
  if (adapter.afterSync) console.log(await adapter.afterSync(page, ctx, res.state));
  if (adapter.waitIndexed && opt["index-wait"] === "full") {
    // From the sign-in, like the first sync. The browser stays open meanwhile.
    if (opt["phase-file"]) writeFileSync(opt["phase-file"], "full-index\n");
    try {
      const inote = await adapter.waitIndexed(page, ctx, res.state);
      samples.write("server.full_index", 0, "", (Date.now() - s0) / 1000, "s", inote);
    } catch (e) {
      samples.write("server.full_index", 0, "", null, "s", firstLine(e));
    }
  } else if (adapter.waitIndexed) {
    console.log("full-text index not waited for (--index-wait sync): searches may miss older mail");
  }
  // Cookies and localStorage only: IndexedDB (Rave's query cache) is left
  // out, so every cold start starts without it.
  await context.storageState({ path: statePath });
  writeFileSync(signinPath, JSON.stringify({ ...res, first_sync_s: syncS, note }, null, 1));
  await context.close();
}

async function stepWeb(browser: Browser): Promise<void> {
  if (!existsSync(signinPath)) throw new Error(`${signinPath} missing: run --step signin first`);
  const signin = JSON.parse(readFileSync(signinPath, "utf8")) as { inboxUrl: string };
  const suites = new Set(opt.suites!.split(","));
  const queriesAll = JSON.parse(readFileSync(opt.queries!, "utf8")) as Record<string, string[]>;
  const queries = queriesAll[snapshot.source.name === "synthetic" ? "synthetic" : "enron"] ?? [];
  const targets = snapshot.open_targets.filter((t) => t.user === user!.user);
  const large = opt["large-folder"]!;
  const iterations = Number(opt.iterations);

  if (adapter.renewSession) {
    // The session from the sign-in step may have ended during the settle
    // and idle windows (Roundcube: 10 minutes without a request); sign in
    // again, untimed, and keep that session for the iterations.
    const context = await newContext(browser, false);
    const page = await context.newPage();
    await adapter.signIn(page, ctx);
    await context.storageState({ path: statePath });
    await context.close();
  }

  for (let i = 1; i <= iterations; i++) {
    console.log(`iteration ${i}/${iterations}`);
    const context = await newContext(browser, true);
    const page = await context.newPage();
    await throttle(page);

    // Cold start: navigation start -> inbox rows painted. Always run (it
    // loads the app); --suites only picks what follows.
    await timed("web.cold_start", i, "", async () => {
      await page.goto(signin.inboxUrl, { waitUntil: "commit" });
      return watchResult(page, "load", timeoutMs);
    });
    if (suites.has("warm")) {
      await sleep(1000);
      await timed("web.warm_start", i, "", async () => {
        await page.reload({ waitUntil: "commit" });
        return watchResult(page, "load", timeoutMs);
      });
    }

    let folderOpen = false;
    if (suites.has("folder") || suites.has("scroll")) {
      await sleep(1000);
      // The first open after this server start is reported on its own
      // ("first-ever open", design §3); later ones are the usual metric.
      const first = i === 1 && !opt["first-open-done"];
      folderOpen = await openFolder(page, i, first ? "web.open_folder_first" : "web.open_folder", large);
    }

    if (suites.has("scroll") && folderOpen) {
      await sleep(1000);
      await scroll(page, i);
    }

    if (suites.has("search")) {
      for (const [qi, q] of queries.entries()) {
        await sleep(1000);
        try {
          await adapter.resetView(page, "INBOX", ctx);
          await adapter.typeSearch(page, q);
          await arm(page);
          const first = adapter.searchFirstResult(q);
          const count = adapter.searchCount(q);
          await watch(page, "search-first", first.probe, first.arg, timeoutMs);
          await watch(page, "search-count", count.probe, count.arg, timeoutMs);
          await adapter.submitSearch(page);
          const t0p = watchResult(page, "search-first", timeoutMs);
          const t1p = watchResult(page, "search-count", timeoutMs);
          const [t0r, t1r] = await Promise.allSettled([t0p, t1p]);
          const start = await inputStart(page);
          // What the product says it found (for checking the queries, not a
          // metric), and what was typed when the product's syntax differs.
          const typed = adapter.mapQuery ? adapter.mapQuery(q) : q;
          const found = [
            adapter.probes.searchCountText ? String((await probe(page, "searchCountText")) ?? "") : "",
            typed !== q ? `typed ${typed}` : "",
          ].filter(Boolean).join("; ");
          for (const [metric, r] of [["web.search_first_result", t0r], ["web.search_count", t1r]] as const) {
            if (r.status === "fulfilled") samples.write(metric, i, `q${qi + 1}`, r.value - start, "ms", found);
            else samples.write(metric, i, `q${qi + 1}`, null, "ms", [firstLine(r.reason), found].filter(Boolean).join("; "));
          }
        } catch (e) {
          samples.write("web.search_first_result", i, `q${qi + 1}`, null, "ms", firstLine(e));
        }
      }
    }

    if (suites.has("open")) {
      for (const [ti, target] of targets.entries()) {
        await sleep(1000);
        await timed("web.open_message", i, `m${ti + 1}`, async () => {
          await adapter.resetView(page, target.folder, ctx);
          const ready = adapter.messageReady(target, ctx);
          await arm(page);
          await watch(page, "message", ready.probe, ready.arg, timeoutMs);
          await adapter.clickMessage(page, target);
          const end = await watchResult(page, "message", timeoutMs);
          return end - (await inputStart(page));
        });
      }
    }

    await context.close();
    await sleep(1000);
  }
}

/**
 * Open the large folder: the click to the ready probe + one frame (`metric`),
 * and its breakdown (see the header): the list request's timing from the
 * requests made after the click, and the end point "fully visible".
 */
async function openFolder(page: Page, i: number, metric: string, large: string): Promise<boolean> {
  const ready = adapter.folderReady(large, ctx);
  const visibleArg = { selector: adapter.rowSelector, ready };
  const suffix = metric.slice("web.open_folder".length); // "" or "_first"
  const m = (part: string) => `web.open_folder${part}${suffix}`;
  let net: { stop(): Promise<NetEntry[]> } | null = null;
  let t0 = 0;
  let end = 0;
  try {
    if (adapter.prepareFolder) await adapter.prepareFolder(page, large);
    await arm(page);
    await startRecording(page);
    net = await startNetLog(page);
    // Both end points are checked in the page from the click on; "visible" needs "ready".
    await watch(page, "folder", ready.probe, ready.arg, timeoutMs);
    await watch(page, "folder-visible", "__visible", visibleArg, timeoutMs);
    await adapter.clickFolder(page, large);
    const visibleP = watchResult(page, "folder-visible", timeoutMs);
    visibleP.catch(() => {});
    end = await watchResult(page, "folder", timeoutMs);
    t0 = await inputStart(page);
    samples.write(metric, i, "", end - t0, "ms");
    const vis = await Promise.allSettled([visibleP]);
    const animated = await motionSeen(page);
    const mode = adapter.motionModeProbe ? `; mode ${await probe(page, adapter.motionModeProbe)}` : "";
    const note = `${animated ? "rows animated" : "no row animation seen"}${mode}`;
    // Both resolve in the same frame when nothing animates; "visible" never ends before "ready".
    if (vis[0].status === "fulfilled") samples.write(m("_visible"), i, "", Math.max(vis[0].value, end) - t0, "ms", note);
    else samples.write(m("_visible"), i, "", null, "ms", `${firstLine(vis[0].reason)}; ${note}`);
  } catch (e) {
    samples.write(metric, i, "", null, "ms", firstLine(e));
    if (net) await net.stop();
    await stopRecording(page).catch(() => null);
    return false;
  }
  const path = (u: string) => {
    const x = new URL(u);
    return x.pathname + (x.search ? x.search.replace(/[?&]_?(token|xsrf|requesttoken)=[^&]*/gi, "") : "");
  };
  const { longTasks, longTaskStarts } = await stopRecording(page);
  const all = (await net!.stop()).filter((r) => r.start >= t0 - 1 && r.start <= end);
  const done = all.filter((r) => r.end !== null);
  const matching = adapter.isListRequest ? done.filter((r) => adapter.isListRequest!(r, large, ctx)).sort((a, b) => a.start - b.start) : [];
  let list = matching[0];
  let how = "list request";
  if (!list && done.length) {
    list = done.reduce((a, b) => (b.end! - b.start > a.end! - a.start ? b : a));
    how = "longest request (no list request matched)";
  }
  const lt = `${longTasks.length} long task(s), ${Math.round(longTasks.reduce((a, b) => a + b, 0))} ms`;
  // The whole window for reading afterwards (not a metric): every request and
  // long task, in ms from the click.
  const rel = (x: number | null) => (x === null ? null : Math.round((x - t0) * 10) / 10);
  appendFileSync(
    join(outDir, "folder-open.jsonl"),
    JSON.stringify({
      metric,
      iteration: i,
      ready: rel(end),
      requests: all
        .sort((a, b) => a.start - b.start)
        .map((r) => ({ method: r.method, path: path(r.url).slice(0, 160), start: rel(r.start), first_byte: rel(r.firstByte), end: rel(r.end), bytes: r.bytes })),
      long_tasks: longTasks.map((d, k) => ({ start: rel(longTaskStarts[k]), duration: Math.round(d) })),
    }) + "\n",
  );
  if (!list) {
    for (const part of ["_api", "_api_wait", "_before_api", "_render"]) samples.write(m(part), i, "", null, "ms", `no request finished between the click and ready; ${lt}`);
    return true;
  }
  const what = `${how}: ${list.method} ${path(list.url).slice(0, 100)}; ${all.length} request(s) in the window`;
  samples.write(m("_api"), i, "", list.end! - list.start, "ms", `${what}${list.bytes !== null ? `; ${list.bytes} bytes` : ""}`);
  samples.write(m("_api_wait"), i, "", list.wait, "ms", "request sent -> first byte");
  samples.write(m("_before_api"), i, "", list.start - t0, "ms", "click -> list request sent");
  samples.write(m("_render"), i, "", end - list.end!, "ms", `list response end -> ready; ${lt} between the click and ready`);
  return true;
}

/** Wheel through --scroll-rows rows at a fixed rate; frame times, long tasks, blank rows. */
async function scroll(page: Page, i: number): Promise<void> {
  if (adapter.scrollUnsupported) {
    for (const [m, unit] of [["web.scroll_p95_frame", "ms"], ["web.scroll_long_tasks", "count"], ["web.scroll_blank_rows", "rows"]] as const) {
      samples.write(m, i, "", null, unit, adapter.scrollUnsupported);
    }
    return;
  }
  const info = await probe<{ x: number; y: number; rowHeight: number; viewHeight: number } | null>(page, adapter.scrollInfo.probe);
  if (!info || !info.rowHeight) {
    samples.write("web.scroll_p95_frame", i, "", null, "ms", "no list to scroll");
    return;
  }
  const rows = Number(opt["scroll-rows"]);
  // 3 rows per wheel event every 16 ms (~190 rows/s), sent on a fixed clock
  // without waiting for each event to be handled: a slow page then shows as
  // long frames, not as a slower wheel.
  const rowsPerTick = 3;
  const tickMs = 16;
  const ticks = Math.ceil(rows / rowsPerTick);
  await page.mouse.move(info.x, info.y);
  await startRecording(page);
  const t0 = Date.now();
  const sent: Promise<void>[] = [];
  for (let k = 0; k < ticks; k++) {
    sent.push(page.mouse.wheel(0, rowsPerTick * info.rowHeight));
    const wait = t0 + (k + 1) * tickMs - Date.now();
    if (wait > 0) await sleep(wait);
  }
  await Promise.all(sent);
  // The frame the last wheel event lands in, then the state "when scroll ends".
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const blank = await probe<number>(page, adapter.blankRows.probe);
  const { frames, longTasks } = await stopRecording(page);
  samples.write("web.scroll_p95_frame", i, "", percentile(frames, 95), "ms", `${frames.length} frames, ${rows} rows in ${Date.now() - t0} ms`);
  samples.write("web.scroll_long_tasks", i, "", longTasks.length, "count");
  samples.write("web.scroll_blank_rows", i, "", blank, "rows");
}

async function stepUsers(browser: Browser): Promise<void> {
  const m = /^(\d+)-(\d+)$/.exec(opt.users ?? "");
  if (!m) throw new Error("--users FROM-TO is required with --step users (e.g. 2-10)");
  const [from, to] = [Number(m[1]), Number(m[2])];
  const names = Array.from({ length: to - from + 1 }, (_, k) => `user${String(from + k).padStart(2, "0")}`);
  const parallel = Math.max(1, Number(opt["users-parallel"]));
  const t0 = Date.now();
  let failed = 0;
  let next = 0;

  // One user: sign in through the web UI, keep the app open until the server
  // has synced the mailbox (Rave syncs a mailbox while one of its windows is
  // open; with the window closed it only watches the inbox), then close it.
  async function one(name: string): Promise<void> {
    const u = snapshot.users.find((x) => x.user === name);
    if (!u) throw new Error(`no ${name} in the snapshot`);
    const uctx: RunContext = { ...ctx, user: u, log: () => {} };
    const context = await newContext(browser, false);
    try {
      const page = await context.newPage();
      let res;
      // Sign-ins from one address are rate-limited (Rave: a burst of 5,
      // then one per 12 s): wait and try again on "Too Many Requests". Real
      // users sign in from addresses of their own; only the pace of this
      // step changes, not what is measured.
      for (let attempt = 1; ; attempt++) {
        try {
          res = await adapter.signIn(page, uctx);
          break;
        } catch (e) {
          if (attempt < 10 && /too many|429/i.test(String((e as Error)?.message ?? e))) {
            await sleep(13_000);
            continue;
          }
          throw new Error(`sign-in: ${firstLine(e)}`);
        }
      }
      const s0 = Date.now();
      console.log(`${name}: signed in (${u.messages} messages), ${((s0 - t0) / 1000).toFixed(0)} s into the step`);
      const note = await adapter.waitSynced(page, uctx, res.state);
      const syncS = (Date.now() - s0) / 1000;
      if (note === null) {
        // No copy of the mail to sync: the sign-in is the whole step.
        console.log(`${name}: signed in (no sync: the product keeps no copy of the mail)`);
        return;
      }
      // The sync time is written once the step after it (B and D: the chat
      // on) went through too, so a user that fails there has one sample, as
      // "did not finish", not a time and a failure.
      const after = adapter.afterSync ? await adapter.afterSync(page, uctx, res.state) : "";
      samples.write("server.first_sync_user", 0, name, syncS, "s", note);
      console.log(`${name}: synced in ${syncS.toFixed(0)} s (${note})${after ? `; ${after}` : ""}`);
    } catch (e) {
      failed++;
      samples.write("server.first_sync_user", 0, name, null, "s", firstLine(e));
    } finally {
      // The session stays on the server ("keep me signed in"); the app goes.
      await context.close();
    }
  }

  await Promise.all(
    Array.from({ length: Math.min(parallel, names.length) }, async () => {
      while (next < names.length) await one(names[next++]);
    }),
  );
  const all = (Date.now() - t0) / 1000;
  samples.write(`server.first_sync_users.${to}`, 0, "", failed ? null : all, "s", failed ? `${failed} of ${names.length} users did not sync` : `${names.length} users, ${parallel} at a time`);
  if (failed) throw new Error(`${failed} of ${names.length} users did not sign in or sync`);
}

const browser = await chromium.launch({ headless: !opt.headed, args: adapter.launchArgs });
try {
  writeFileSync(
    join(outDir, "client-meta.json"),
    JSON.stringify(
      {
        browser: `chromium ${browser.version()}`,
        playwright: JSON.parse(readFileSync(join(HERE, "node_modules", "playwright", "package.json"), "utf8")).version,
        cpu: cpus()[0]?.model ?? "unknown",
        cpus: cpus().length,
        ram_bytes: totalmem(),
        viewport: VIEWPORT,
        throttle: Number(opt.throttle),
        reduced_motion: reducedMotion,
        device: "desktop",
      },
      null,
      1,
    ),
  );
  if (step === "signin") await stepSignin(browser);
  else if (step === "web") await stepWeb(browser);
  else if (step === "users") await stepUsers(browser);
  else throw new Error(`unknown --step ${step}`);
} finally {
  await browser.close();
}
