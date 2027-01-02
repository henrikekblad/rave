/**
 * Translating a whole message, block by block, in batches: the first batch
 * (the top of the message, what the reader sees) is shown as soon as it is
 * done, the rest when all of it is.
 */
import { htmlBlocks, textBlocks, type Block } from "./blocks";
import type { Translator } from "./engine";

export interface MessageBody {
  html: string | null;
  text: string | null;
}

/** Blocks in batches of at most `chars` characters and `texts` blocks (one block alone may be longer). */
export function batches(blocks: Block[], chars: number, texts: number): Block[][] {
  const out: Block[][] = [];
  let batch: Block[] = [];
  let size = 0;
  for (const b of blocks) {
    if (batch.length && (size + b.source.length > chars || batch.length >= texts)) {
      out.push(batch);
      batch = [];
      size = 0;
    }
    batch.push(b);
    size += b.source.length;
  }
  if (batch.length) out.push(batch);
  return out;
}

/**
 * `body` translated with `translator`; `onPartial` gets the message with its
 * first batch translated when there is more to come. Stops (throws an
 * AbortError) when `signal` aborts.
 */
export async function translateMessage(
  body: MessageBody,
  translator: Translator,
  onPartial: (partial: MessageBody) => void,
  signal?: AbortSignal,
): Promise<MessageBody> {
  const message = body.html ? htmlBlocks(body.html) : textBlocks(body.text ?? "");
  const current = (): MessageBody =>
    "html" in message ? { html: message.html(), text: body.text } : { html: null, text: message.text() };
  const groups = batches(message.blocks, translator.batchChars, translator.batchTexts);
  for (let i = 0; i < groups.length; i++) {
    signal?.throwIfAborted();
    const group = groups[i];
    const out = await translator.translate(
      group.map((b) => b.source),
      group[0].html,
    );
    signal?.throwIfAborted();
    const again: Block[] = [];
    group.forEach((b, j) => {
      const t = out[j] ?? b.source;
      if (b.keepsElements && !b.keepsElements(t)) again.push(b);
      else b.apply(t);
    });
    // Blocks whose inline elements lost their text: their texts one by one.
    const pieces = again.flatMap((b) => b.pieces ?? []);
    if (pieces.length) {
      const done: string[] = [];
      for (const chunk of batches(pieces.map((p) => ({ source: p, html: true, apply: () => {} })), translator.batchChars, translator.batchTexts)) {
        done.push(...(await translator.translate(chunk.map((c) => c.source), true)));
        signal?.throwIfAborted();
      }
      let at = 0;
      for (const b of again) {
        const n = b.pieces?.length ?? 0;
        b.applyPieces?.(done.slice(at, at + n));
        at += n;
      }
    }
    if (i === 0 && groups.length > 1) onPartial(current());
  }
  return current();
}
