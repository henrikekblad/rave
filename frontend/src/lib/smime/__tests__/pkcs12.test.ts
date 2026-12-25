// @vitest-environment node
// WebCrypto (crypto.subtle) as the browser has it: Node's.
import { describe, expect, it } from "vitest";
import * as pkijs from "pkijs";
import { readPkcs12 } from "../pkcs12";
import { unb64 } from "../seal";
import { ALICE_CERT, ALICE_P12, BOB_CERT, BOB_P12, CAROL_CERT } from "./fixtures";

const KEY_BAG = "1.2.840.113549.1.12.10.1.1";
const CERT_BAG = "1.2.840.113549.1.12.10.1.3";

/**
 * A .p12 (password "secret") with this private key and these certificates,
 * in that order, without localKeyId: which certificate is the key's is left
 * to the reader, as some exporters leave it.
 */
async function p12(pkcs8: Uint8Array<ArrayBuffer>, certs: string[]): Promise<ArrayBuffer> {
  const bags = [
    new pkijs.SafeBag({ bagId: KEY_BAG, bagValue: pkijs.PrivateKeyInfo.fromBER(pkcs8) }),
    ...certs.map((c) => new pkijs.SafeBag({ bagId: CERT_BAG, bagValue: new pkijs.CertBag({ parsedValue: pkijs.Certificate.fromBER(unb64(c)) }) })),
  ];
  const pfx = new pkijs.PFX({
    parsedValue: {
      integrityMode: 0,
      authenticatedSafe: new pkijs.AuthenticatedSafe({
        parsedValue: { safeContents: [{ privacyMode: 0, value: new pkijs.SafeContents({ safeBags: bags }) }] },
      }),
    },
  });
  const safe = pfx.parsedValue?.authenticatedSafe;
  if (!safe) throw new Error("no safe");
  await safe.makeInternalValues({ safeContents: [{}] });
  await pfx.makeInternalValues({
    password: new TextEncoder().encode("secret").buffer as ArrayBuffer,
    iterations: 1000,
    pbkdf2HashAlgorithm: "SHA-256",
    hmacHashAlgorithm: "SHA-256",
  });
  return pfx.toSchema().toBER(false);
}

describe("readPkcs12 with several end-entity certificates and no localKeyId", () => {
  it("keeps the certificate whose public key is the private key's (EC and RSA)", async () => {
    const alice = await readPkcs12(unb64(ALICE_P12).buffer, "secret");
    const read = await readPkcs12(await p12(alice.pkcs8, [CAROL_CERT, ALICE_CERT]), "secret");
    expect(read.certificate).toEqual(unb64(ALICE_CERT));
    expect(read.chain).toEqual([unb64(CAROL_CERT)]);

    const bob = await readPkcs12(unb64(BOB_P12).buffer, "secret");
    const readBob = await readPkcs12(await p12(bob.pkcs8, [ALICE_CERT, CAROL_CERT, BOB_CERT]), "secret");
    expect(readBob.certificate).toEqual(unb64(BOB_CERT));
  });

  it("refuses a file whose certificates are all another key's", async () => {
    const alice = await readPkcs12(unb64(ALICE_P12).buffer, "secret");
    await expect(readPkcs12(await p12(alice.pkcs8, [CAROL_CERT]), "secret")).rejects.toThrow("key-mismatch");
    const bob = await readPkcs12(unb64(BOB_P12).buffer, "secret");
    await expect(readPkcs12(await p12(bob.pkcs8, [CAROL_CERT, ALICE_CERT]), "secret")).rejects.toThrow("key-mismatch");
  });
});
