// @vitest-environment node
// Checked against Node's own RSA (OpenSSL) with a real key.
import { constants, createPrivateKey, privateDecrypt, publicEncrypt, randomBytes, type KeyObject } from "node:crypto";
import { describe, expect, it } from "vitest";
import { readPkcs12 } from "../pkcs12";
import { unb64 } from "../seal";
import { bigToBytes, bytesToBig, rsaPkcs1Decrypt, rsaRaw, type RsaPrivate } from "../rsa";
import { BOB_P12 } from "./fixtures";

/** Bob's RSA key, as Node has it and as `rsa.ts` takes it. */
async function bob(): Promise<{ node: KeyObject; key: RsaPrivate; k: number }> {
  const { pkcs8 } = await readPkcs12(unb64(BOB_P12).buffer, "secret");
  const node = createPrivateKey({ key: Buffer.from(pkcs8), format: "der", type: "pkcs8" });
  const jwk = node.export({ format: "jwk" });
  const big = (v: string | undefined) => bytesToBig(new Uint8Array(Buffer.from(v ?? "", "base64url")));
  const key = { n: big(jwk.n), e: big(jwk.e), d: big(jwk.d), p: big(jwk.p), q: big(jwk.q), dp: big(jwk.dp), dq: big(jwk.dq), qinv: big(jwk.qi) };
  return { node, key, k: Math.ceil(key.n.toString(16).length / 2) };
}

const encrypt = (node: KeyObject, data: Uint8Array) => new Uint8Array(publicEncrypt({ key: node, padding: constants.RSA_PKCS1_PADDING }, data));

describe("rsaPkcs1Decrypt with a real key", () => {
  it("opens what OpenSSL encrypted", async () => {
    const { node, key } = await bob();
    const cek = new Uint8Array(randomBytes(32));
    expect(rsaPkcs1Decrypt(key, encrypt(node, cek), 32)).toEqual(cek);
  });

  it("reads a ciphertext shorter than the modulus as left-padded with zeros, refuses a longer one", async () => {
    const { node, key, k } = await bob();
    const cek = new Uint8Array(randomBytes(16));
    // About one ciphertext in 256 starts with a zero byte: a writer may drop it.
    let c = encrypt(node, cek);
    for (let tries = 0; c[0] !== 0 && tries < 20_000; tries++) c = encrypt(node, cek);
    expect(c[0]).toBe(0);
    expect(c.length).toBe(k);
    expect(rsaPkcs1Decrypt(key, c.subarray(1), 16)).toEqual(cek);
    // One zero byte too many in front: longer than the modulus, a random key.
    const longer = new Uint8Array(k + 1);
    longer.set(c, 1);
    expect(rsaPkcs1Decrypt(key, longer, 16)).not.toEqual(cek);
    expect(rsaPkcs1Decrypt(key, longer, 16).length).toBe(16);
  });
});

describe("rsaRaw", () => {
  it("gives what OpenSSL gives, each time, with the message and exponents blinded", async () => {
    const { node, key, k } = await bob();
    for (let i = 0; i < 8; i++) {
      const c = bytesToBig(new Uint8Array(randomBytes(k))) % key.n;
      const theirs = new Uint8Array(privateDecrypt({ key: node, padding: constants.RSA_NO_PADDING }, bigToBytes(c, k)));
      expect(bigToBytes(rsaRaw(key, c), k)).toEqual(theirs);
      expect(bigToBytes(rsaRaw(key, c), k)).toEqual(theirs);
    }
  });
});
