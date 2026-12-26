// Timing helpers for the client suite (design §3, "Client").
//
// Every time is wall-clock in the browser: performance.now() in the page.
//   * page loads start at navigation start (performance.now() == 0);
//   * clicks start at the pointerdown event's timeStamp, key presses at the
//     keydown's (both in the same clock as performance.now());
//   * a time ends at the first requestAnimationFrame after the adapter's
//     "ready" probe returned true, i.e. once the element is attached AND the
//     frame that shows it has been produced.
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
      lastFrame: number;
    };
    __benchProbes: Record<string, Probe>;
  }
}

/** Install the timing helpers and the adapter's probes in every page of the context. */
export async function installProbes(context: BrowserContext, probes: Record<string, Probe>): Promise<void> {
  const probeSrc = Object.entries(probes)
    .map(([name, fn]) => `${JSON.stringify(name)}: (${fn.toString()})`)
    .join(",\n");
  // tsx/esbuild (keepNames) wraps named inner functions in __name(); give
  // the page a no-op one so transpiled probes run there.
  const content = `(() => {
  if (!globalThis.__name) globalThis.__name = (f) => f;
  if (window.__bench) return;
  const b = { t0: null, armed: false, recording: false, frames: [], longTasks: [], lastFrame: 0 };
  window.__bench = b;
  window.__benchProbes = {${probeSrc}};
  const arm = (e) => { if (b.armed) { b.t0 = e.timeStamp; b.armed = false; } };
  addEventListener("pointerdown", arm, true);
  addEventListener("keydown", (e) => { if (e.key === "Enter") arm(e); }, true);
  try {
    new PerformanceObserver((list) => {
      if (!b.recording) return;
      for (const e of list.getEntries()) b.longTasks.push(e.duration);
    }).observe({ type: "longtask", buffered: false });
  } catch {}
  const tick = (t) => {
    if (b.recording && b.lastFrame) b.frames.push(t - b.lastFrame);
    b.lastFrame = t;
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
})();`;
  await context.addInitScript({ content });
}

/** The next pointerdown or Enter keydown in the page starts the clock. */
export async function arm(page: Page): Promise<void> {
  await page.evaluate(() => {
    window.__bench.t0 = null;
    window.__bench.armed = true;
  });
}

/** Run a probe in the page and return what it returns. */
export async function probe<T = unknown>(page: Page, name: string, arg?: unknown): Promise<T> {
  return (await page.evaluate(({ name, arg }) => window.__benchProbes[name](arg), { name, arg })) as T;
}

/**
 * Wait until probe `name` is truthy, then one more frame; returns that
 * frame's performance.now(). Throws on timeout, or at once when the probe
 * returns "dnf: <reason>".
 */
export async function waitPainted(page: Page, name: string, arg: unknown, timeoutMs: number): Promise<number> {
  return page.evaluate(
    ({ name, arg, timeoutMs }) =>
      new Promise<number>((resolve, reject) => {
        const started = performance.now();
        const check = () => {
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
      }),
    { name, arg, timeoutMs },
  );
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
    b.lastFrame = 0;
    b.recording = true;
  });
}

export async function stopRecording(page: Page): Promise<{ frames: number[]; longTasks: number[] }> {
  return page.evaluate(() => {
    const b = window.__bench;
    b.recording = false;
    return { frames: b.frames.slice(), longTasks: b.longTasks.slice() };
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
