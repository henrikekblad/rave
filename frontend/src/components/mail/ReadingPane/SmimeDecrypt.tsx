"use client";

import { useState } from "react";
import { Loader2, Lock } from "lucide-react";
import { apiBytes, apiPost } from "@/lib/api";
import { useTranslations } from "@/lib/i18n";
import { readMimeBody, type MimeFile } from "@/lib/mime";
import { fetchSmimeIdentity, useSmimeIdentities } from "@/hooks/useSmime";
import type { MessageDetail } from "@/types/message";
import type { SmimeStatus } from "@/types/generated/SmimeStatus";
import { EmailRenderer, type LightEmailsDark } from "../EmailRenderer";
import { LocalFiles } from "./LocalFiles";
import { SmimeBanner } from "./SmimeStatus";

/** What a decrypted S/MIME message shows. */
export interface SmimeDecrypted {
  text: string;
  html: string | null;
  attachments: MimeFile[];
  /** The signature inside it, as the server checked it (from its digest); null when not signed. */
  inner: SmimeStatus | null;
}

const SIGNATURE_TYPES = ["application/pkcs7-signature", "application/x-pkcs7-signature"];

/** Whether a MIME entity's own Content-Type says it is signed S/MIME. */
export function isSignedSmime(mime: string): boolean {
  const head = mime.split(/\r?\n\r?\n/, 1)[0].replace(/\r?\n[ \t]+/g, " ");
  const ct = /^content-type:\s*([^\r\n]*)/im.exec(head)?.[1]?.toLowerCase() ?? "";
  if (ct.startsWith("multipart/signed")) return /protocol\s*=\s*"?application\/(x-)?pkcs7-signature/.test(ct);
  return /^application\/(x-)?pkcs7-mime/.test(ct) && !/smime-type\s*=\s*"?(enveloped-data|authenveloped-data|certs-only)/.test(ct);
}

const DECRYPT_ERRORS = {
  "wrong-passphrase": "wrongPassphrase",
  "not-for-you": "notForYou",
  "unsupported-cipher": "unsupportedCipher",
  "unsupported-format": "unsupportedFormat",
  "insecure-context": "insecureContext",
  unreadable: "unreadable",
} as const;

export type DecryptError = (typeof DECRYPT_ERRORS)[keyof typeof DECRYPT_ERRORS] | "failed";

/** The reason a decrypt failed, as a message key (`reader.smime.errors.*`). */
export function decryptErrorKey(e: unknown): DecryptError {
  const code = e instanceof Error ? e.message : "";
  return DECRYPT_ERRORS[code as keyof typeof DECRYPT_ERRORS] ?? "failed";
}

function messagePath(message: Pick<MessageDetail, "folder_id" | "uid">): string {
  return `/messages/${encodeURIComponent(message.folder_id)}/${message.uid}`;
}

/**
 * A signature over only part of the message (`InnerSignature.outside`): never
 * valid, whatever its check found; the signer's details stay.
 */
export function partlySigned(status: SmimeStatus): SmimeStatus {
  return { ...status, verdict: "invalid", reason: "the message has parts outside the signature", signed_at: null, expired_on: null, revocation: null };
}

/** A signature inside that could not be checked without sending the message. */
function notChecked(opaque: boolean, reason: string): SmimeStatus {
  return { kind: "signed", verdict: "not_checked", signer: null, opaque, reason, signed_at: null, expired_on: null, revocation: null };
}

/**
 * Decrypts an encrypted S/MIME message in the browser: the enveloped-data
 * from the server, the user's own certificate it is encrypted to, its key
 * unsealed with `passphrase`. A signature inside is checked on the server
 * from the signature and the digest of what it signed
 * (`POST …/smime-signature`, `lib/smime/inner.ts`): the decrypted message
 * never leaves the browser. Throws with a code (`decryptErrorKey`).
 */
export async function decryptSmimeMessage(
  message: Pick<MessageDetail, "folder_id" | "uid">,
  identityIds: string[],
  passphrase: string,
): Promise<SmimeDecrypted> {
  const [{ decryptEnvelope, isEncryptedTo }, { unsealKey, unb64 }] = await Promise.all([
    import("@/lib/smime/decrypt"),
    import("@/lib/smime/seal"),
  ]);
  const der = new Uint8Array((await apiBytes(`${messagePath(message)}/smime-envelope`)).bytes);
  let found: { certificate: Uint8Array<ArrayBuffer>; sealed: string } | null = null;
  for (const id of identityIds) {
    const record = await fetchSmimeIdentity(id);
    const certificate = unb64(record.certificate);
    if (isEncryptedTo(der, certificate)) {
      found = { certificate, sealed: record.private_key_enc };
      break;
    }
  }
  if (!found) throw new Error("not-for-you");
  const pkcs8 = await unsealKey(found.sealed, passphrase);
  let mime = await decryptEnvelope(der, { certificate: found.certificate, pkcs8 });
  let inner: SmimeStatus | null = null;
  if (isSignedSmime(new TextDecoder().decode(mime.subarray(0, 4096)))) {
    const { innerSignature } = await import("@/lib/smime/inner");
    const signed = await innerSignature(mime);
    mime = signed.mime;
    if (signed.kind === "check") {
      try {
        inner = await apiPost<SmimeStatus>(`${messagePath(message)}/smime-signature`, signed.check);
      } catch {
        inner = notChecked(signed.check.opaque, "the server could not be asked");
      }
    } else if (signed.kind === "unchecked") {
      inner = notChecked(signed.opaque, signed.reason);
    }
    if (inner && signed.kind !== "none" && signed.outside) inner = partlySigned(inner);
  }
  const body = readMimeBody(new TextDecoder().decode(mime));
  const attachments = body.attachments.filter((a) => !SIGNATURE_TYPES.includes(a.contentType));
  return { text: body.text, html: body.html, attachments, inner };
}

/**
 * An encrypted S/MIME message: what it is and, with an own certificate, the
 * passphrase box that opens it here; then the message, its files and the
 * signature inside it.
 */
export function SmimeEncryptedView({ message, emailTheme, lightEmailsDark }: {
  message: MessageDetail;
  emailTheme: "light" | "dark" | "auto";
  lightEmailsDark: LightEmailsDark;
}) {
  const t = useTranslations("reader.smime");
  const { data: identities } = useSmimeIdentities();
  const [passphrase, setPassphrase] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<DecryptError | null>(null);
  const [opened, setOpened] = useState<SmimeDecrypted | null>(null);
  const hasCerts = (identities?.length ?? 0) > 0;

  const decrypt = async () => {
    if (!passphrase || busy || !identities) return;
    setBusy(true);
    setError(null);
    try {
      setOpened(await decryptSmimeMessage(message, identities.map((i) => i.id), passphrase));
      setPassphrase("");
    } catch (e) {
      setError(decryptErrorKey(e));
    } finally {
      setBusy(false);
    }
  };

  if (opened) {
    return (
      <>
        <div className="mx-4 mt-4 flex items-center gap-2 text-xs text-muted-foreground" data-testid="smime-decrypted">
          <Lock className="size-3.5" />
          {t("decrypted")}
        </div>
        {opened.inner && <SmimeBanner message={{ smime_status: opened.inner, from_address: message.from_address }} />}
        {opened.attachments.length > 0 && <LocalFiles files={opened.attachments} testId="smime-attachments" />}
        <EmailRenderer
          html={opened.html}
          text={opened.text}
          blockRemoteResources={true}
          blockProxiedImages={true}
          theme={emailTheme}
          emailTheme={message.email_theme}
          lightEmailsDark={lightEmailsDark}
        />
      </>
    );
  }

  return (
    <div className="m-4 rounded-lg border border-blue-200 bg-blue-50 p-4 dark:border-blue-800 dark:bg-blue-950" data-testid="smime-encrypted">
      <div className="flex items-center gap-2">
        <Lock className="size-4 text-blue-600 dark:text-blue-400" />
        <span className="text-sm font-medium text-blue-800 dark:text-blue-200">{t("encrypted")}</span>
      </div>
      {hasCerts ? (
        <div className="mt-3 flex items-center gap-2">
          <input
            type="password"
            placeholder={t("passphrase")}
            aria-label={t("passphrase")}
            value={passphrase}
            onChange={(e) => setPassphrase(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void decrypt();
            }}
            className="rounded-md border border-border bg-background px-3 py-1.5 text-sm focus:border-primary focus:outline-none focus:ring-1 focus:ring-primary"
          />
          <button
            type="button"
            onClick={() => void decrypt()}
            disabled={!passphrase || busy}
            className="inline-flex items-center gap-1.5 rounded-md bg-primary px-3 py-1.5 text-sm font-medium text-primary-foreground transition-colors hover:bg-primary/90 disabled:opacity-50"
          >
            {busy && <Loader2 className="size-3.5 animate-spin" />}
            {t("decrypt")}
          </button>
        </div>
      ) : (
        identities && <p className="mt-1 text-xs text-blue-700 dark:text-blue-300">{t("needsCertificate")}</p>
      )}
      {error && (
        <p className="mt-2 text-xs text-red-700 dark:text-red-300" role="alert" data-testid="smime-decrypt-error">
          {t(`errors.${error}`)}
        </p>
      )}
    </div>
  );
}
