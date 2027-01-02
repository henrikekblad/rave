import { createHash } from "node:crypto";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeCacheStorage } from "@/test/fakeCaches";
import { ApiRequestError } from "@/lib/apiErrors";

const api = vi.hoisted(() => ({ response: vi.fn(), post: vi.fn() }));
vi.mock("@/lib/api", () => ({ apiResponse: api.response, apiPost: api.post }));

import { bergamotTranslator, failureOf, libreTranslator, resetBergamotForTests, TranslateError, type TranslateInfo } from "../engine";
import { sourceLanguages, translationPath, neverWith, parseNever } from "../languages";

const hex = (b: Uint8Array) => createHash("sha256").update(b).digest("hex");
const ENGINE = new Uint8Array([0, 97, 115, 109, 1, 2, 3]);
const MODEL = new Uint8Array(300).fill(7);
const VOCAB = new Uint8Array(100).fill(9);

/** What the worker was sent. */
let posted: Record<string, unknown>[] = [];

class FakeWorker {
  onmessage: ((e: MessageEvent) => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(public url: string) {}
  postMessage(msg: Record<string, unknown>) {
    posted.push(msg);
    const reply =
      msg.type === "translate" ? { id: msg.id, texts: (msg.texts as string[]).map((t) => `[${(msg.path as string[]).join("|")}] ${t}`) } : { id: msg.id };
    queueMicrotask(() => this.onmessage?.({ data: reply } as MessageEvent));
  }
  terminate() {}
}

const info: TranslateInfo = {
  engine: "bergamot",
  pairs: [
    { from: "de", to: "en" },
    { from: "en", to: "sv" },
  ],
  engine_file: hex(ENGINE),
  engine_size: ENGINE.length,
};

function serve(paths: string[]) {
  api.response.mockImplementation(async (path: string) => {
    paths.push(path);
    if (path === "/translate/models/de/en") {
      return new Response(
        JSON.stringify({
          files: [
            { file_type: "model", name: "model.deen.intgemm.alphas.bin", sha256: hex(MODEL), size: MODEL.length },
            { file_type: "vocab", name: "vocab.deen.spm", sha256: hex(VOCAB), size: VOCAB.length },
          ],
        }),
      );
    }
    if (path === "/translate/models/en/sv") {
      return new Response(JSON.stringify({ files: [{ file_type: "model", name: "model.ensv.bin", sha256: hex(MODEL), size: MODEL.length }, { file_type: "vocab", name: "v", sha256: hex(VOCAB), size: VOCAB.length }] }));
    }
    const sha = path.replace("/translate/files/", "");
    const bytes = [ENGINE, MODEL, VOCAB].find((b) => hex(b) === sha);
    if (!bytes) throw new ApiRequestError({ code: "TRANSLATE_NO_MODEL", message: "no" }, 404);
    return new Response(bytes.slice());
  });
}

beforeEach(() => {
  posted = [];
  api.response.mockReset();
  api.post.mockReset();
  vi.stubGlobal("Worker", FakeWorker);
  vi.stubGlobal("caches", new FakeCacheStorage());
});

afterEach(() => {
  resetBergamotForTests();
  vi.unstubAllGlobals();
});

describe("bergamotTranslator", () => {
  it("downloads the engine and the models once, with progress, and translates in the worker", async () => {
    const paths: string[] = [];
    serve(paths);
    const progress: [number, number][] = [];
    const t = await bergamotTranslator(info, [{ from: "de", to: "en" }], (l, total) => progress.push([l, total]));
    expect(progress[0]).toEqual([0, ENGINE.length + MODEL.length + VOCAB.length]);
    expect(progress.at(-1)).toEqual([ENGINE.length + MODEL.length + VOCAB.length, ENGINE.length + MODEL.length + VOCAB.length]);
    expect(posted.map((m) => m.type)).toEqual(["init", "load"]);
    expect(posted[1]).toMatchObject({ key: "de>en", from: "de", to: "en" });
    expect(Object.keys(posted[1].files as object).sort()).toEqual(["model", "vocab"]);
    expect(await t.translate(["Hallo <b data-t=\"0\">Welt</b>"], true)).toEqual(['[de>en] Hallo <b data-t="0">Welt</b>']);
    expect(posted.at(-1)).toMatchObject({ type: "translate", html: true });

    // The same pair again: nothing downloaded, nothing loaded.
    const before = paths.length;
    await bergamotTranslator(info, [{ from: "de", to: "en" }], () => {});
    expect(paths.length).toBe(before);
    expect(posted.filter((m) => m.type === "load")).toHaveLength(1);

    // Through English: the second pair's files are in this browser already (same hashes here): none fetched.
    const t2 = await bergamotTranslator(info, [{ from: "de", to: "en" }, { from: "en", to: "sv" }], () => {});
    expect(paths.filter((p) => p.startsWith("/translate/files/")).length).toBe(3);
    expect(await t2.translate(["Hallo"], false)).toEqual(["[de>en|en>sv] Hallo"]);
  });

  // Checked where the browser has SubtleCrypto (every secure context).
  it.skipIf(!globalThis.crypto?.subtle)("refuses a file that does not match its hash", async () => {
    api.response.mockImplementation(async (path: string) =>
      path.startsWith("/translate/models/") ? new Response(JSON.stringify({ files: [] })) : new Response(new Uint8Array([1, 2, 3])),
    );
    await expect(bergamotTranslator(info, [{ from: "de", to: "en" }], () => {})).rejects.toMatchObject({ kind: "unavailable" });
  });

  it("needs the engine from the server", async () => {
    await expect(bergamotTranslator({ ...info, engine_file: null }, [{ from: "de", to: "en" }], () => {})).rejects.toBeInstanceOf(TranslateError);
  });
});

describe("failures and LibreTranslate", () => {
  it("tells the failures apart", () => {
    expect(failureOf(new ApiRequestError({ code: "TRANSLATE_NO_MODEL", message: "" }, 404))).toBe("noModel");
    expect(failureOf(new ApiRequestError({ code: "TRANSLATE_UNAVAILABLE", message: "", detail: "download" }, 502))).toBe("unavailable");
    expect(failureOf(new ApiRequestError({ code: "TRANSLATE_UNAVAILABLE", message: "", detail: "server" }, 502))).toBe("server");
    expect(failureOf(new TranslateError("engine"))).toBe("engine");
    expect(failureOf(new TypeError("Failed to fetch"))).toBe("network");
  });

  it("sends the blocks to the server", async () => {
    api.post.mockResolvedValue({ texts: ["Hello"] });
    const t = libreTranslator("de", "en");
    expect(await t.translate(["Hallo"], true)).toEqual(["Hello"]);
    expect(api.post).toHaveBeenCalledWith("/translate/text", { from: "de", to: "en", format: "html", texts: ["Hallo"] });
  });
});

describe("language pairs", () => {
  const pairs = [
    { from: "de", to: "en" },
    { from: "en", to: "sv" },
    { from: "sv", to: "en" },
  ];
  it("goes through English where there is no direct model", () => {
    expect(translationPath(pairs, "de", "en", true)).toEqual([{ from: "de", to: "en" }]);
    expect(translationPath(pairs, "de", "sv", true)).toEqual([
      { from: "de", to: "en" },
      { from: "en", to: "sv" },
    ]);
    expect(translationPath(pairs, "de", "sv", false)).toBeNull();
    expect(translationPath(pairs, "sv", "de", true)).toBeNull();
    expect(translationPath(pairs, "sv", "sv", true)).toBeNull();
    expect(sourceLanguages(pairs, "sv", true)).toEqual(["de", "en"]);
  });

  it("keeps the never list sorted and without repeats", () => {
    expect(neverWith("sv,de", "fr", true)).toBe("de,fr,sv");
    expect(neverWith("de,fr", "de", false)).toBe("fr");
    expect(neverWith("", "de", true)).toBe("de");
    expect(parseNever(" de, ,sv")).toEqual(["de", "sv"]);
  });
});
