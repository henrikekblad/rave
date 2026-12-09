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
  it("takes the text and the HTML, decoded, and the file as an attachment", () => {
    const { text, html, attachments } = readDecryptedBody(BODY);
    expect(text).toBe("Grüße aus Köln, ein langer Satz, der umbrochen werden muss, damit er passt.");
    expect(html).toBe("<p>Grüße <b>aus</b> Köln</p>");
    expect(attachments.map((a) => [a.filename, a.contentType, new TextDecoder().decode(a.data)])).toEqual([
      ["Bericht.pdf", "application/pdf", "%PDF-1.4\n"],
    ]);
  });

  it("a message forwarded as attachment is a file, named after its subject, as it is", () => {
    const forwarded = [
      "From: anna@provider.example",
      "Subject: =?utf-8?Q?Gr=C3=BC=C3=9Fe?= aus Köln",
      'Content-Type: multipart/mixed; boundary="INNER"',
      "",
      "--INNER",
      "Content-Type: text/plain",
      "",
      "Hallo Bob",
      "--INNER--",
    ].join("\r\n");
    const raw = [
      'Content-Type: multipart/mixed; boundary="OUTER"',
      "",
      "--OUTER",
      "Content-Type: text/plain; charset=utf-8",
      "",
      "",
      "--OUTER",
      "Content-Type: message/rfc822",
      "Content-Disposition: attachment",
      "Content-Transfer-Encoding: 7bit",
      "",
      forwarded,
      "--OUTER--",
    ].join("\r\n");
    const { text, attachments } = readDecryptedBody(raw);
    expect(text).toBe("");
    expect(attachments).toHaveLength(1);
    expect(attachments[0].filename).toBe("Grüße aus Köln.eml");
    expect(attachments[0].contentType).toBe("message/rfc822");
    expect(new TextDecoder().decode(attachments[0].data)).toBe(forwarded);
  });

  it("an image the HTML shows (cid:) goes in as a data: URL, not in the list", () => {
    const raw = [
      'Content-Type: multipart/related; boundary="REL"',
      "",
      "--REL",
      "Content-Type: text/html; charset=utf-8",
      "",
      '<img src="cid:logo@x">',
      "--REL",
      "Content-Type: image/png",
      "Content-ID: <logo@x>",
      "Content-Transfer-Encoding: base64",
      "",
      "iVBORw0K",
      "--REL",
      "Content-Type: application/octet-stream",
      "Content-Disposition: attachment; filename*=utf-8''Pr%C3%BCfung%201.bin",
      "Content-Transfer-Encoding: base64",
      "",
      "AAE=",
      "--REL--",
    ].join("\r\n");
    const { html, attachments } = readDecryptedBody(raw);
    expect(html).toBe('<img src="data:image/png;base64,iVBORw0K">');
    expect(attachments.map((a) => [a.filename, Array.from(a.data)])).toEqual([["Prüfung 1.bin", [0, 1]]]);
  });

  it("reads a single text part, and content without MIME headers as the text", () => {
    expect(readDecryptedBody("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\nHallo Bob")).toEqual({
      text: "Hallo Bob",
      html: null,
      attachments: [],
    });
    expect(readDecryptedBody("Hallo Bob\nbis bald")).toEqual({ text: "Hallo Bob\nbis bald", html: null, attachments: [] });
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
