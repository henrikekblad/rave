/*
 * Rave: translating a message in the browser with Bergamot (Mozilla's engine
 * of Firefox Translations). Runs as a classic worker beside the page
 * (lib/translate/bergamot.ts starts it); the engine and the language models
 * come from the page, which gets them from Rave's server
 * (/api/translate/files/...). No text leaves this worker except back to the
 * page.
 *
 * bergamot-translator.js beside this file is the engine's glue from Firefox
 * (toolkit/components/translations/bergamot-translator, release v0.6.0,
 * Mozilla Public License 2.0), unchanged. The model settings below follow
 * Firefox's translations-engine.worker.js.
 *
 * Messages (each with an id, answered with { id, ... } or { id, error }):
 *   { type: "init", wasm: ArrayBuffer }                  start the engine
 *   { type: "load", key, from, to, files: { model|lex|vocab|srcvocab|trgvocab: { name, buffer } } }
 *                                                        load a pair (key "sv>en")
 *   { type: "translate", path: ["sv>en"] or ["sv>en", "en>de"], texts: [..], html }
 *                                                        -> { texts }
 *   { type: "unload", key }                              free a pair's memory
 */
/* global loadBergamot */
importScripts("bergamot-translator.js");

/** Aligned memory the engine wants per file type. */
const ALIGNMENT = { model: 256, lex: 64, vocab: 64, srcvocab: 64, trgvocab: 64 };

let bergamot = null;
let service = null;
const models = new Map();

function init(wasm) {
  if (bergamot) return Promise.resolve();
  return new Promise((resolve, reject) => {
    const instance = loadBergamot({
      // 40 MiB to start with, growing as needed (as Firefox does).
      INITIAL_MEMORY: 41943040,
      print: () => {},
      printErr: () => {},
      onAbort: () => reject(new Error("engine aborted")),
      onRuntimeInitialized: async () => {
        await Promise.resolve();
        bergamot = instance;
        service = new bergamot.BlockingService({ cacheSize: 0 });
        resolve();
      },
      wasmBinary: wasm,
    });
  });
}

function config(modelName) {
  const settings = {
    "beam-size": "1",
    normalize: "1.0",
    "word-penalty": "0",
    "max-length-break": "128",
    "mini-batch-words": "1024",
    workspace: "128",
    "max-length-factor": "2.0",
    "skip-cost": "true",
    "cpu-threads": "0",
    quiet: "true",
    "quiet-translation": "true",
    "gemm-precision": modelName.endsWith("intgemm8.bin") ? "int8shiftAll" : "int8shiftAlphaAll",
    alignment: "soft",
  };
  // The engine reads YAML and wants this indentation.
  const indent = "            ";
  let text = "\n";
  for (const [key, value] of Object.entries(settings)) text += `${indent}${key}: ${value}\n`;
  return text + indent;
}

function aligned(type, buffer) {
  const memory = new bergamot.AlignedMemory(buffer.byteLength, ALIGNMENT[type]);
  memory.getByteArrayView().set(new Uint8Array(buffer));
  return memory;
}

function load(key, from, to, files) {
  if (models.has(key)) return;
  if (!files.model || !(files.vocab || (files.srcvocab && files.trgvocab))) throw new Error("incomplete model");
  const vocabs = new bergamot.AlignedMemoryList();
  if (files.vocab) {
    vocabs.push_back(aligned("vocab", files.vocab.buffer));
  } else {
    vocabs.push_back(aligned("srcvocab", files.srcvocab.buffer));
    vocabs.push_back(aligned("trgvocab", files.trgvocab.buffer));
  }
  const model = new bergamot.TranslationModel(
    from,
    to,
    config(files.model.name),
    aligned("model", files.model.buffer),
    files.lex ? aligned("lex", files.lex.buffer) : null,
    vocabs,
    null,
  );
  models.set(key, model);
}

function translate(path, texts, html) {
  const messages = new bergamot.VectorString();
  const options = new bergamot.VectorResponseOptions();
  let responses = null;
  try {
    for (const text of texts) {
      messages.push_back(text);
      options.push_back({ qualityScores: false, alignment: true, html });
    }
    const chain = path.map((key) => {
      const m = models.get(key);
      if (!m) throw new Error(`model ${key} not loaded`);
      return m;
    });
    responses =
      chain.length === 1
        ? service.translate(chain[0], messages, options)
        : service.translateViaPivoting(chain[0], chain[1], messages, options);
    const out = [];
    for (let i = 0; i < responses.size(); i++) out.push(responses.get(i).getTranslatedText());
    return out;
  } finally {
    messages.delete();
    options.delete();
    if (responses) responses.delete();
  }
}

self.onmessage = async (event) => {
  const { id, type } = event.data;
  try {
    if (type === "init") {
      await init(event.data.wasm);
      self.postMessage({ id });
    } else if (type === "load") {
      load(event.data.key, event.data.from, event.data.to, event.data.files);
      self.postMessage({ id });
    } else if (type === "translate") {
      self.postMessage({ id, texts: translate(event.data.path, event.data.texts, event.data.html) });
    } else if (type === "unload") {
      const m = models.get(event.data.key);
      if (m) m.delete();
      models.delete(event.data.key);
      self.postMessage({ id });
    }
  } catch (error) {
    self.postMessage({ id, error: String((error && error.message) || error) });
  }
};
