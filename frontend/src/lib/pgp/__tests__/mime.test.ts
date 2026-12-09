// @vitest-environment node
import { describe, expect, it } from "vitest";
import * as openpgp from "openpgp";
import { micalgOf, readDecryptedBody } from "../mime";

/** A body as POST /api/messages/pgp-body gives it: 7-bit, CRLF, text, HTML and a file. */
const BODY = [
  'Content-Type: multipart/mixed; boundary="MIX"',
  "",
  "--MIX",
  'Content-Type: multipart/alternative; boundary="ALT"',
  "",
  "--ALT",
  "Content-Type: text/plain; charset=utf-8",
  "Content-Transfer-Encoding: quoted-printable",
  "",
  "Gr=C3=BC=C3=9Fe aus K=C3=B6ln, ein langer Satz, der umbrochen werden muss, d=",
  "amit er passt.",
  "--ALT",
  "Content-Type: text/html; charset=utf-8",
  "Content-Transfer-Encoding: base64",
  "",
  btoa(String.fromCharCode(...new TextEncoder().encode("<p>Grüße <b>aus</b> Köln</p>"))),
  "--ALT--",
  "--MIX",
  'Content-Disposition: attachment; filename="Bericht.pdf"',
  "Content-Type: application/pdf",
  "Content-Transfer-Encoding: base64",
  "",
  "JVBERi0xLjQK",
  "--MIX--",
  "",
].join("\r\n");

async function keys() {
  const { privateKey, publicKey } = await openpgp.generateKey({
    type: "ecc",
    curve: "curve25519Legacy",
    userIDs: [{ email: "anna@provider.example" }],
    format: "armored",
  });
  return {
    priv: await openpgp.readPrivateKey({ armoredKey: privateKey }),
    pub: await openpgp.readKey({ armoredKey: publicKey }),
  };
}

describe("reading a decrypted OpenPGP/MIME message", () => {
  it("takes the text and the HTML, decoded, and leaves the attachment", () => {
    expect(readDecryptedBody(BODY)).toEqual({
      text: "Grüße aus Köln, ein langer Satz, der umbrochen werden muss, damit er passt.",
      html: "<p>Grüße <b>aus</b> Köln</p>",
    });
  });

  it("reads a single text part, and content without MIME headers as the text", () => {
    expect(readDecryptedBody("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\nHallo Bob")).toEqual({
      text: "Hallo Bob",
      html: null,
    });
    expect(readDecryptedBody("Hallo Bob\nbis bald")).toEqual({ text: "Hallo Bob\nbis bald", html: null });
  });
});

describe("OpenPGP over the body the server sends", () => {
  it("a signature over the body verifies over those bytes, as a receiver checks it", async () => {
    const { priv, pub } = await keys();
    const bytes = () => new TextEncoder().encode(BODY);
    const signature = await openpgp.sign({
      message: await openpgp.createMessage({ binary: bytes() }),
      signingKeys: priv,
      detached: true,
      format: "armored",
    });
    const result = await openpgp.verify({
      message: await openpgp.createMessage({ binary: bytes() }),
      signature: await openpgp.readSignature({ armoredSignature: String(signature) }),
      verificationKeys: pub,
    });
    await expect(result.signatures[0].verified).resolves.toBe(true);
    // micalg names the hash the key chose, as multipart/signed must.
    expect(await micalgOf(String(signature))).toMatch(/^pgp-sha(256|384|512|224)$/);
  });

  it("an encrypted body decrypts to the text and HTML", async () => {
    const { priv, pub } = await keys();
    const ciphertext = await openpgp.encrypt({
      message: await openpgp.createMessage({ text: BODY }),
      encryptionKeys: pub,
      signingKeys: priv,
      format: "armored",
    });
    const { data, signatures } = await openpgp.decrypt({
      message: await openpgp.readMessage({ armoredMessage: String(ciphertext) }),
      decryptionKeys: priv,
      verificationKeys: pub,
    });
    await expect(signatures[0].verified).resolves.toBe(true);
    expect(readDecryptedBody(String(data)).html).toBe("<p>Grüße <b>aus</b> Köln</p>");
  });
});
