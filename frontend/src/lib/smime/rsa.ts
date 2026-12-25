/**
 * RSAES-PKCS1-v1_5 decryption (RFC 8017 7.2.2), which WebCrypto lacks and
 * most S/MIME mail still uses for its key transport (Outlook, Thunderbird,
 * Apple Mail). Only the small content key is decrypted this way; the message
 * itself is AES in WebCrypto.
 *
 * The private exponent is used with CRT, RSA blinding (the ciphertext
 * multiplied by a random r^e first) and exponent blinding (each CRT
 * exponent d_p, d_q made d_p + k(p - 1) with a new random 64-bit k each
 * time, which gives the same result: BigInt's modPow is not constant-time,
 * so the exponents it runs over change from one decryption to the next).
 * A padding failure gives a random key of the expected length instead of an
 * error, so a message made to probe the padding learns nothing from how
 * decryption fails (RFC 5652 / 3218's countermeasure to Bleichenbacher's
 * attack).
 */

// BigInt(…) rather than literals: the build targets ES2017.
const ZERO = BigInt(0);
const ONE = BigInt(1);
const EIGHT = BigInt(8);
const BYTE = BigInt(0xff);

export interface RsaPrivate {
  n: bigint;
  e: bigint;
  d: bigint;
  p: bigint;
  q: bigint;
  dp: bigint;
  dq: bigint;
  qinv: bigint;
}

export function bytesToBig(bytes: Uint8Array): bigint {
  let hex = "";
  for (const b of bytes) hex += b.toString(16).padStart(2, "0");
  return hex ? BigInt(`0x${hex}`) : ZERO;
}

export function bigToBytes(n: bigint, length: number): Uint8Array {
  const out = new Uint8Array(length);
  for (let i = length - 1; i >= 0; i--) {
    out[i] = Number(n & BYTE);
    n >>= EIGHT;
  }
  return out;
}

function mod(a: bigint, m: bigint): bigint {
  const r = a % m;
  return r < ZERO ? r + m : r;
}

export function modPow(base: bigint, exp: bigint, m: bigint): bigint {
  let result = ONE;
  let b = mod(base, m);
  let e = exp;
  while (e > ZERO) {
    if (e & ONE) result = (result * b) % m;
    b = (b * b) % m;
    e >>= ONE;
  }
  return result;
}

export function modInverse(a: bigint, m: bigint): bigint {
  let [oldR, r] = [mod(a, m), m];
  let [oldS, s] = [ONE, ZERO];
  while (r !== ZERO) {
    const q = oldR / r;
    [oldR, r] = [r, oldR - q * r];
    [oldS, s] = [s, oldS - q * s];
  }
  if (oldR !== ONE) throw new Error("not invertible");
  return mod(oldS, m);
}

function randomBelow(n: bigint): bigint {
  const len = Math.ceil(n.toString(16).length / 2) + 8;
  for (;;) {
    const r = mod(bytesToBig(crypto.getRandomValues(new Uint8Array(len))), n);
    if (r > ONE) return r;
  }
}

/** A random 64-bit number. */
function random64(): bigint {
  return bytesToBig(crypto.getRandomValues(new Uint8Array(8)));
}

/** c^d mod n with CRT, the message and the exponents blinded. */
export function rsaRaw(key: RsaPrivate, c: bigint): bigint {
  for (;;) {
    const r = randomBelow(key.n);
    let rInv: bigint;
    try {
      rInv = modInverse(r, key.n);
    } catch {
      continue;
    }
    const blinded = mod(c * modPow(r, key.e, key.n), key.n);
    // x^(d_p + k(p-1)) = x^d_p (mod p), by Fermat.
    const m1 = modPow(blinded, key.dp + random64() * (key.p - ONE), key.p);
    const m2 = modPow(blinded, key.dq + random64() * (key.q - ONE), key.q);
    const h = mod(key.qinv * (m1 - m2), key.p);
    const m = m2 + h * key.q;
    return mod(m * rInv, key.n);
  }
}

/**
 * The content key in `encrypted`, `keyLength` bytes long. A ciphertext that
 * does not decrypt to a well-formed padding, or to a key of another length,
 * gives a random key of that length (see the module comment). A ciphertext
 * shorter than the modulus is read as if left-padded with zeros, as OpenSSL
 * reads it (some writers drop leading zero bytes); a longer one is refused.
 */
export function rsaPkcs1Decrypt(key: RsaPrivate, encrypted: Uint8Array, keyLength: number): Uint8Array {
  const k = Math.ceil(key.n.toString(16).length / 2);
  const fallback = crypto.getRandomValues(new Uint8Array(keyLength));
  const c = bytesToBig(encrypted);
  if (encrypted.length > k || c >= key.n) return fallback;
  const em = bigToBytes(rsaRaw(key, c), k);
  // 0x00 0x02 PS (8 or more non-zero bytes) 0x00 M
  let sep = -1;
  for (let i = 2; i < em.length; i++) {
    if (em[i] === 0 && sep < 0) sep = i;
  }
  const good = em[0] === 0 && em[1] === 2 && sep >= 10 && em.length - sep - 1 === keyLength;
  return good ? em.slice(sep + 1) : fallback;
}
