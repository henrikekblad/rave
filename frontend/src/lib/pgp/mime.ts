import * as openpgp from "openpgp";

/**
 * The first part of an OpenPGP/MIME signed message (RFC 3156): the MIME
 * entity whose exact bytes the signature covers, headers included. Built
 * here, signed as it is and sent as it is, so nothing on the way can make it
 * differ from what was signed: CRLF line ends, and quoted-printable (7bit, no
 * line over 76 characters, no trailing white space, "From " and a leading
 * dot escaped), as RFC 3156 asks of signed parts.
 */
export function signedTextPart(text: string): string {
  const lines = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n").split("\n");
  const body = lines.map(quotedPrintableLine).join("\r\n");
  return `Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n${body}`;
}

const hex = (b: number) => "=" + b.toString(16).toUpperCase().padStart(2, "0");

/** One line of text as quoted-printable, wrapped with soft line breaks. */
function quotedPrintableLine(line: string): string {
  const bytes = new TextEncoder().encode(line);
  const tokens: string[] = [];
  bytes.forEach((b, i) => {
    const last = i === bytes.length - 1;
    const literal =
      (b >= 33 && b <= 126 && b !== 61) ||
      // Space and tab, but not at the end of the line.
      ((b === 32 || b === 9) && !last);
    tokens.push(literal ? String.fromCharCode(b) : hex(b));
  });
  // "From " at the start of a line is changed by some mail servers, a lone dot ends SMTP data.
  if (line.startsWith("From ")) tokens[0] = hex(0x46);
  if (line.startsWith(".")) tokens[0] = hex(0x2e);

  const out: string[] = [];
  let current = "";
  for (const token of tokens) {
    // 75 characters and the "=" of a soft line break.
    if (current.length + token.length > 75) {
      out.push(current + "=");
      current = "";
    }
    current += token;
  }
  out.push(current);
  return out.join("\r\n");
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
