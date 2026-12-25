/**
 * Reading a PKCS#12 file (.p12, .pfx) in the browser: the user's
 * certificate, the authorities that issued it and its private key (PKCS#8),
 * with the file's password. PKI.js reads it with WebCrypto, so only the
 * PBES2 encryption current programs write (AES with PBKDF2: OpenSSL 3,
 * Windows' "AES256-SHA256", Thunderbird, macOS Keychain) opens; a file in
 * the old 3DES or RC2 form throws `legacy-pkcs12`. The certificate kept is
 * the one whose public key is the private key's (`key-mismatch` when none
 * is).
 */

import * as asn1js from "asn1js";
import * as pkijs from "pkijs";
import { subtle } from "./seal";

export interface Pkcs12Contents {
  /** The certificate (DER) the key belongs to. */
  certificate: Uint8Array<ArrayBuffer>;
  /** The other certificates in the file (its issuers), DER. */
  chain: Uint8Array<ArrayBuffer>[];
  /** The private key, PKCS#8 DER. */
  pkcs8: Uint8Array<ArrayBuffer>;
}

const KEY_BAG = "1.2.840.113549.1.12.10.1.1";
const SHROUDED_KEY_BAG = "1.2.840.113549.1.12.10.1.2";
const CERT_BAG = "1.2.840.113549.1.12.10.1.3";
const X509_CERT = "1.2.840.113549.1.9.22.1";
const LOCAL_KEY_ID = "1.2.840.113549.1.9.21";
const BASIC_CONSTRAINTS = "2.5.29.19";

function bytes(buf: ArrayBuffer | ArrayBufferView): Uint8Array<ArrayBuffer> {
  const view = buf instanceof ArrayBuffer ? new Uint8Array(buf) : new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
  return new Uint8Array(view);
}

function hex(buf: Uint8Array): string {
  return Array.from(buf, (b) => b.toString(16).padStart(2, "0")).join("");
}

function localKeyId(bag: pkijs.SafeBag): string | null {
  const attr = bag.bagAttributes?.find((a) => a.type === LOCAL_KEY_ID);
  const value = attr?.values[0];
  return value instanceof asn1js.OctetString ? hex(value.valueBlock.valueHexView) : null;
}

function isCa(cert: pkijs.Certificate): boolean {
  const ext = cert.extensions?.find((e) => e.extnID === BASIC_CONSTRAINTS);
  return !!(ext?.parsedValue as pkijs.BasicConstraints | undefined)?.cA;
}

function stripZeros(hexText: string): string {
  return hexText.replace(/^(00)+/, "");
}

const EC_PUBLIC_KEY = "1.2.840.10045.2.1";
const EC_CURVES: Record<string, string> = {
  "1.2.840.10045.3.1.7": "P-256",
  "1.3.132.0.34": "P-384",
  "1.3.132.0.35": "P-521",
};

/**
 * The public key a certificate holds, or the public half of a private key,
 * as text to compare: RSA's modulus and exponent, EC's curve and point (x,
 * y, from WebCrypto's JWK export). Null for a key it cannot read.
 */
async function publicPart(key: pkijs.PublicKeyInfo | pkijs.PrivateKeyInfo): Promise<string | null> {
  const parsed = key.parsedKey as { modulus?: asn1js.Integer; publicExponent?: asn1js.Integer } | undefined;
  if (parsed?.modulus && parsed.publicExponent) {
    return `rsa:${stripZeros(hex(parsed.modulus.valueBlock.valueHexView))}:${stripZeros(hex(parsed.publicExponent.valueBlock.valueHexView))}`;
  }
  const alg = key instanceof pkijs.PublicKeyInfo ? key.algorithm : key.privateKeyAlgorithm;
  if (alg.algorithmId !== EC_PUBLIC_KEY) return null;
  const curveOid = (alg.algorithmParams as asn1js.ObjectIdentifier | undefined)?.valueBlock?.toString() ?? "";
  const namedCurve = EC_CURVES[curveOid];
  if (!namedCurve) return null;
  try {
    const der = bytes(key.toSchema().toBER(false));
    const imported = key instanceof pkijs.PublicKeyInfo
      ? await subtle().importKey("spki", der, { name: "ECDH", namedCurve }, true, [])
      : await subtle().importKey("pkcs8", der, { name: "ECDH", namedCurve }, true, ["deriveBits"]);
    const jwk = await subtle().exportKey("jwk", imported);
    return jwk.x && jwk.y ? `ec:${namedCurve}:${jwk.x}:${jwk.y}` : null;
  } catch {
    return null;
  }
}

function legacy(e: unknown): Error {
  const msg = e instanceof Error ? e.message : String(e);
  // PKI.js names the algorithm it does not know (pbeWithSHAAnd3-KeyTripleDES-CBC and friends).
  return /1\.2\.840\.113549\.1\.12\.1\.|"contentEncryptionAlgorithm"/.test(msg) ? new Error("legacy-pkcs12") : new Error("wrong-password");
}

/** The certificate, issuers and key in a PKCS#12 file. */
export async function readPkcs12(file: ArrayBuffer, password: string): Promise<Pkcs12Contents> {
  subtle();
  const pass = new TextEncoder().encode(password).buffer as ArrayBuffer;
  let pfx: pkijs.PFX;
  try {
    pfx = pkijs.PFX.fromBER(file);
  } catch {
    throw new Error("not-pkcs12");
  }
  try {
    await pfx.parseInternalValues({ password: pass, checkIntegrity: true });
  } catch (e) {
    throw legacy(e);
  }
  const safe = pfx.parsedValue?.authenticatedSafe;
  if (!safe) throw new Error("not-pkcs12");
  try {
    await safe.parseInternalValues({ safeContents: safe.safeContents.map(() => ({ password: pass })) });
  } catch (e) {
    throw legacy(e);
  }

  const keys: { info: pkijs.PrivateKeyInfo; id: string | null }[] = [];
  const certs: { cert: pkijs.Certificate; der: Uint8Array<ArrayBuffer>; id: string | null }[] = [];
  for (const content of safe.parsedValue?.safeContents ?? []) {
    for (const bag of (content.value as pkijs.SafeContents).safeBags) {
      if (bag.bagId === SHROUDED_KEY_BAG) {
        const shrouded = bag.bagValue as pkijs.PKCS8ShroudedKeyBag;
        try {
          await (shrouded as unknown as { parseInternalValues(p: { password: ArrayBuffer }): Promise<void> }).parseInternalValues({ password: pass });
        } catch (e) {
          throw legacy(e);
        }
        if (shrouded.parsedValue) keys.push({ info: shrouded.parsedValue, id: localKeyId(bag) });
      } else if (bag.bagId === KEY_BAG) {
        keys.push({ info: bag.bagValue as pkijs.PrivateKeyInfo, id: localKeyId(bag) });
      } else if (bag.bagId === CERT_BAG) {
        const certBag = bag.bagValue as pkijs.CertBag;
        if (certBag.certId !== X509_CERT || !(certBag.parsedValue instanceof pkijs.Certificate)) continue;
        const cert = certBag.parsedValue;
        certs.push({ cert, der: bytes(cert.toSchema().toBER(false)), id: localKeyId(bag) });
      }
    }
  }
  const key = keys[0];
  if (!key) throw new Error("no-private-key");
  if (certs.length === 0) throw new Error("no-certificate");
  // The certificate whose public key is the private key's: the one the
  // file's localKeyId names first, then the end-entity ones, then any.
  // A file whose certificates are all another key's is refused, rather
  // than stored as a certificate it could never decrypt for.
  const wanted = await publicPart(key.info);
  if (!wanted) throw new Error("key-mismatch");
  const order = [
    ...certs.filter((c) => key.id && c.id === key.id),
    ...certs.filter((c) => !(key.id && c.id === key.id) && !isCa(c.cert)),
    ...certs.filter((c) => !(key.id && c.id === key.id) && isCa(c.cert)),
  ];
  let own: (typeof certs)[number] | undefined;
  for (const c of order) {
    if ((await publicPart(c.cert.subjectPublicKeyInfo)) === wanted) {
      own = c;
      break;
    }
  }
  if (!own) throw new Error("key-mismatch");
  return {
    certificate: own.der,
    chain: certs.filter((c) => c !== own).map((c) => c.der),
    pkcs8: bytes(key.info.toSchema().toBER(false)),
  };
}
