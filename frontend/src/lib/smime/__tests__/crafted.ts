/** Messages made from the fixtures for tests: parts added where they do not belong. */

const latin1 = (b: Uint8Array) => Array.from(b, (c) => String.fromCharCode(c)).join("");

/** `mime` (a multipart/signed) with `extra` added as a part after its signature. */
export function withPartAfterSignature(mime: Uint8Array, extra: string): Uint8Array<ArrayBuffer> {
  const s = latin1(mime);
  const boundary = /boundary="?([^";\r\n]+)"?/i.exec(s)![1];
  const close = s.lastIndexOf(`--${boundary}--`);
  const out = `${s.slice(0, close)}--${boundary}\r\n${extra}\r\n${s.slice(close)}`;
  return Uint8Array.from(out, (c) => c.charCodeAt(0));
}
