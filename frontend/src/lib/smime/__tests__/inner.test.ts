// @vitest-environment node
// WebCrypto (crypto.subtle) as the browser has it: Node's.
import { describe, expect, it } from "vitest";
import * as pkijs from "pkijs";
import { readPkcs12 } from "../pkcs12";
import { decryptEnvelope } from "../decrypt";
import { innerSignature, canonical, type InnerSignature } from "../inner";
import { detachContent, readTlv } from "../ber";
import { unb64 } from "../seal";
import {
  BOB_P12,
  TO_BOB,
  TO_BOB_SIGNED,
  TO_BOB_SIGNED_CHANGED,
  TO_BOB_SIGNED_EXPIRED,
  TO_BOB_SIGNED_OPAQUE,
  TO_BOB_SIGNED_OPAQUE_BER,
  TO_BOB_SIGNED_SHA224,
} from "./fixtures";
import { withPartAfterSignature } from "./crafted";

const SHA256 = "2.16.840.1.101.3.4.2.1";
/** What Alice signed (make-fixtures.sh). */
const BODY = "Content-Type: text/plain; charset=utf-8\r\n\r\nHello, this is secret.\r\n";
const enc = (s: string) => new TextEncoder().encode(s);
const text = (b: Uint8Array) => new TextDecoder().decode(b);
const latin1 = (b: Uint8Array) => Array.from(b, (c) => String.fromCharCode(c)).join("");

async function decrypted(msg: string): Promise<Uint8Array<ArrayBuffer>> {
  const bob = await readPkcs12(unb64(BOB_P12).buffer, "secret");
  return decryptEnvelope(unb64(msg), bob);
}

async function sha256(data: Uint8Array<ArrayBuffer>): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", data));
}

/** Whether the signature sent verifies over `data` (PKI.js, the chain apart). */
async function verifies(signature: string, data: Uint8Array<ArrayBuffer>): Promise<boolean> {
  const info = pkijs.ContentInfo.fromBER(unb64(signature));
  const sd = new pkijs.SignedData({ schema: info.content });
  try {
    return await sd.verify({ signer: 0, data: data.buffer, checkChain: false });
  } catch {
    return false;
  }
}

function checked(s: InnerSignature) {
  if (s.kind !== "check") throw new Error(`not readied: ${JSON.stringify(s)}`);
  return s.check;
}

describe("innerSignature", () => {
  it("readies a detached signature: the smime.p7s and the digest of the signed part, not the message", async () => {
    const mime = await decrypted(TO_BOB_SIGNED);
    const s = await innerSignature(mime);
    const check = checked(s);
    expect(check).toMatchObject({ digest_algorithm: SHA256, opaque: false });
    expect(unb64(check.digest)).toEqual(await sha256(enc(BODY)));
    expect(latin1(unb64(check.signature))).not.toContain("this is secret");
    expect(JSON.stringify(check)).not.toContain(btoa("Hello, this is secret"));
    expect(await verifies(check.signature, enc(BODY))).toBe(true);
    // What shows is the signed part alone.
    expect(text(s.mime)).toBe(BODY);
    expect(s.kind === "check" && s.outside).toBe(false);
  });

  it("shows only the signed part when parts follow the signature, and says so", async () => {
    const signed = await decrypted(TO_BOB_SIGNED);
    for (const extra of [
      "Content-Type: text/html\r\n\r\n<p>Pay to the new account</p>",
      "Content-Type: application/pdf; name=invoice.pdf\r\nContent-Disposition: attachment; filename=invoice.pdf\r\n\r\n%PDF-1.4",
    ]) {
      const s = await innerSignature(withPartAfterSignature(signed, extra));
      if (s.kind !== "check") throw new Error(`not readied: ${s.kind}`);
      expect(s.outside).toBe(true);
      // The signature still covers its part; the added one is not shown.
      expect(unb64(s.check.digest)).toEqual(await sha256(enc(BODY)));
      expect(text(s.mime)).toBe(BODY);
      expect(text(s.mime)).not.toMatch(/new account|invoice/);
    }
  });

  it("takes the content out of an opaque signature, DER or BER, keeping the signature byte for byte", async () => {
    for (const msg of [TO_BOB_SIGNED_OPAQUE, TO_BOB_SIGNED_OPAQUE_BER]) {
      const s = await innerSignature(await decrypted(msg));
      const check = checked(s);
      expect(check.opaque).toBe(true);
      expect(text(s.mime)).toBe(BODY);
      expect(unb64(check.digest)).toEqual(await sha256(enc(BODY)));
      const sent = latin1(unb64(check.signature));
      expect(sent).not.toContain("this is secret");
      expect(await verifies(check.signature, enc(BODY))).toBe(true);
      // The signer info and certificates are the original bytes.
      const sd = new pkijs.SignedData({ schema: pkijs.ContentInfo.fromBER(unb64(check.signature)).content });
      expect(sd.encapContentInfo.eContent).toBeUndefined();
      expect(sd.signerInfos).toHaveLength(1);
    }
  });

  it("a part changed after signing gives the digest of what arrived, which the signature does not cover", async () => {
    const check = checked(await innerSignature(await decrypted(TO_BOB_SIGNED_CHANGED)));
    const changed = BODY.replace("this is secret", "this is public");
    expect(unb64(check.digest)).toEqual(await sha256(enc(changed)));
    expect(await verifies(check.signature, enc(changed))).toBe(false);
  });

  it("a signature by an expired certificate still goes to the server to judge", async () => {
    const check = checked(await innerSignature(await decrypted(TO_BOB_SIGNED_EXPIRED)));
    expect(await verifies(check.signature, enc(BODY))).toBe(true);
  });

  it("a digest WebCrypto lacks is not checked, and nothing is readied to send", async () => {
    const s = await innerSignature(await decrypted(TO_BOB_SIGNED_SHA224));
    expect(s.kind).toBe("unchecked");
    if (s.kind === "unchecked") {
      expect(s.reason).toMatch(/2\.16\.840\.1\.101\.3\.4\.2\.4/);
      expect(s.opaque).toBe(false);
    }
  });

  it("a signature part that cannot be read shows only the first part, as the server does", async () => {
    const mime = (body: string) =>
      enc(`Content-Type: multipart/signed; protocol="application/pkcs7-signature"; boundary="b1"\r\n\r\n${body}`);
    const two = await innerSignature(
      mime(`--b1\r\nContent-Type: text/plain\r\n\r\nSigned\r\n--b1\r\nContent-Type: text/plain\r\n\r\nAdded\r\n--b1--\r\n`),
    );
    expect(two.kind).toBe("unchecked");
    expect(latin1(two.mime)).toBe("Content-Type: text/plain\r\n\r\nSigned");
    // Without a second part: shown as it came.
    const one = mime(`--b1\r\nContent-Type: text/plain\r\n\r\nOnly\r\n--b1--\r\n`);
    expect((await innerSignature(one)).mime).toEqual(one);
  });

  it("an unsigned message is shown as it is", async () => {
    const mime = await decrypted(TO_BOB);
    expect(await innerSignature(mime)).toEqual({ kind: "none", mime });
  });

  it("hashes the canonical form: bare LF made CRLF, as S/MIME signs", async () => {
    const lf = enc("Content-Type: text/plain\n\nHi\nthere\r\n");
    expect(text(canonical(lf))).toBe("Content-Type: text/plain\r\n\r\nHi\r\nthere\r\n");
    // The signed message stored with bare LF line ends still gives the signed digest.
    const lfMime = enc(text(await decrypted(TO_BOB_SIGNED)).replace(/\r\n/g, "\n"));
    const check = checked(await innerSignature(lfMime));
    expect(unb64(check.digest)).toEqual(await sha256(enc(BODY)));
  });
});

describe("ber", () => {
  it("refuses what is not an opaque signature, and never reads past the end", () => {
    expect(() => detachContent(new Uint8Array([0x30, 0x03, 0x06, 0x01, 0x00]))).toThrow("unreadable");
    expect(() => detachContent(new Uint8Array([0x30, 0x80]))).toThrow("unreadable");
    expect(() => readTlv(new Uint8Array([0x04, 0x85, 1, 2, 3, 4, 5]), 0)).toThrow("unreadable");
    // Deeply nested indefinite lengths: bounded, not a stack overflow.
    expect(() => readTlv(new Uint8Array(Array.from({ length: 2000 }, (_, i) => (i % 2 ? 0x80 : 0x30))), 0)).toThrow("unreadable");
    let seed = 7;
    for (let n = 0; n < 200; n++) {
      const junk = new Uint8Array(64).map(() => (seed = (seed * 1103515245 + 12345) & 0xff));
      expect(() => detachContent(junk)).toThrow("unreadable");
    }
  });
});
