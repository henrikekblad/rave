// @vitest-environment node
import { describe, expect, it } from "vitest";
import * as openpgp from "openpgp";
import { micalgOf, signedTextPart } from "../mime";

/** Quoted-printable back to text, as a receiver decodes it. */
function decode(part: string): string {
  const body = part.slice(part.indexOf("\r\n\r\n") + 4).replace(/=\r\n/g, "");
  const bytes: number[] = [];
  for (let i = 0; i < body.length; i++) {
    if (body[i] === "=") {
      bytes.push(parseInt(body.slice(i + 1, i + 3), 16));
      i += 2;
    } else bytes.push(body.charCodeAt(i));
  }
  return new TextDecoder().decode(new Uint8Array(bytes));
}

describe("the signed first part (RFC 3156)", () => {
  const text = "Grüße aus Köln\n\nFrom here on: = and trailing space \n.\n" + "Ein langer Satz, ".repeat(12) + "Ende.";
  const part = signedTextPart(text);

  it("is a quoted-printable text part with CRLF line ends that fits any mail server", () => {
    expect(part.startsWith("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n")).toBe(true);
    expect(/[^\x00-\x7f]/.test(part)).toBe(false);
    expect(part.replace(/\r\n/g, "").includes("\n")).toBe(false);
    for (const line of part.split("\r\n")) {
      expect(line.length).toBeLessThanOrEqual(76);
      expect(/[ \t]$/.test(line)).toBe(false);
      expect(line.startsWith("From ")).toBe(false);
      expect(line.startsWith(".")).toBe(false);
      expect(line.startsWith("--")).toBe(false);
    }
  });

  it("decodes back to the text, with CRLF line ends", () => {
    expect(decode(part)).toBe(text.replace(/\n/g, "\r\n"));
  });

  it("verifies against the signature made over it, as a receiver checks it", async () => {
    const { privateKey, publicKey } = await openpgp.generateKey({
      type: "ecc",
      curve: "curve25519Legacy",
      userIDs: [{ email: "anna@provider.example" }],
      format: "armored",
    });
    const signingKey = await openpgp.readPrivateKey({ armoredKey: privateKey });
    const signature = await openpgp.sign({
      message: await openpgp.createMessage({ binary: new TextEncoder().encode(part) }),
      signingKeys: signingKey,
      detached: true,
      format: "armored",
    });
    const result = await openpgp.verify({
      message: await openpgp.createMessage({ binary: new TextEncoder().encode(part) }),
      signature: await openpgp.readSignature({ armoredSignature: String(signature) }),
      verificationKeys: await openpgp.readKey({ armoredKey: publicKey }),
    });
    await expect(result.signatures[0].verified).resolves.toBe(true);
    // micalg names the hash the key chose, as multipart/signed must.
    expect(await micalgOf(String(signature))).toMatch(/^pgp-sha(256|384|512|224)$/);
  });
});
