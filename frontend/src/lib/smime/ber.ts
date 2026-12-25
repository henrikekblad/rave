/**
 * Just enough of BER (X.690) to take the content out of an opaque CMS
 * signature and keep everything else byte for byte: the elements are found
 * by their offsets and copied as they are, only the few around the content
 * are written again (with definite lengths). Re-encoding the signature with
 * PKI.js could change the bytes its certificates and signed attributes are
 * signed over. Input is hostile: every length is checked, nesting is bounded.
 */

export interface Tlv {
  /** The first identifier octet (class, constructed bit, tag number < 31). */
  tag: number;
  constructed: boolean;
  /** Where the element starts, its contents start and end, and it ends (past an end-of-contents for an indefinite length). */
  start: number;
  valueStart: number;
  valueEnd: number;
  end: number;
}

const MAX_DEPTH = 32;

function fail(): never {
  throw new Error("unreadable");
}

/** The element at `at`, within `limit`. */
export function readTlv(buf: Uint8Array, at: number, limit = buf.length, depth = 0): Tlv {
  if (depth > MAX_DEPTH) fail();
  let i = at;
  if (i >= limit) fail();
  const tag = buf[i++];
  const constructed = (tag & 0x20) !== 0;
  if ((tag & 0x1f) === 0x1f) {
    // A high tag number: skip its octets.
    do {
      if (i >= limit) fail();
    } while (buf[i++] & 0x80);
  }
  if (i >= limit) fail();
  const first = buf[i++];
  if (first === 0x80) {
    if (!constructed) fail();
    for (let j = i; ; ) {
      if (j + 2 > limit) fail();
      if (buf[j] === 0 && buf[j + 1] === 0) return { tag, constructed, start: at, valueStart: i, valueEnd: j, end: j + 2 };
      j = readTlv(buf, j, limit, depth + 1).end;
    }
  }
  let len = first;
  if (first & 0x80) {
    const n = first & 0x7f;
    if (n === 0 || n > 4) fail();
    len = 0;
    for (let k = 0; k < n; k++) {
      if (i >= limit) fail();
      len = len * 256 + buf[i++];
    }
  }
  const end = i + len;
  if (end > limit) fail();
  return { tag, constructed, start: at, valueStart: i, valueEnd: end, end };
}

/** The elements inside a constructed one. */
export function childrenOf(buf: Uint8Array, t: Tlv, depth = 0): Tlv[] {
  if (!t.constructed) fail();
  const out: Tlv[] = [];
  for (let at = t.valueStart; at < t.valueEnd; ) {
    const c = readTlv(buf, at, t.valueEnd, depth + 1);
    out.push(c);
    at = c.end;
  }
  return out;
}

/** The octets of an OCTET STRING, primitive or constructed (BER, in segments). */
export function octets(buf: Uint8Array, t: Tlv, depth = 0): Uint8Array[] {
  if (depth > MAX_DEPTH) fail();
  if (t.tag === 0x04) return [buf.subarray(t.valueStart, t.valueEnd)];
  if (t.tag !== 0x24) fail();
  return childrenOf(buf, t, depth).flatMap((c) => octets(buf, c, depth + 1));
}

function lengthOctets(n: number): number[] {
  if (n < 0x80) return [n];
  const out: number[] = [];
  for (let v = n; v > 0; v = Math.floor(v / 256)) out.unshift(v % 256);
  return [0x80 | out.length, ...out];
}

/** An element with this tag around `parts` (definite length). */
export function element(tag: number, parts: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const len = parts.reduce((n, p) => n + p.length, 0);
  const head = [tag, ...lengthOctets(len)];
  const out = new Uint8Array(head.length + len);
  out.set(head);
  let at = head.length;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

export function concat(parts: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** The bytes of an element as they came. */
export function raw(buf: Uint8Array, t: Tlv): Uint8Array {
  return buf.subarray(t.start, t.end);
}

const SIGNED_DATA_OID = [0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02];

/**
 * An opaque signature (ContentInfo with signed-data, its content inside)
 * apart: the content, and the signature without it (the detached form, the
 * same signature over the same content). Throws `unreadable` when it is not
 * signed-data with a content.
 */
export function detachContent(der: Uint8Array): { content: Uint8Array<ArrayBuffer>; detached: Uint8Array<ArrayBuffer> } {
  const ci = readTlv(der, 0);
  if (ci.tag !== 0x30) fail();
  const [oid, explicit] = childrenOf(der, ci);
  if (!oid || !explicit) fail();
  const oidBytes = raw(der, oid);
  if (explicit.tag !== 0xa0 || oidBytes.length !== SIGNED_DATA_OID.length || !SIGNED_DATA_OID.every((b, i) => oidBytes[i] === b)) fail();
  const [sd] = childrenOf(der, explicit);
  if (!sd || sd.tag !== 0x30) fail();
  // SignedData: version, digestAlgorithms, encapContentInfo, then the
  // certificates, CRLs and signer infos, kept as they are.
  const [version, digestAlgorithms, encap, ...rest] = childrenOf(der, sd);
  if (!version || version.tag !== 0x02 || !digestAlgorithms || digestAlgorithms.tag !== 0x31 || !encap || encap.tag !== 0x30 || rest.length === 0) fail();
  const [eContentType, eContent, ...more] = childrenOf(der, encap);
  if (!eContentType || eContentType.tag !== 0x06 || !eContent || eContent.tag !== 0xa0 || more.length > 0) fail();
  const inner = childrenOf(der, eContent);
  if (inner.length !== 1) fail();
  const content = concat(octets(der, inner[0]));
  const detached = element(0x30, [
    raw(der, oid),
    element(0xa0, [element(0x30, [raw(der, version), raw(der, digestAlgorithms), element(0x30, [raw(der, eContentType)]), ...rest.map((t) => raw(der, t))])]),
  ]);
  return { content, detached };
}
