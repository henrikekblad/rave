/**
 * The S/MIME private key as Rave keeps it: the PKCS#8 key sealed in the
 * browser under the user's passphrase, so the server only ever holds what it
 * cannot open (as PGP's passphrase-protected key). PBKDF2-SHA-256 makes the
 * key from the passphrase, AES-256-GCM seals the PKCS#8.
 *
 * The envelope is JSON: `{ v, kdf, iter, salt, iv, ct }` (salt, iv and ct
 * base64). The server checks only that it has that shape.
 */

/** PBKDF2 rounds for a new seal (OWASP's figure for PBKDF2-HMAC-SHA-256). */
export const SEAL_ITERATIONS = 600_000;

export interface SealedKey {
  v: 1;
  kdf: "PBKDF2-SHA-256";
  iter: number;
  salt: string;
  iv: string;
  ct: string;
}

/** WebCrypto, which needs a secure context (https or localhost). */
export function subtle(): SubtleCrypto {
  const s = globalThis.crypto?.subtle;
  if (!s) throw new Error("insecure-context");
  return s;
}

export function b64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

export function unb64(text: string): Uint8Array<ArrayBuffer> {
  const bin = atob(text.replace(/\s+/g, ""));
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

async function aesKey(passphrase: string, salt: Uint8Array<ArrayBuffer>, iterations: number, use: KeyUsage): Promise<CryptoKey> {
  const s = subtle();
  const base = await s.importKey("raw", new TextEncoder().encode(passphrase), "PBKDF2", false, ["deriveKey"]);
  return s.deriveKey({ name: "PBKDF2", hash: "SHA-256", salt, iterations }, base, { name: "AES-GCM", length: 256 }, false, [use]);
}

/** Seals a PKCS#8 private key under `passphrase` (as JSON text). */
export async function sealKey(pkcs8: Uint8Array<ArrayBuffer>, passphrase: string, iterations = SEAL_ITERATIONS): Promise<string> {
  if (!passphrase) throw new Error("A passphrase is required");
  const salt = crypto.getRandomValues(new Uint8Array(16));
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const key = await aesKey(passphrase, salt, iterations, "encrypt");
  const ct = new Uint8Array(await subtle().encrypt({ name: "AES-GCM", iv }, key, pkcs8));
  const sealed: SealedKey = { v: 1, kdf: "PBKDF2-SHA-256", iter: iterations, salt: b64(salt), iv: b64(iv), ct: b64(ct) };
  return JSON.stringify(sealed);
}

/** The PKCS#8 key back; throws `wrong-passphrase` when it does not open. */
export async function unsealKey(sealed: string, passphrase: string): Promise<Uint8Array<ArrayBuffer>> {
  const env = JSON.parse(sealed) as SealedKey;
  if (env.v !== 1 || env.kdf !== "PBKDF2-SHA-256" || !(env.iter > 0)) throw new Error("Unknown key format");
  const key = await aesKey(passphrase, unb64(env.salt), env.iter, "decrypt");
  try {
    return new Uint8Array(await subtle().decrypt({ name: "AES-GCM", iv: unb64(env.iv) }, key, unb64(env.ct)));
  } catch {
    throw new Error("wrong-passphrase");
  }
}
