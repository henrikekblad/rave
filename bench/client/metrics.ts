// Timing helpers for the client suite (design §3, "Client").
//
// Every time is wall-clock in the browser: performance.now() in the page.
//   * page loads start at navigation start (performance.now() == 0);
//   * clicks start at the pointerdown event's timeStamp, key presses at the
//     keydown's (both in the same clock as performance.now());
//   * a time ends at the first requestAnimationFrame after the adapter's
//     "ready" probe returned true, i.e. once the element is attached AND the
//     frame that shows it has been produced. The probe is checked on every
//     frame by a wait that runs in the page from before the input (watch) or
//     from the new document's start (installProbes, onLoad), not from a page.evaluate
//     sent after it: Playwright returns from a click only once the page has
//     handled it, which on a busy page is long after the frame that counts.
//
// The probes are plain functions from the product's adapter. They are put
// into every page as source text through addInitScript (CDP evaluates it, so
// a strict Content-Security-Policy without 'unsafe-eval' does not stop it).

import type { BrowserContext, Page } from "playwright";
import { appendFileSync, existsSync, writeFileSync } from "node:fs";

export type Probe = (arg: any) => unknown;

declare global {
  interface Window {
    __bench: {
      t0: number | null;
      armed: boolean;
      recording: boolean;
      frames: number[];
      longTasks: number[];
      /** Start times of longTasks (same order). */
      longTaskStarts: number[];
      lastFrame: number;
      /** Rows seen fading or moving since the last arm() (the __visible probe). */
      motionSeen: boolean;
      /** Waits running in the page (watch()), by key: the end time, or a rejection. */
      watches: Record<string, Promise<number>>;
      watch: (key: string, name: string, arg: unknown, timeoutMs: number, afterInput: boolean) => void;
    };
    __benchProbes: Record<string, Probe>;
  }
}

/**
 * Install the timing helpers and the adapter's probes in every page of the
 * context. `onLoad`: a wait every new document starts at once, as watch key
 * "load" (cold and warm start read it with watchResult).
 */
export async function installProbes(
  context: BrowserContext,
  probes: Record<string, Probe>,
  onLoad?: { probe: string; arg?: unknown; timeoutMs: number },
): Promise<void> {
  const probeSrc = Object.entries(probes)
    .map(([name, fn]) => `${JSON.stringify(name)}: (${fn.toString()})`)
    .join(",\n");
  // tsx/esbuild (keepNames) wraps named inner functions in __name(); give
  // the page a no-op one so transpiled probes run there.
  const content = `(() => {
  if (!globalThis.__name) globalThis.__name = (f) => f;
  if (window.__bench) return;
  const b = { t0: null, armed: false, recording: false, frames: [], longTasks: [], longTaskStarts: [], lastFrame: 0, motionSeen: false, watches: {} };
  window.__bench = b;
  b.watch = (${startWatch.toString()});
  window.__benchProbes = {${probeSrc}, "__visible": (${fullyVisible.toString()})};
  const arm = (e) => { if (b.armed) { b.t0 = e.timeStamp; b.armed = false; } };
  addEventListener("pointerdown", arm, true);
  addEventListener("keydown", (e) => { if (e.key === "Enter") arm(e); }, true);
  try {
    new PerformanceObserver((list) => {
      if (!b.recording) return;
      for (const e of list.getEntries()) {
        b.longTasks.push(e.duration);
        b.longTaskStarts.push(e.startTime);
      }
    }).observe({ type: "longtask", buffered: false });
  } catch {}
  const tick = (t) => {
    if (b.recording && b.lastFrame) b.frames.push(t - b.lastFrame);
    b.lastFrame = t;
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  const onLoad = ${JSON.stringify(onLoad ?? null)};
  if (onLoad) b.watch("load", onLoad.probe, onLoad.arg, onLoad.timeoutMs, false);
})();`;
  await context.addInitScript({ content });
}

/**
 * The "fully visible" end point (web.open_folder_visible), run in the page:
 * the adapter's ready probe holds AND every row of `selector` inside the
 * list's visible area is shown at full opacity (its own and its ancestors'),
 * untransformed, with no animation that fades or moves running on it or
 * on an ancestor (and no finite one inside it). Rows still fading or sliding in (a product's list
 * animations) set __bench.motionSeen, so a run can say whether the product
 * animated its rows at all.
 */
function fullyVisible(arg: { selector: string; ready: { probe: string; arg?: unknown } }): boolean {
  const b = window.__bench;
  const rows = Array.from(document.querySelectorAll<HTMLElement>(arg.selector));
  if (!rows.length) return false;
  let sc: HTMLElement | null = rows[0].parentElement;
  while (sc && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  const view = sc ? sc.getBoundingClientRect() : { top: 0, left: 0, bottom: innerHeight, right: innerWidth };
  const inView = rows.filter((r) => {
    const x = r.getBoundingClientRect();
    return x.height > 0 && x.bottom > view.top + 1 && x.top < view.bottom - 1 && x.right > view.left && x.left < view.right;
  });
  if (!inView.length) return false;
  let still = true;
  for (const r of inView) {
    for (let e: HTMLElement | null = r; e && e !== document.body; e = e.parentElement) {
      if (Number(getComputedStyle(e).opacity) < 1) still = false;
    }
    const t = getComputedStyle(r).transform;
    if (t !== "none" && t !== "matrix(1, 0, 0, 1, 0, 0)") still = false;
  }
  // Only animations that move or fade (a colour transition on a selected row
  // shows the row all the same).
  const moves = /^(opacity|transform|translate|scale|rotate|clip-?path|filter|visibility|top|left|height|width|all)$/i;
  for (const a of document.getAnimations()) {
    if (a.playState !== "running" && !a.pending) continue;
    const effect = a.effect as KeyframeEffect | null;
    const target = effect?.target as Element | null | undefined;
    if (!effect || !target) continue;
    const props =
      a instanceof CSSTransition
        ? [a.transitionProperty]
        : effect.getKeyframes().flatMap((k) => Object.keys(k).filter((p) => !["offset", "easing", "composite", "computedOffset"].includes(p)));
    if (!props.some((p) => moves.test(p.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase())))) continue;
    const finite = effect.getTiming().iterations !== Infinity;
    if (inView.some((r) => target.contains(r) || (finite && r.contains(target)))) still = false;
  }
  if (!still) b.motionSeen = true;
  let ready: unknown = false;
  try {
    ready = window.__benchProbes[arg.ready.probe](arg.ready.arg);
  } catch {
    ready = false;
  }
  if (typeof ready === "string") return false;
  return still && !!ready;
}

/** The next pointerdown or Enter keydown in the page starts the clock. */
export async function arm(page: Page): Promise<void> {
  await page.evaluate(() => {
    window.__bench.t0 = null;
    window.__bench.armed = true;
    window.__bench.motionSeen = false;
  });
}

/** Whether rows were seen fading or moving since the last arm(). */
export async function motionSeen(page: Page): Promise<boolean> {
  return page.evaluate(() => window.__bench.motionSeen);
}

/** A request the page made, as Playwright saw it, on the page's performance.now() clock. */
export interface NetEntry {
  method: string;
  url: string;
  postData: string;
  /** Request start, first byte, response end (page clock, ms); end is null until it finished. */
  start: number;
  firstByte: number | null;
  end: number | null;
  /** Wait from the request being sent to the first byte (≈ the server's time), ms. */
  wait: number | null;
  bytes: number | null;
}

/**
 * Record every request of `page` from now on, with Playwright's timing
 * (wall-clock start + offsets) moved onto the page's clock through
 * performance.timeOrigin. stop() returns them.
 */
export async function startNetLog(page: Page): Promise<{ stop(): Promise<NetEntry[]> }> {
  const origin = await page.evaluate(() => performance.timeOrigin);
  const entries: NetEntry[] = [];
  const pending = new Set<Promise<void>>();
  const onFinished = (req: import("playwright").Request) => {
    const p = (async () => {
      const t = req.timing();
      if (!t || t.startTime <= 0) return;
      const at = (off: number) => (off >= 0 ? t.startTime - origin + off : null);
      const sizes = await req.sizes().catch(() => null);
      entries.push({
        method: req.method(),
        url: req.url(),
        postData: req.postData() ?? "",
        start: t.startTime - origin,
        firstByte: at(t.responseStart),
        end: at(t.responseEnd),
        wait: t.requestStart >= 0 && t.responseStart >= 0 ? t.responseStart - t.requestStart : null,
        bytes: sizes ? sizes.responseBodySize + sizes.responseHeadersSize : null,
      });
    })();
    pending.add(p);
    p.finally(() => pending.delete(p));
  };
  page.on("requestfinished", onFinished);
  return {
    async stop() {
      page.off("requestfinished", onFinished);
      await Promise.allSettled([...pending]);
      return entries;
    },
  };
}

/** Run a probe in the page and return what it returns. */
export async function probe<T = unknown>(page: Page, name: string, arg?: unknown): Promise<T> {
  return (await page.evaluate(({ name, arg }) => window.__benchProbes[name](arg), { name, arg })) as T;
}

/**
 * The in-page wait behind every timed end point: check probe `name` on
 * every animation frame until it is truthy, then one more frame; the
 * promise (window.__bench.watches[key]) resolves with that frame's
 * performance.now(). Rejects on timeout, or at once when the probe returns
 * "dnf: <reason>". With afterInput, checking starts only once the armed
 * input (pointerdown / Enter) has been seen, so a wait started before the
 * click cannot end on the screen before it.
 */
function startWatch(key: string, name: string, arg: unknown, timeoutMs: number, afterInput: boolean): void {
  const b = window.__bench;
  b.watches[key] = new Promise<number>((resolve, reject) => {
    const started = performance.now();
    const check = () => {
      if (afterInput && b.t0 === null) {
        if (performance.now() - started > timeoutMs) reject(new Error(`timeout waiting for the input before ${name}`));
        else requestAnimationFrame(check);
        return;
      }
      let ok: unknown = false;
      try {
        ok = window.__benchProbes[name](arg);
      } catch {
        ok = false;
      }
      if (typeof ok === "string" && ok.startsWith("dnf:")) {
        reject(new Error(ok.slice(4).trim()));
      } else if (ok) {
        requestAnimationFrame(() => resolve(performance.now()));
      } else if (performance.now() - started > timeoutMs) {
        reject(new Error(`timeout waiting for ${name}`));
      } else {
        requestAnimationFrame(check);
      }
    };
    check();
  });
  // Read by watchResult(); keep an unread rejection from being reported.
  b.watches[key].catch(() => {});
}

/**
 * Start a wait in the page BEFORE the input that starts the clock (see
 * startWatch), then collect it with watchResult() after the input. Waiting
 * in a page.evaluate issued after the input would start late: Playwright's
 * click() and press() return only once the page has handled the event, which
 * on a busy page can be hundreds of ms after the rows are already shown.
 */
export async function watch(page: Page, key: string, name: string, arg: unknown, timeoutMs: number): Promise<void> {
  await page.evaluate(({ key, name, arg, timeoutMs }) => window.__bench.watch(key, name, arg, timeoutMs, true), { key, name, arg, timeoutMs });
}

/** The end time of a wait started by watch() or installProbes' onLoad (page clock); throws as the wait did. */
export async function watchResult(page: Page, key: string, timeoutMs: number): Promise<number> {
  return page.evaluate(
    ({ key, timeoutMs }) =>
      new Promise<number>((resolve, reject) => {
        const started = performance.now();
        const get = () => {
          const w = window.__bench?.watches?.[key];
          if (w) w.then(resolve, reject);
          else if (performance.now() - started > timeoutMs) reject(new Error(`no wait ${key} in this page`));
          else setTimeout(get, 5);
        };
        get();
      }),
    { key, timeoutMs },
  );
}

/**
 * Wait until probe `name` is truthy, then one more frame; returns that
 * frame's performance.now(). Starts checking only when the evaluate gets
 * through: for timed end points use watch() or installProbes' onLoad instead.
 */
export async function waitPainted(page: Page, name: string, arg: unknown, timeoutMs: number): Promise<number> {
  const key = `w${Math.random().toString(36).slice(2)}`;
  await page.evaluate(({ key, name, arg, timeoutMs }) => window.__bench.watch(key, name, arg, timeoutMs, false), { key, name, arg, timeoutMs });
  return watchResult(page, key, timeoutMs);
}

/** The start time recorded by the last armed input (pointerdown / Enter). */
export async function inputStart(page: Page): Promise<number> {
  const t0 = await page.evaluate(() => window.__bench.t0);
  if (t0 === null) throw new Error("no input event was recorded");
  return t0;
}

export async function startRecording(page: Page): Promise<void> {
  await page.evaluate(() => {
    const b = window.__bench;
    b.frames = [];
    b.longTasks = [];
    b.longTaskStarts = [];
    b.lastFrame = 0;
    b.recording = true;
  });
}

export async function stopRecording(page: Page): Promise<{ frames: number[]; longTasks: number[]; longTaskStarts: number[] }> {
  return page.evaluate(() => {
    const b = window.__bench;
    b.recording = false;
    return { frames: b.frames.slice(), longTasks: b.longTasks.slice(), longTaskStarts: b.longTaskStarts.slice() };
  });
}

export function percentile(values: number[], p: number): number {
  if (!values.length) return NaN;
  const s = [...values].sort((a, b) => a - b);
  const idx = (p / 100) * (s.length - 1);
  const lo = Math.floor(idx);
  const hi = Math.ceil(idx);
  return s[lo] + (s[hi] - s[lo]) * (idx - lo);
}

/** One sample per line: the raw data summarize.py reads. */
export class SampleWriter {
  static readonly header = "run,product,setup,metric,iteration,sample,value,unit,note";
  constructor(
    private path: string,
    private run: string,
    private product: string,
    private setup: string,
  ) {
    if (!existsSync(path)) writeFileSync(path, SampleWriter.header + "\n");
  }

  write(metric: string, iteration: number, sample: string | number, value: number | null, unit: string, note = ""): void {
    const v = value === null || Number.isNaN(value) ? "" : String(Math.round(value * 1000) / 1000);
    const cells = [this.run, this.product, this.setup, metric, String(iteration), String(sample), v, unit, note];
    appendFileSync(this.path, cells.map(csvCell).join(",") + "\n");
    const shown = v === "" ? `did not finish (${note})` : `${v} ${unit}`;
    console.log(`  ${metric} #${iteration}${sample !== "" ? ` [${sample}]` : ""}: ${shown}`);
  }
}

function csvCell(s: string): string {
  return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
}

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
