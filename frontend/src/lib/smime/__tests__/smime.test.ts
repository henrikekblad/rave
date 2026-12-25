// @vitest-environment node
// WebCrypto (crypto.subtle) as the browser has it: Node's.
import { describe, expect, it } from "vitest";
import { readPkcs12 } from "../pkcs12";
import { decryptEnvelope, isEncryptedTo } from "../decrypt";
import { sealKey, unsealKey, unb64 } from "../seal";
import { bigToBytes, bytesToBig, modInverse, modPow, rsaPkcs1Decrypt, type RsaPrivate } from "../rsa";
import { ALICE_CERT, ALICE_P12, BOB_CERT, BOB_LEGACY_P12, BOB_P12, TO_ALICE, TO_ALICE_SHA224_KDF, TO_BOB, TO_BOB_OAEP } from "./fixtures";

const file = (b64: string) => unb64(b64).buffer;
const text = (bytes: Uint8Array) => new TextDecoder().decode(bytes);

describe("readPkcs12", () => {
  it("gives the certificate and its private key", async () => {
    const bob = await readPkcs12(file(BOB_P12), "secret");
    expect(bob.certificate).toEqual(unb64(BOB_CERT));
    expect(bob.chain).toEqual([]);
    expect(bob.pkcs8[0]).toBe(0x30);
    const alice = await readPkcs12(file(ALICE_P12), "secret");
    expect(alice.certificate).toEqual(unb64(ALICE_CERT));
  });

  it("says what is wrong with a wrong password, an old file or another file", async () => {
    await expect(readPkcs12(file(BOB_P12), "wrong")).rejects.toThrow("wrong-password");
    await expect(readPkcs12(file(BOB_LEGACY_P12), "secret")).rejects.toThrow("legacy-pkcs12");
    await expect(readPkcs12(new TextEncoder().encode("not a file").buffer, "secret")).rejects.toThrow("not-pkcs12");
  });
});

describe("sealKey", () => {
  it("opens only with the passphrase it was sealed with", async () => {
    const key = new Uint8Array([0x30, 1, 2, 3, 4]);
    const sealed = await sealKey(key, "correct horse", 1000);
    const env = JSON.parse(sealed);
    expect(env).toMatchObject({ v: 1, kdf: "PBKDF2-SHA-256", iter: 1000 });
    expect(sealed).not.toContain("MAECAwQ"); // the key is not in it in clear
    expect(await unsealKey(sealed, "correct horse")).toEqual(key);
    await expect(unsealKey(sealed, "wrong")).rejects.toThrow("wrong-passphrase");
    await expect(sealKey(key, "")).rejects.toThrow();
  });
});

describe("decryptEnvelope", () => {
  it("opens RSA PKCS#1 v1.5, RSA-OAEP and ECDH mail", async () => {
    const bob = await readPkcs12(file(BOB_P12), "secret");
    for (const msg of [TO_BOB, TO_BOB_OAEP]) {
      expect(isEncryptedTo(unb64(msg), bob.certificate)).toBe(true);
      const inner = text(await decryptEnvelope(unb64(msg), bob));
      expect(inner).toContain("Hello, this is secret.");
      expect(inner).toMatch(/^Content-Type: text\/plain/);
    }
    const alice = await readPkcs12(file(ALICE_P12), "secret");
    expect(text(await decryptEnvelope(unb64(TO_ALICE), alice))).toContain("Hello, this is secret.");
  });

  it("refuses mail encrypted to someone else and broken envelopes", async () => {
    const alice = await readPkcs12(file(ALICE_P12), "secret");
    expect(isEncryptedTo(unb64(TO_BOB), alice.certificate)).toBe(false);
    await expect(decryptEnvelope(unb64(TO_BOB), alice)).rejects.toThrow("not-for-you");
    await expect(decryptEnvelope(new Uint8Array([1, 2, 3]), alice)).rejects.toThrow("unreadable");
  });

  it("says an ECDH key derivation with SHA-224 (which WebCrypto lacks) is an unsupported cipher", async () => {
    const alice = await readPkcs12(file(ALICE_P12), "secret");
    expect(isEncryptedTo(unb64(TO_ALICE_SHA224_KDF), alice.certificate)).toBe(true);
    await expect(decryptEnvelope(unb64(TO_ALICE_SHA224_KDF), alice)).rejects.toThrow("unsupported-cipher");
  });

  it("fails as a wrong key does when the content key is changed", async () => {
    const bob = await readPkcs12(file(BOB_P12), "secret");
    const msg = unb64(TO_BOB);
    // Flip a byte near the end (the encrypted content).
    msg[msg.length - 5] ^= 0xff;
    await expect(decryptEnvelope(msg, bob)).rejects.toThrow("decrypt-failed");
  });
});

describe("rsaPkcs1Decrypt", () => {
  // Numbers standing in for a key: only the length and padding checks are reached.
  const key: RsaPrivate = (() => {
    const p = BigInt("0xd5f6a0e9b8c1d7f3e2a4b6c8d0e2f4a6b8cad0e2f4a6b8cad0e2f4a6b8cad1e3");
    const q = BigInt("0xe7c9ab8d6f4123456789abcdef0123456789abcdef0123456789abcdef012347");
    return { n: p * q, e: BigInt("65537"), d: BigInt("0"), p, q, dp: BigInt("0"), dq: BigInt("0"), qinv: BigInt("0") };
  })();

  it("does modular arithmetic right", () => {
    expect(modPow(BigInt("4"), BigInt("13"), BigInt("497"))).toBe(BigInt("445"));
    expect(modInverse(BigInt("3"), BigInt("11"))).toBe(BigInt("4"));
    expect(bytesToBig(bigToBytes(BigInt("0x0102"), 4))).toBe(BigInt("0x0102"));
    expect(Array.from(bigToBytes(BigInt("0x0102"), 3))).toEqual([0, 1, 2]);
  });

  it("gives a random key of the length asked for when the padding is wrong", () => {
    const k = Math.ceil(key.n.toString(16).length / 2);
    // Shorter than the modulus (read as left-padded), no valid padding with this stand-in key: random, not an error.
    const a = rsaPkcs1Decrypt(key, new Uint8Array(3), 32);
    const b = rsaPkcs1Decrypt(key, new Uint8Array(3), 32);
    expect(a.length).toBe(32);
    expect(a).not.toEqual(b);
    expect(rsaPkcs1Decrypt(key, new Uint8Array(k), 16).length).toBe(16);
  });
});
