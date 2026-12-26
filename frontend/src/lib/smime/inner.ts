/**
 * The signature inside a message decrypted in the browser (signed, then
 * encrypted, as Outlook sends it), readied to be checked on the server
 * without the message: the server never sees the decrypted text.
 *
 * The server checks signatures (its roots, the chain at signing time, the
 * certificate kept for encrypting to the sender later), so the browser
 * sends it what that needs and nothing more: the signature without the
 * content (CMS signed-data in the detached form) and the digest of what was
 * signed, made with the digest algorithm the signature names.
 *
 * - `multipart/signed`: the first part, header included, in canonical form
 *   (CRLF line ends, as S/MIME signs it) is hashed; `smime.p7s` goes as it is.
 *   Only that part shows: a part after the signature (`outside`) is not
 *   covered by it, is not shown, and the signature is not valid.
 * - `application/pkcs7-mime; smime-type=signed-data` (opaque): the content
 *   is taken out of the signature (`ber.ts`, byte for byte), hashed, and shown
 *   as the message; the signature goes without it.
 *
 * A signature this cannot ready (a digest WebCrypto lacks, a signature it
 * cannot read) is "not checked": the message still shows, and nothing of it
 * is sent.
 */

import * as pkijs from "pkijs";
import { detachContent } from "./ber";
import { b64, subtle } from "./seal";

/** Digest algorithms WebCrypto has (SHA-224 it lacks). */
const DIGESTS: Record<string, string> = {
  "1.3.14.3.2.26": "SHA-1",
  "2.16.840.1.101.3.4.2.1": "SHA-256",
  "2.16.840.1.101.3.4.2.2": "SHA-384",
  "2.16.840.1.101.3.4.2.3": "SHA-512",
};

const SIGNED_DATA = "1.2.840.113549.1.7.2";

/** What `POST …/smime-signature` takes. */
export type SignatureCheck = {
  /** The signed-data without its content (base64). */
  signature: string;
  digest_algorithm: string;
  /** The digest of what was signed (base64). */
  digest: string;
  opaque: boolean;
};

/**
 * The decrypted message with its signature readied, `mime` being what to
 * show. `outside`: a multipart/signed with parts after its signature, which
 * the signature does not cover (not shown; never a valid signature).
 */
export type InnerSignature =
  | { kind: "none"; mime: Uint8Array<ArrayBuffer> }
  | { kind: "check"; mime: Uint8Array<ArrayBuffer>; check: SignatureCheck; outside: boolean }
  | { kind: "unchecked"; mime: Uint8Array<ArrayBuffer>; opaque: boolean; reason: string; outside: boolean };

/** Bytes as a string of the same length (one char per byte), to search in. */
function latin1(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return s;
}

function fromLatin1(s: string): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

/** Where an entity's header ends and its body starts. */
function splitHeader(s: string, from = 0): { header: string; bodyStart: number } {
  const re = /\r?\n\r?\n/g;
  re.lastIndex = from;
  const m = re.exec(s);
  if (!m) return { header: s.slice(from), bodyStart: s.length };
  return { header: s.slice(from, m.index), bodyStart: m.index + m[0].length };
}

/** A header field's value, unfolded. */
function field(header: string, name: string): string {
  const unfolded = header.replace(/\r?\n[ \t]+/g, " ");
  return new RegExp(`^${name}:[ \\t]*([^\\r\\n]*)`, "im").exec(unfolded)?.[1] ?? "";
}

function param(value: string, name: string): string | null {
  const m = new RegExp(`;\\s*${name}\\s*=\\s*(?:"([^"]*)"|([^\\s;]+))`, "i").exec(value);
  return m ? (m[1] ?? m[2]) : null;
}

/** A body in its transfer encoding, decoded (base64, or as it is). */
function decodeBody(header: string, body: string): Uint8Array<ArrayBuffer> {
  if (field(header, "content-transfer-encoding").trim().toLowerCase() === "base64") {
    return fromLatin1(atob(body.replace(/[^A-Za-z0-9+/=]/g, "")));
  }
  return fromLatin1(body);
}

/** `data` with every bare LF made CRLF. */
export function canonical(data: Uint8Array): Uint8Array<ArrayBuffer> {
  let bare = 0;
  for (let i = 0; i < data.length; i++) if (data[i] === 0x0a && (i === 0 || data[i - 1] !== 0x0d)) bare++;
  const out = new Uint8Array(data.length + bare);
  for (let i = 0, o = 0; i < data.length; i++) {
    if (data[i] === 0x0a && (i === 0 || data[i - 1] !== 0x0d)) out[o++] = 0x0d;
    out[o++] = data[i];
  }
  return out;
}

interface Delimiter {
  /** Where its line starts, and where the line after it starts. */
  lineStart: number;
  next: number;
  close: boolean;
}

/** The next boundary delimiter line from `from` (RFC 2046 5.1.1). */
function delimiter(s: string, boundary: string, from: number): Delimiter | null {
  const dash = `--${boundary}`;
  for (let at = s.indexOf(dash, from); at >= 0; at = s.indexOf(dash, at + 1)) {
    if (at > 0 && s[at - 1] !== "\n") continue;
    let i = at + dash.length;
    const close = s.startsWith("--", i);
    if (close) i += 2;
    const eol = s.indexOf("\n", i);
    const tail = s.slice(i, eol < 0 ? s.length : eol);
    if (!/^[ \t\r]*$/.test(tail)) continue;
    return { lineStart: at, next: eol < 0 ? s.length : eol + 1, close };
  }
  return null;
}

/** Where a part ends: before the line break that belongs to the next delimiter. */
function partEnd(s: string, d: Delimiter): number {
  let end = d.lineStart;
  if (s[end - 1] === "\n") end--;
  if (s[end - 1] === "\r") end--;
  return end;
}

interface DetachedParts {
  /** The signed part, raw (header included). */
  signed: Uint8Array<ArrayBuffer>;
  p7: Uint8Array<ArrayBuffer>;
  /** The delimiter after the signature is not the closing one: more parts follow. */
  outside: boolean;
}

/** The signed part (raw), the signature and what follows it, of a multipart/signed entity. */
function detachedParts(s: string, header: string, bodyStart: number): DetachedParts {
  const boundary = param(field(header, "content-type"), "boundary");
  if (!boundary) throw new Error("no boundary");
  const first = delimiter(s, boundary, bodyStart);
  const second = first && !first.close ? delimiter(s, boundary, first.next) : null;
  const third = second && !second.close ? delimiter(s, boundary, second.next) : null;
  if (!first || !second || !third) throw new Error("no signature part");
  const signed = fromLatin1(s.slice(first.next, partEnd(s, second)));
  const sigPart = s.slice(second.next, partEnd(s, third));
  const { header: sigHeader, bodyStart: sigBody } = splitHeader(sigPart);
  if (!/^application\/(x-)?pkcs7-signature/i.test(field(sigHeader, "content-type").trim())) throw new Error("no signature part");
  return { signed, p7: decodeBody(sigHeader, sigPart.slice(sigBody)), outside: !third.close };
}

/**
 * The first part of a multipart/signed whose signature part cannot be read,
 * as the server shows it (`rave_smime::signed_part`): with a second part
 * there, only the first; null without one (shown as it came).
 */
function firstPart(s: string, header: string, bodyStart: number): Uint8Array<ArrayBuffer> | null {
  const boundary = param(field(header, "content-type"), "boundary");
  if (!boundary) return null;
  const first = delimiter(s, boundary, bodyStart);
  const second = first && !first.close ? delimiter(s, boundary, first.next) : null;
  if (!first || !second || second.close) return null;
  return fromLatin1(s.slice(first.next, partEnd(s, second)));
}

/** The digest algorithm every signer of a signature (ContentInfo DER) uses. */
function digestAlgorithm(p7: Uint8Array<ArrayBuffer>): string {
  const info = pkijs.ContentInfo.fromBER(p7);
  if (info.contentType !== SIGNED_DATA) throw new Error("not signed-data");
  const sd = new pkijs.SignedData({ schema: info.content });
  const algs = new Set(sd.signerInfos.map((si) => si.digestAlgorithm.algorithmId));
  if (algs.size !== 1) throw new Error("no signer, or signers with different digests");
  return [...algs][0];
}

async function readied(p7: Uint8Array<ArrayBuffer>, signed: Uint8Array<ArrayBuffer>, opaque: boolean): Promise<SignatureCheck | string> {
  let alg: string;
  try {
    alg = digestAlgorithm(p7);
  } catch (e) {
    return e instanceof Error ? e.message : "unreadable";
  }
  const hash = DIGESTS[alg];
  if (!hash) return `digest algorithm ${alg} not available in the browser`;
  const digest = new Uint8Array(await subtle().digest(hash, signed));
  return { signature: b64(p7), digest_algorithm: alg, digest: b64(digest), opaque };
}

/**
 * The decrypted MIME entity's signature readied for the server, and what to
 * show: the signed part of a multipart/signed (nothing beside it), or the
 * content of an opaque signature.
 */
export async function innerSignature(mime: Uint8Array<ArrayBuffer>): Promise<InnerSignature> {
  const s = latin1(mime);
  const { header, bodyStart } = splitHeader(s);
  const ct = field(header, "content-type").trim().toLowerCase();
  if (ct.startsWith("multipart/signed") && /protocol\s*=\s*"?application\/(x-)?pkcs7-signature/.test(ct)) {
    let parts: DetachedParts;
    try {
      parts = detachedParts(s, header, bodyStart);
    } catch (e) {
      const shown = firstPart(s, header, bodyStart) ?? mime;
      return { kind: "unchecked", mime: shown, opaque: false, reason: e instanceof Error ? e.message : "unreadable", outside: false };
    }
    const { signed, outside } = parts;
    const check = await readied(parts.p7, canonical(signed), false);
    return typeof check === "string"
      ? { kind: "unchecked", mime: signed, opaque: false, reason: check, outside }
      : { kind: "check", mime: signed, check, outside };
  }
  if (/^application\/(x-)?pkcs7-mime/.test(ct) && !/smime-type\s*=\s*"?(enveloped-data|authenveloped-data|certs-only)/.test(ct)) {
    let parts: { content: Uint8Array<ArrayBuffer>; detached: Uint8Array<ArrayBuffer> };
    try {
      parts = detachContent(decodeBody(header, s.slice(bodyStart)));
    } catch {
      // Not signed-data after all, or broken: shown as it came.
      return { kind: "none", mime };
    }
    const check = await readied(parts.detached, parts.content, true);
    const content = parts.content;
    return typeof check === "string"
      ? { kind: "unchecked", mime: content, opaque: true, reason: check, outside: false }
      : { kind: "check", mime: content, check, outside: false };
  }
  return { kind: "none", mime };
}
