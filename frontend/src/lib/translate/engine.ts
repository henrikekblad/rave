/**
 * The engines that translate a message's blocks: Bergamot in a worker in
 * this browser (the default), or the server's LibreTranslate.
 *
 * Bergamot's engine and models come from Rave's server (which fetched and
 * checked them from Mozilla) and are kept in the browser's Cache Storage,
 * by their hash, so a language pair is downloaded once per browser. The
 * message's text never leaves this browser.
 */
import { apiPost, apiResponse } from "@/lib/api";
import { ApiRequestError } from "@/lib/apiErrors";
import { pairKey, type LanguagePair } from "./languages";

/** What the server says about translation (`GET /api/translate`). */
export interface TranslateInfo {
  engine: "bergamot" | "libretranslate";
  pairs: LanguagePair[];
  /** Bergamot: the engine's file and size. */
  engine_file: string | null;
  engine_size: number | null;
}

/** A pair's files (`GET /api/translate/models/{from}/{to}`). */
interface ModelFile {
  file_type: "model" | "lex" | "vocab" | "srcvocab" | "trgvocab";
  name: string;
  sha256: string;
  size: number;
}

/** Why a translation failed, for the reader. */
export type TranslateFailure = "unavailable" | "noModel" | "engine" | "server" | "network";

export class TranslateError extends Error {
  readonly kind: TranslateFailure;
  constructor(kind: TranslateFailure, message?: string) {
    super(message ?? kind);
    this.kind = kind;
  }
}

/** The failure of an error from the server, a download or the worker. */
export function failureOf(e: unknown): TranslateFailure {
  if (e instanceof TranslateError) return e.kind;
  if (e instanceof ApiRequestError) {
    if (e.code === "TRANSLATE_NO_MODEL") return "noModel";
    if (e.code === "TRANSLATE_UNAVAILABLE") return e.detail === "server" ? "server" : "unavailable";
    return "unavailable";
  }
  return "network";
}

/** Translates blocks: HTML (escaped text with placeholder tags) or plain text. */
export interface Translator {
  translate(texts: string[], html: boolean): Promise<string[]>;
  /** The most characters to send at once. */
  batchChars: number;
  batchTexts: number;
}

/** Bytes downloaded so far and in all (what is already in this browser counts as done). */
export type Progress = (loaded: number, total: number) => void;

// ---------------------------------------------------------------------------
// Bergamot

const CACHE = "rave-translate-v1";
const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";

async function openCache(): Promise<Cache | null> {
  try {
    return typeof caches === "undefined" ? null : await caches.open(CACHE);
  } catch {
    return null;
  }
}

/** The key a file is kept under in Cache Storage (the same for every account). */
function cacheKey(sha256: string): string {
  return `${BASE}/api/translate/files/${sha256}`;
}

async function sha256Hex(buffer: ArrayBuffer): Promise<string | null> {
  try {
    if (!globalThis.crypto?.subtle) return null;
    const digest = await crypto.subtle.digest("SHA-256", buffer);
    return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
  } catch {
    return null;
  }
}

/** A file kept in this browser, else downloaded (reporting each piece) and kept. */
async function fetchFile(sha256: string, onBytes: (n: number) => void, signal?: AbortSignal): Promise<ArrayBuffer> {
  const cache = await openCache();
  const hit = await cache?.match(cacheKey(sha256)).catch(() => undefined);
  if (hit) {
    const buffer = await hit.arrayBuffer();
    onBytes(buffer.byteLength);
    return buffer;
  }
  const res = await apiResponse(`/translate/files/${sha256}`, signal);
  const chunks: Uint8Array[] = [];
  let length = 0;
  const reader = res.body?.getReader();
  if (reader) {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      chunks.push(value);
      length += value.byteLength;
      onBytes(value.byteLength);
    }
  } else {
    const all = new Uint8Array(await res.arrayBuffer());
    chunks.push(all);
    length = all.byteLength;
    onBytes(length);
  }
  const bytes = new Uint8Array(length);
  let at = 0;
  for (const c of chunks) {
    bytes.set(c, at);
    at += c.byteLength;
  }
  // Checked again here where the browser can (the server checked it against Mozilla's hash).
  const hash = await sha256Hex(bytes.buffer);
  if (hash !== null && hash !== sha256) throw new TranslateError("unavailable", "file does not match its hash");
  // The response keeps a copy: the buffer itself goes to the worker.
  await cache?.put(cacheKey(sha256), new Response(bytes)).catch(() => undefined);
  return bytes.buffer;
}

async function isKept(sha256: string): Promise<boolean> {
  const cache = await openCache();
  return !!(await cache?.match(cacheKey(sha256)).catch(() => undefined));
}

type Pending = { resolve: (v: unknown) => void; reject: (e: Error) => void };

/** The worker, started once per page, with the engine and the pairs it has loaded. */
class BergamotWorker {
  private worker: Worker;
  private next = 1;
  private pending = new Map<number, Pending>();
  engine: Promise<void> | null = null;
  pairs = new Map<string, Promise<void>>();

  constructor() {
    this.worker = new Worker(`${BASE}/translate/worker.js`);
    this.worker.onmessage = (e: MessageEvent<{ id: number; error?: string }>) => {
      const p = this.pending.get(e.data.id);
      if (!p) return;
      this.pending.delete(e.data.id);
      if (e.data.error) p.reject(new TranslateError("engine", e.data.error));
      else p.resolve(e.data);
    };
    this.worker.onerror = () => {
      for (const p of this.pending.values()) p.reject(new TranslateError("engine", "worker failed"));
      this.pending.clear();
    };
  }

  call<T>(message: Record<string, unknown>, transfer: Transferable[] = []): Promise<T> {
    const id = this.next++;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve: resolve as (v: unknown) => void, reject });
      this.worker.postMessage({ ...message, id }, transfer);
    });
  }

  terminate() {
    this.worker.terminate();
  }
}

let shared: BergamotWorker | null = null;

function workerInstance(): BergamotWorker {
  if (!shared) shared = new BergamotWorker();
  return shared;
}

/** For tests: forget the worker. */
export function resetBergamotForTests() {
  shared?.terminate();
  shared = null;
}

/**
 * Bergamot for `path` (one pair, or two through English): the engine and
 * the models downloaded first where this browser does not have them yet.
 */
export async function bergamotTranslator(info: TranslateInfo, path: LanguagePair[], onProgress: Progress, signal?: AbortSignal): Promise<Translator> {
  if (!info.engine_file) throw new TranslateError("unavailable", "no engine");
  if (typeof Worker === "undefined" || typeof WebAssembly === "undefined") throw new TranslateError("engine", "no WebAssembly");
  const w = workerInstance();

  const manifests = await Promise.all(
    path.map(async (p) => ({
      pair: p,
      files: w.pairs.has(pairKey(p.from, p.to)) ? [] : (await apiGetJson<{ files: ModelFile[] }>(`/translate/models/${p.from}/${p.to}`, signal)).files,
    })),
  );
  // What is still to come over the network, for the progress.
  const engineFile = info.engine_file;
  const wanted = [
    ...(w.engine ? [] : [{ sha256: engineFile, size: info.engine_size ?? 0 }]),
    ...manifests.flatMap((m) => m.files),
  ];
  const kept = await Promise.all(wanted.map((f) => isKept(f.sha256)));
  const total = wanted.reduce((n, f, i) => n + (kept[i] ? 0 : f.size), 0);
  let loaded = 0;
  onProgress(0, total);
  const counter = (sha256: string) => (n: number) => {
    if (kept[wanted.findIndex((f) => f.sha256 === sha256)]) return;
    loaded += n;
    onProgress(Math.min(loaded, total), total);
  };

  if (!w.engine) {
    w.engine = fetchFile(engineFile, counter(engineFile), signal).then((wasm) => w.call<void>({ type: "init", wasm }, [wasm]));
    w.engine.catch(() => {
      w.engine = null;
    });
  }
  await w.engine;

  for (const m of manifests) {
    const key = pairKey(m.pair.from, m.pair.to);
    if (!w.pairs.has(key)) {
      const loading = (async () => {
        const files: Record<string, { name: string; buffer: ArrayBuffer }> = {};
        for (const f of m.files) files[f.file_type] = { name: f.name, buffer: await fetchFile(f.sha256, counter(f.sha256), signal) };
        await w.call<void>({ type: "load", key, from: m.pair.from, to: m.pair.to, files }, Object.values(files).map((f) => f.buffer));
      })();
      w.pairs.set(key, loading);
      loading.catch(() => w.pairs.delete(key));
    }
    await w.pairs.get(key);
  }

  const keys = path.map((p) => pairKey(p.from, p.to));
  return {
    batchChars: 1500,
    batchTexts: 50,
    translate: async (texts, html) => (await w.call<{ texts: string[] }>({ type: "translate", path: keys, texts, html })).texts,
  };
}

async function apiGetJson<T>(path: string, signal?: AbortSignal): Promise<T> {
  return (await apiResponse(path, signal)).json() as Promise<T>;
}

// ---------------------------------------------------------------------------
// LibreTranslate

/** The server's LibreTranslate (`TRANSLATE_URL`): the blocks go to Rave's server and on to it. */
export function libreTranslator(from: string, to: string): Translator {
  return {
    // The server's limits are 100 texts and 50,000 characters at once.
    batchChars: 20_000,
    batchTexts: 100,
    translate: async (texts, html) =>
      (await apiPost<{ texts: string[] }>("/translate/text", { from, to, format: html ? "html" : "text", texts })).texts,
  };
}
