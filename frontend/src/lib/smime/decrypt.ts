/**
 * Decrypting S/MIME (CMS enveloped-data) in the browser with the user's own
 * certificate and private key, as PGP mail is: the key never leaves the
 * browser in clear. The server hands over the enveloped-data as DER
 * (`GET /api/messages/{folder}/{uid}/smime-envelope`).
 *
 * Key transport: RSA PKCS#1 v1.5 (most mail; WebCrypto lacks it, see
 * `rsa.ts`) and RSA-OAEP through PKI.js; ECDH key agreement for EC
 * certificates (RFC 5753, X9.63 KDF, AES key wrap) here, as PKI.js puts an
 * empty ukm into the KDF's shared info where OpenSSL and NSS leave it out.
 * Content: AES-CBC. Older ciphers (3DES, RC2) throw `unsupported-cipher`;
 * authEnveloped-data (RFC 5083, AES-GCM) throws `unsupported-format`.
 */

import * as asn1js from "asn1js";
import * as pkijs from "pkijs";
import { rsaPkcs1Decrypt, bytesToBig, type RsaPrivate } from "./rsa";
import { subtle } from "./seal";

const ENVELOPED_DATA = "1.2.840.113549.1.7.3";
const AUTH_ENVELOPED_DATA = "1.2.840.113549.1.9.16.1.23";
const RSA_ENCRYPTION = "1.2.840.113549.1.1.1";

/** AES content ciphers WebCrypto has, with their key length in bytes. */
const CONTENT_KEY_BYTES: Record<string, number> = {
  "2.16.840.1.101.3.4.1.2": 16, // aes128-CBC
  "2.16.840.1.101.3.4.1.22": 24, // aes192-CBC
  "2.16.840.1.101.3.4.1.42": 32, // aes256-CBC
};

/** ECDH key agreement schemes (RFC 5753, SEC 1): the KDF's hash. Cofactor
 * DH is the same as standard DH on the NIST curves (cofactor 1). The SHA-224
 * schemes are left out: WebCrypto has no SHA-224, so such mail is an
 * unsupported cipher rather than a failed decryption. */
const ECDH_KDF_HASH: Record<string, string> = {
  "1.3.133.16.840.63.0.2": "SHA-1", // dhSinglePass-stdDH-sha1kdf-scheme
  "1.3.132.1.11.1": "SHA-256",
  "1.3.132.1.11.2": "SHA-384",
  "1.3.132.1.11.3": "SHA-512",
  "1.3.133.16.840.63.0.3": "SHA-1", // dhSinglePass-cofactorDH-sha1kdf-scheme
  "1.3.132.1.14.1": "SHA-256",
  "1.3.132.1.14.2": "SHA-384",
  "1.3.132.1.14.3": "SHA-512",
};

/** AES key wrap algorithms, with their key length in bits. */
const KEY_WRAP_BITS: Record<string, number> = {
  "2.16.840.1.101.3.4.1.5": 128,
  "2.16.840.1.101.3.4.1.25": 192,
  "2.16.840.1.101.3.4.1.45": 256,
};

/** Named curves WebCrypto has: its name, and the bits deriveBits gives. */
const CURVES: Record<string, [string, number]> = {
  "1.2.840.10045.3.1.7": ["P-256", 256],
  "1.3.132.0.34": ["P-384", 384],
  "1.3.132.0.35": ["P-521", 528],
};

export interface DecryptKey {
  /** The certificate (DER). */
  certificate: Uint8Array<ArrayBuffer>;
  /** Its private key (PKCS#8 DER), unsealed. */
  pkcs8: Uint8Array<ArrayBuffer>;
}

function envelopeOf(der: Uint8Array<ArrayBuffer>): pkijs.EnvelopedData {
  let info: pkijs.ContentInfo;
  try {
    info = pkijs.ContentInfo.fromBER(der);
  } catch {
    throw new Error("unreadable");
  }
  if (info.contentType === AUTH_ENVELOPED_DATA) throw new Error("unsupported-format");
  if (info.contentType !== ENVELOPED_DATA) throw new Error("unreadable");
  return new pkijs.EnvelopedData({ schema: info.content });
}

function certOf(der: Uint8Array<ArrayBuffer>): pkijs.Certificate {
  return pkijs.Certificate.fromBER(der);
}

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

function subjectKeyId(cert: pkijs.Certificate): Uint8Array | null {
  const ext = cert.extensions?.find((e) => e.extnID === "2.5.29.14");
  return ext?.parsedValue instanceof asn1js.OctetString ? ext.parsedValue.valueBlock.valueHexView : null;
}

/** Whether a recipient identifier (issuer and serial, or key id) names `cert`. */
function names(rid: unknown, cert: pkijs.Certificate): boolean {
  if (rid instanceof pkijs.IssuerAndSerialNumber) {
    return rid.issuer.isEqual(cert.issuer) && rid.serialNumber.isEqual(cert.serialNumber);
  }
  if (rid instanceof pkijs.RecipientKeyIdentifier) {
    const ski = subjectKeyId(cert);
    return !!ski && sameBytes(rid.subjectKeyIdentifier.valueBlock.valueHexView, ski);
  }
  if (rid instanceof asn1js.OctetString) {
    const ski = subjectKeyId(cert);
    return !!ski && sameBytes(rid.valueBlock.valueHexView, ski);
  }
  return false;
}

/** The index of the recipient info for `cert`, or -1. */
function recipientFor(env: pkijs.EnvelopedData, cert: pkijs.Certificate): number {
  return env.recipientInfos.findIndex((ri) => {
    if (ri.variant === 1) return names((ri.value as pkijs.KeyTransRecipientInfo).rid, cert);
    if (ri.variant === 2) {
      return (ri.value as pkijs.KeyAgreeRecipientInfo).recipientEncryptedKeys.encryptedKeys.some((k) => names(k.rid.value, cert));
    }
    return false;
  });
}

/** Whether the message (enveloped-data DER) is encrypted to `certificate`. */
export function isEncryptedTo(der: Uint8Array<ArrayBuffer>, certificate: Uint8Array<ArrayBuffer>): boolean {
  try {
    return recipientFor(envelopeOf(der), certOf(certificate)) >= 0;
  } catch {
    return false;
  }
}

function rsaKey(pkcs8: Uint8Array<ArrayBuffer>): RsaPrivate {
  const info = pkijs.PrivateKeyInfo.fromBER(pkcs8);
  const k = info.parsedKey as pkijs.RSAPrivateKey | undefined;
  if (!k || !(k instanceof pkijs.RSAPrivateKey)) throw new Error("not an RSA key");
  const big = (i: asn1js.Integer) => bytesToBig(i.valueBlock.valueHexView);
  return {
    n: big(k.modulus),
    e: big(k.publicExponent),
    d: big(k.privateExponent),
    p: big(k.prime1),
    q: big(k.prime2),
    dp: big(k.exponent1),
    dq: big(k.exponent2),
    qinv: big(k.coefficient),
  };
}

/** The MIME entity inside an enveloped-data (DER), decrypted with `key`. */
export async function decryptEnvelope(der: Uint8Array<ArrayBuffer>, key: DecryptKey): Promise<Uint8Array<ArrayBuffer>> {
  subtle();
  const env = envelopeOf(der);
  const cert = certOf(key.certificate);
  const index = recipientFor(env, cert);
  if (index < 0) throw new Error("not-for-you");
  const contentAlg = env.encryptedContentInfo.contentEncryptionAlgorithm.algorithmId;
  const keyLength = CONTENT_KEY_BYTES[contentAlg];
  if (!keyLength) throw new Error("unsupported-cipher");

  const ri = env.recipientInfos[index];
  if (ri.variant === 2) return decryptKeyAgree(env, ri.value as pkijs.KeyAgreeRecipientInfo, cert, key.pkcs8);
  let params: pkijs.EnvelopedDataDecryptParams;
  if (ri.variant === 1 && (ri.value as pkijs.KeyTransRecipientInfo).keyEncryptionAlgorithm.algorithmId === RSA_ENCRYPTION) {
    // PKCS#1 v1.5: PKI.js asks a "crypto" for the key's decrypt; this one is ours.
    const rsa = rsaKey(key.pkcs8);
    const own = {
      subtle: {
        decrypt: async (_alg: unknown, _key: unknown, data: BufferSource) => {
          const bytes = data instanceof ArrayBuffer ? new Uint8Array(data) : new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
          const out = rsaPkcs1Decrypt(rsa, bytes, keyLength);
          return out.buffer.slice(out.byteOffset, out.byteOffset + out.byteLength);
        },
      },
    };
    params = {
      recipientCertificate: cert,
      recipientPrivateKey: { algorithm: { name: "RSAES-PKCS1-v1_5" }, type: "private" } as unknown as CryptoKey,
      crypto: own as unknown as Crypto,
    } as pkijs.EnvelopedDataDecryptParams;
  } else {
    params = { recipientCertificate: cert, recipientPrivateKey: key.pkcs8.buffer } as pkijs.EnvelopedDataDecryptParams;
  }
  try {
    return new Uint8Array(await env.decrypt(index, params));
  } catch {
    // A wrong key and a broken message look the same here.
    throw new Error("decrypt-failed");
  }
}

function concat(parts: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** ANSI X9.63 KDF: Hash(Z || counter || sharedInfo) until `bits` are made. */
async function x963(hash: string, z: Uint8Array, sharedInfo: Uint8Array, bits: number): Promise<Uint8Array<ArrayBuffer>> {
  const blocks: Uint8Array[] = [];
  let made = 0;
  for (let counter = 1; made < bits / 8; counter++) {
    const c = new Uint8Array([counter >>> 24, (counter >>> 16) & 0xff, (counter >>> 8) & 0xff, counter & 0xff]);
    const block = new Uint8Array(await subtle().digest(hash, concat([z, c, sharedInfo])));
    blocks.push(block);
    made += block.length;
  }
  return concat(blocks).slice(0, bits / 8);
}

/** ECDH key agreement (RFC 5753 3.1.2), then the content (AES-CBC). */
async function decryptKeyAgree(
  env: pkijs.EnvelopedData,
  kari: pkijs.KeyAgreeRecipientInfo,
  cert: pkijs.Certificate,
  pkcs8: Uint8Array<ArrayBuffer>,
): Promise<Uint8Array<ArrayBuffer>> {
  const s = subtle();
  const hash = ECDH_KDF_HASH[kari.keyEncryptionAlgorithm.algorithmId];
  const wrap = new pkijs.AlgorithmIdentifier({ schema: kari.keyEncryptionAlgorithm.algorithmParams });
  const wrapBits = KEY_WRAP_BITS[wrap.algorithmId];
  const curveOid = (cert.subjectPublicKeyInfo.algorithm.algorithmParams as asn1js.ObjectIdentifier | undefined)?.valueBlock.toString() ?? "";
  const curve = CURVES[curveOid];
  const originator = kari.originator.value as pkijs.OriginatorPublicKey | undefined;
  const encrypted = kari.recipientEncryptedKeys.encryptedKeys.find((k) => names(k.rid.value, cert));
  if (!hash || !wrapBits || !curve || kari.originator.variant !== 3 || !originator || !encrypted) throw new Error("unsupported-cipher");
  const contentAlg = env.encryptedContentInfo.contentEncryptionAlgorithm;
  const iv = (contentAlg.algorithmParams as asn1js.OctetString | undefined)?.valueBlock.valueHexView;
  if (!iv || iv.length !== 16) throw new Error("unreadable");
  try {
    const own = await s.importKey("pkcs8", pkcs8, { name: "ECDH", namedCurve: curve[0] }, false, ["deriveBits"]);
    const spki = new pkijs.PublicKeyInfo({
      algorithm: new pkijs.AlgorithmIdentifier({ algorithmId: "1.2.840.10045.2.1", algorithmParams: new asn1js.ObjectIdentifier({ value: curveOid }) }),
      subjectPublicKey: originator.publicKey,
    });
    const theirs = await s.importKey("spki", spki.toSchema().toBER(false), { name: "ECDH", namedCurve: curve[0] }, false, []);
    const z = new Uint8Array(await s.deriveBits({ name: "ECDH", public: theirs }, own, curve[1]));
    // ECC-CMS-SharedInfo: the wrap algorithm as the message has it, the ukm
    // only when there is one, the KEK's length in bits.
    const len = new Uint8Array([wrapBits >>> 24, (wrapBits >>> 16) & 0xff, (wrapBits >>> 8) & 0xff, wrapBits & 0xff]);
    const ukm = kari.ukm?.valueBlock.valueHexView;
    const info = new asn1js.Sequence({
      value: [
        wrap.toSchema(),
        ...(ukm && ukm.length > 0 ? [new asn1js.Constructed({ idBlock: { tagClass: 3, tagNumber: 0 }, value: [new asn1js.OctetString({ valueHex: ukm })] })] : []),
        new asn1js.Constructed({ idBlock: { tagClass: 3, tagNumber: 2 }, value: [new asn1js.OctetString({ valueHex: len })] }),
      ],
    }).toBER(false);
    const kekBytes = await x963(hash, z, new Uint8Array(info), wrapBits);
    const kek = await s.importKey("raw", kekBytes, "AES-KW", false, ["unwrapKey"]);
    const cek = await s.unwrapKey("raw", new Uint8Array(encrypted.encryptedKey.valueBlock.valueHexView), kek, "AES-KW", "AES-CBC", false, ["decrypt"]);
    const data = env.encryptedContentInfo.getEncryptedContent();
    return new Uint8Array(await s.decrypt({ name: "AES-CBC", iv: new Uint8Array(iv) }, cek, data));
  } catch {
    throw new Error("decrypt-failed");
  }
}
