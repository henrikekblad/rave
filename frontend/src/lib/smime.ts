import type { AttachmentMeta } from "@/types/generated/AttachmentMeta";
import type { SmimeStatus } from "@/types/generated/SmimeStatus";

const SIGNATURE_TYPES = ["application/pkcs7-signature", "application/x-pkcs7-signature"];
const BLOB_TYPES = ["application/pkcs7-mime", "application/x-pkcs7-mime"];

/**
 * Whether an attachment is the S/MIME machinery of the message rather than a
 * file: the signature (`smime.p7s`) of a signed message, or the blob
 * (`smime.p7m`) of an encrypted one. Not listed, as PGP's are not.
 */
export function isSmimePart(att: Pick<AttachmentMeta, "content_type">, status: SmimeStatus | null | undefined): boolean {
  if (!status) return false;
  const type = att.content_type.split(";")[0].trim().toLowerCase();
  return status.kind === "signed" ? SIGNATURE_TYPES.includes(type) : BLOB_TYPES.includes(type);
}
