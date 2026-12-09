import * as openpgp from "openpgp";

export { readMimeBody as readDecryptedBody, type MimeFile as DecryptedAttachment } from "../mime";

/** micalg for multipart/signed: the hash the signature was made with. */
export async function micalgOf(armoredSignature: string): Promise<string> {
  const sig = await openpgp.readSignature({ armoredSignature });
  const { hash } = openpgp.enums;
  const names: Record<number, string> = {
    [hash.sha1]: "sha1",
    [hash.ripemd]: "ripemd160",
    [hash.sha224]: "sha224",
    [hash.sha256]: "sha256",
    [hash.sha384]: "sha384",
    [hash.sha512]: "sha512",
    [hash.sha3_256]: "sha3-256",
    [hash.sha3_512]: "sha3-512",
  };
  const algo = sig.packets[0]?.hashAlgorithm;
  return `pgp-${(algo != null && names[algo]) || "sha256"}`;
}
