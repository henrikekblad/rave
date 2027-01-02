"use client";

import { useState, useEffect, useMemo } from "react";
import { ShieldAlert, Lock, ShieldCheck, ShieldOff, Loader2 } from "lucide-react";
import type { LightEmailsDark } from "../EmailRenderer";
import { EmailRenderer } from "../EmailRenderer";
import type { ShownTrackers } from "@/lib/blockedTrackers";
import type { MessageDetail } from "@/types/message";
import { usePgpKeys, useServerCapability } from "@/hooks/usePgp";
import { useTranslations } from "@/lib/i18n";
import { LocalFiles } from "./LocalFiles";
import { decryptMessage, verifySignature } from "@/lib/pgp/client";
import { lookupPublicKey, type KeySource } from "@/lib/pgp/lookup";
import { PgpKeySourceNote } from "../PgpKeySourceNote";
import { SmimeBanner } from "./SmimeStatus";
import { SmimeEncryptedView } from "./SmimeDecrypt";
import { InlinePgpView, encryptedAttachments, inlinePgpSource } from "./InlinePgp";
import { TranslatableBody } from "./TranslateBar";

/*
 * The body of a message in the reading pane: as sent, opened here when it is
 * PGP or S/MIME encrypted, with the signature's check above it.
 */
type PgpBodyViewProps = {
  message: MessageDetail;
  emailTheme: "light" | "dark" | "auto";
  blockRemoteResources: boolean;
  blockProxiedImages: boolean;
  shownTrackers: ShownTrackers;
  lightEmailsDark: LightEmailsDark;
};

/** Whether a decrypted message has text or HTML that shows something. */
export function hasDecryptedBody({ text, html }: { text: string; html: string | null }): boolean {
  if (text.trim() !== "") return true;
  if (html === null) return false;
  if (/<(img|video|table|hr|iframe|svg)\b/i.test(html)) return true;
  return html.replace(/<(style|script|head)\b[\s\S]*?<\/\1>/gi, "").replace(/<[^>]*>|&nbsp;/g, "").trim() !== "";
}

/**
 * The files of a decrypted message, to save: decrypted in the browser, so
 * they are links to the bytes here (the server only has them encrypted).
 */
export function DecryptedAttachments({ files }: { files: import("@/lib/pgp/mime").DecryptedAttachment[] }) {
  return <LocalFiles files={files} testId="pgp-attachments" />;
}

export function PgpBodyView({ message, emailTheme, blockRemoteResources, blockProxiedImages, shownTrackers, lightEmailsDark }: PgpBodyViewProps) {
  const t = useTranslations("reader.pgp");
  const [pgpDecrypted, setPgpDecrypted] = useState<import("@/types/pgp").DecryptResult | null>(null);
  const [pgpDecryptPassphrase, setPgpDecryptPassphrase] = useState("");
  const [pgpDecrypting, setPgpDecrypting] = useState(false);
  const [verifyResult, setVerifyResult] = useState<"idle" | "valid" | "invalid" | "no_key">("idle");
  // Parts beside the signed one (not shown): never a valid signature.
  const pgpOutside = message.pgp_status?.kind === "signed" && message.pgp_status.outside;
  const pgpVerifyStatus = pgpOutside ? "invalid" : verifyResult;
  // Where the sender's key came from (WKD or a key server), shown with a valid signature.
  const [pgpKeySource, setPgpKeySource] = useState<KeySource | null>(null);
  const { data: pgpKeys } = usePgpKeys();
  const decryptedFiles = pgpDecrypted?.attachments ?? [];
  // Inline PGP (armored blocks in the text, files encrypted one by one):
  // only for a message that is not PGP/MIME, with PGP on.
  const pgpCapable = useServerCapability("pgp", false);
  const inlineSource = useMemo(
    () => (pgpCapable && !message.pgp_status ? inlinePgpSource(message) : null),
    [pgpCapable, message],
  );
  const inlineFiles = useMemo(
    () => (pgpCapable && !message.pgp_status ? encryptedAttachments(message) : []),
    [pgpCapable, message],
  );

  useEffect(() => {
    if (!message.pgp_status || message.pgp_status.kind !== "signed") return;
    const { signature, signed_content, outside } = message.pgp_status;
    if (outside || !signature || !signed_content) return;

    // Look up the sender's public key via WKD using the From address.
    // We verify against the sender's key, not the recipient's.
    const senderEmail = message.from_address;

    void (async () => {
      if (!senderEmail) {
        setVerifyResult("no_key");
        return;
      }
      try {
        const found = await lookupPublicKey(senderEmail);
        if (!found) {
          setVerifyResult("no_key");
          return;
        }
        const { verified } = await verifySignature({
          publicKeyArmored: found.key,
          contentB64: signed_content,
          signature,
        });
        setPgpKeySource(found.source);
        setVerifyResult(verified);
      } catch {
        setVerifyResult("no_key");
      }
    })();
  }, [message.pgp_status, message.from_address]);

  async function handleDecrypt() {
    if (!message.pgp_status?.ciphertext || !pgpKeys?.length) return;
    const key = pgpKeys[0];
    let keyRecord: import("@/types/pgp").PgpKeyRecord;
    try {
      keyRecord = await (await import("@/lib/api")).apiGet<import("@/types/pgp").PgpKeyRecord>(`/pgp/keys/${key.id}`);
    } catch {
      return;
    }
    // For encrypted+signed messages, look up the sender's public key so the
    // worker can verify the embedded signature against the correct key.
    let senderPublicKeyArmored: string | undefined;
    if (message.from_address) {
      // Not finding one is non-fatal; decrypt will surface 'no_key' verified status.
      const found = await lookupPublicKey(message.from_address).catch(() => null);
      if (found) {
        senderPublicKeyArmored = found.key;
        setPgpKeySource(found.source);
      }
    }
    setPgpDecrypting(true);
    try {
      const result = await decryptMessage({
        privateKeyArmored: keyRecord.private_key_enc,
        passphrase: pgpDecryptPassphrase,
        ciphertext: message.pgp_status.ciphertext,
        senderPublicKeyArmored,
      });
      setPgpDecrypted(result);
      setPgpDecryptPassphrase("");
    } catch (e) {
      console.error("Decrypt failed:", e);
    } finally {
      setPgpDecrypting(false);
    }
  }

  const plainBody = (
    <TranslatableBody html={message.html} text={message.text}>
      {(body) => (
        <EmailRenderer
          html={body.html}
          text={body.text}
          blockRemoteResources={blockRemoteResources}
          blockProxiedImages={blockProxiedImages}
          shownTrackers={shownTrackers}
          theme={emailTheme}
          emailTheme={message.email_theme}
          lightEmailsDark={lightEmailsDark}
          imageMessage={{ folder: message.folder_id, uid: message.uid }}
          linkHosts={message.link_hosts}
        />
      )}
    </TranslatableBody>
  );

  if (inlineSource !== null || inlineFiles.length > 0) {
    return (
      <>
        <SmimeBanner message={message} />
        <InlinePgpView message={message} source={inlineSource} files={inlineFiles} body={plainBody} />
      </>
    );
  }

  return (
    <>
      {/* S/MIME: the signature as the server checked it, or encrypted (opened here with your certificate) */}
      <SmimeBanner message={message} />
      {message.smime_status?.kind === "encrypted" && (
        <SmimeEncryptedView message={message} emailTheme={emailTheme} lightEmailsDark={lightEmailsDark} />
      )}

      {message.pgp_status?.kind === "encrypted" && !pgpDecrypted && (
        <div className="m-4 rounded-lg border border-blue-200 bg-blue-50 dark:border-blue-800 dark:bg-blue-950 p-4">
          <div className="flex items-center gap-2 mb-2">
            <Lock className="size-4 text-blue-600 dark:text-blue-400" />
            <span className="text-sm font-medium text-blue-800 dark:text-blue-200">
              {t("encrypted")}
            </span>
          </div>
          {pgpKeys && pgpKeys.length > 0 ? (
            <div className="flex items-center gap-2 mt-3">
              <input
                type="password"
                placeholder={t("passphrase")}
                value={pgpDecryptPassphrase}
                onChange={(e) => setPgpDecryptPassphrase(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter") handleDecrypt(); }}
                className="rounded-md border border-border bg-background px-3 py-1.5 text-sm focus:border-primary focus:outline-none focus:ring-1 focus:ring-primary"
              />
              <button
                type="button"
                onClick={handleDecrypt}
                disabled={!pgpDecryptPassphrase || pgpDecrypting}
                className="inline-flex items-center gap-1.5 rounded-md bg-primary px-3 py-1.5 text-sm font-medium text-primary-foreground hover:bg-primary/90 disabled:opacity-50 transition-colors"
              >
                {pgpDecrypting && <Loader2 className="size-3.5 animate-spin" />}
                {t("decrypt")}
              </button>
            </div>
          ) : (
            <p className="text-xs text-blue-700 dark:text-blue-300 mt-1">
              {t("noKeys")}
            </p>
          )}
        </div>
      )}

      {message.pgp_status?.kind === "signed" && (
        <div className={`mx-4 mt-4 rounded-lg border p-3 flex items-center gap-2 ${
          pgpVerifyStatus === "valid"
            ? "border-green-200 bg-green-50 dark:border-green-800 dark:bg-green-950"
            : pgpVerifyStatus === "invalid"
            ? "border-red-200 bg-red-50 dark:border-red-800 dark:bg-red-950"
            : "border-border bg-muted"
        }`}>
          {pgpVerifyStatus === "valid" ? (
            <ShieldCheck className="size-4 text-green-600 dark:text-green-400 shrink-0" />
          ) : pgpVerifyStatus === "invalid" ? (
            <ShieldOff className="size-4 text-red-600 dark:text-red-400 shrink-0" />
          ) : (
            <ShieldAlert className="size-4 text-muted-foreground shrink-0" />
          )}
          <span className="text-xs font-medium">
            {pgpVerifyStatus === "valid"
              ? <>
                  {t("signedBy", { address: message.from_address ?? t("unknownSigner") })}
                  <PgpKeySourceNote source={pgpKeySource} />
                </>
              : pgpVerifyStatus === "invalid"
              ? <>
                  {t("invalidSignature")}
                  {message.pgp_status.outside && (
                    <span className="block font-normal text-muted-foreground" data-testid="pgp-parts-outside">
                      {t("partsOutside")}
                    </span>
                  )}
                </>
              : pgpVerifyStatus === "no_key"
              ? t("noKey")
              : t("verifying")}
          </span>
        </div>
      )}

      {pgpDecrypted?.verified !== "unsigned" && pgpDecrypted && (
        <div className={`mx-4 mt-4 rounded-lg border p-3 flex items-center gap-2 ${
          pgpDecrypted.verified === "valid"
            ? "border-green-200 bg-green-50 dark:border-green-800 dark:bg-green-950"
            : pgpDecrypted.verified === "invalid"
            ? "border-red-200 bg-red-50 dark:border-red-800 dark:bg-red-950"
            : "border-border bg-muted"
        }`}>
          {pgpDecrypted.verified === "valid" ? (
            <ShieldCheck className="size-4 text-green-600 dark:text-green-400 shrink-0" />
          ) : pgpDecrypted.verified === "invalid" ? (
            <ShieldOff className="size-4 text-red-600 dark:text-red-400 shrink-0" />
          ) : (
            <ShieldAlert className="size-4 text-muted-foreground shrink-0" />
          )}
          <span className="text-xs font-medium">
            {pgpDecrypted.verified === "valid"
              ? <>
                  {t("signedBy", { address: message.from_address ?? t("unknownSigner") })}
                  <PgpKeySourceNote source={pgpKeySource} />
                </>
              : pgpDecrypted.verified === "invalid"
              ? t("invalidSignature")
              : t("noKey")}
          </span>
        </div>
      )}

      {decryptedFiles.length > 0 && <DecryptedAttachments files={decryptedFiles} />}

      {pgpDecrypted ? (
        // Only files (a message forwarded as attachment, its text empty): no
        // "No content" notice under them.
        hasDecryptedBody(pgpDecrypted) || decryptedFiles.length === 0 ? (
          // Decrypted here: translated here too (Bergamot), never sent to the server's LibreTranslate.
          <TranslatableBody html={pgpDecrypted.html} text={pgpDecrypted.text} localOnly>
            {(body) => (
              <EmailRenderer
                html={body.html}
                text={body.text}
                blockRemoteResources={true}
                blockProxiedImages={true}
                theme={emailTheme}
                emailTheme={message.email_theme}
                lightEmailsDark={lightEmailsDark}
              />
            )}
          </TranslatableBody>
        ) : null
      ) : message.pgp_status?.kind === "encrypted" || message.smime_status?.kind === "encrypted" ? null : plainBody}
    </>
  );
}
