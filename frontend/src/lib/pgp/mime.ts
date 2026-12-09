import * as openpgp from "openpgp";

/** A MIME entity: its headers (lower-case names, unfolded) and its body. */
function splitEntity(raw: string): { headers: Map<string, string>; body: string } {
  const m = /\r?\n\r?\n/.exec(raw);
  const head = m ? raw.slice(0, m.index) : raw;
  const body = m ? raw.slice(m.index + m[0].length) : "";
  const headers = new Map<string, string>();
  for (const line of head.replace(/\r?\n[ \t]+/g, " ").split(/\r?\n/)) {
    const colon = line.indexOf(":");
    if (colon > 0) {
      const name = line.slice(0, colon).trim().toLowerCase();
      if (!headers.has(name)) headers.set(name, line.slice(colon + 1).trim());
    }
  }
  return { headers, body };
}

/** A header parameter (`boundary`, `charset`), quoted or not. */
function param(value: string, name: string): string | null {
  const m = new RegExp(`(?:^|;)\\s*${name}\\s*=\\s*(?:"([^"]*)"|([^;\\s]*))`, "i").exec(value);
  return m ? (m[1] ?? m[2] ?? null) : null;
}

/** A leaf part's text: quoted-printable or base64 decoded, in its charset. */
function decodeText(body: string, encoding: string, charset: string): string {
  let bytes: Uint8Array;
  if (encoding === "base64") {
    const bin = atob(body.replace(/[^A-Za-z0-9+/=]/g, ""));
    bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
  } else if (encoding === "quoted-printable") {
    const qp = body.replace(/=\r?\n/g, "");
    const out: number[] = [];
    const enc = new TextEncoder();
    for (let i = 0; i < qp.length; i++) {
      const hex = qp[i] === "=" ? qp.slice(i + 1, i + 3) : "";
      if (/^[0-9A-Fa-f]{2}$/.test(hex)) {
        out.push(parseInt(hex, 16));
        i += 2;
      } else out.push(...enc.encode(qp[i]));
    }
    bytes = new Uint8Array(out);
  } else {
    return body;
  }
  try {
    return new TextDecoder(charset || "utf-8").decode(bytes);
  } catch {
    return new TextDecoder("utf-8").decode(bytes);
  }
}

/**
 * The text and HTML of a decrypted OpenPGP/MIME message: the MIME entity
 * inside the encryption, as Rave and other mail programs send it (a text
 * part, or multipart with text, HTML and attachments; quoted-printable and
 * base64 decoded). Attachments are not shown. Without MIME headers, the
 * whole content is the text.
 */
export function readDecryptedBody(raw: string): { text: string; html: string | null } {
  const found: { text: string | null; html: string | null } = { text: null, html: null };
  const walk = (entity: string, depth: number) => {
    const { headers, body } = splitEntity(entity);
    const ct = headers.get("content-type") ?? "text/plain";
    const type = ct.split(";")[0].trim().toLowerCase();
    if (type.startsWith("multipart/")) {
      const boundary = param(ct, "boundary");
      if (!boundary || depth > 8) return;
      // The parts between "--boundary" lines, up to "--boundary--".
      const parts: string[][] = [];
      let current: string[] | null = null;
      for (const line of body.split(/\r?\n/)) {
        const t = line.trimEnd();
        if (t === `--${boundary}--`) break;
        if (t === `--${boundary}`) {
          current = [];
          parts.push(current);
        } else current?.push(line);
      }
      for (const part of parts) walk(part.join("\r\n"), depth + 1);
      return;
    }
    if (/^attachment/i.test(headers.get("content-disposition") ?? "")) return;
    const encoding = (headers.get("content-transfer-encoding") ?? "").trim().toLowerCase();
    const text = decodeText(body, encoding, param(ct, "charset") ?? "utf-8");
    if (type === "text/plain" && found.text === null) found.text = text;
    if (type === "text/html" && found.html === null) found.html = text;
  };
  if (!/^[\w-]+:/.test(raw)) return { text: raw, html: null };
  walk(raw, 0);
  return { text: found.text ?? "", html: found.html };
}

/** micalg for multipart/signed: the hash the signature was made with. */
export async function micalgOf(armoredSignature: string): Promise<string> {
  const sig = await openpgp.readSignature({ armoredSignature });
  const { hash } = openpgp.enums;
  const names: Record<number, string> = {
    [hash.sha1]: "sha1",
    [hash.ripemd]: "ripemd160",
    [hash.sha224]: "sha224",
    [hash.sha256]: "sha256",
    [hash.sha384]: "sha384",
    [hash.sha512]: "sha512",
  };
  const algo = sig.packets[0]?.hashAlgorithm;
  return `pgp-${(algo != null && names[algo]) || "sha256"}`;
}
