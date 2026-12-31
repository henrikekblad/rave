"use client";

import { useCallback, useState } from "react";
import { toast } from "sonner";
import { useComposeStore } from "@/stores/useComposeStore";
import { fetchPgpBody, type SendParams } from "@/hooks/useCompose";
import { usePgpKeys, useServerCapability } from "@/hooks/usePgp";
import { signContent, encryptMessage, keyForAddress } from "@/lib/pgp/client";
import { buildInlinePgp } from "@/lib/pgp/inlineSend";
import { lookupPublicKey, ownSigningKey } from "@/lib/pgp/lookup";
import { encryptionRecipients } from "@/lib/pgp/recipients";
import type { PgpKeyRecord, PgpSendRequest } from "@/types/pgp";
import type { Identity } from "@/types/identity";
import { translate } from "@/lib/i18n";

/** The user's OpenPGP keys, when the server offers OpenPGP. */
export function usePgpAvailable() {
  const pgpCapable = useServerCapability("pgp");
  const { data: pgpKeys } = usePgpKeys();
  const hasPgpKeys = pgpCapable && (pgpKeys?.length ?? 0) > 0;
  return { pgpKeys, hasPgpKeys };
}

/**
 * A signed or encrypted send, once the passphrase is in: the From address's
 * key, the recipients' public keys (asking before sending to those without
 * one), and the message signed or encrypted in the browser.
 */
export function useComposePgp({
  pgpKeys,
  identities,
  doSend,
  setPassphraseOpen,
}: {
  pgpKeys: ReturnType<typeof usePgpKeys>["data"];
  identities: Identity[] | undefined;
  doSend: (pgp?: ((params: SendParams) => Promise<PgpSendRequest>) | null) => void;
  setPassphraseOpen: (open: boolean) => void;
}) {
  const { to, cc, bcc, fromIdentityId, closeCompose, pgpMode, pgpInline } = useComposeStore();
  const [pgpSending, setPgpSending] = useState(false);
  const [missingKeysPending, setMissingKeysPending] = useState<{
    recipients: string[];
    pubKeys: string[];
    keyRecord: PgpKeyRecord;
    passphrase: string;
  } | null>(null);

  // Handle PGP signing/encryption before the actual send.
  const doEncryptAndSend = useCallback(async (
    pubKeys: string[],
    keyRecord: PgpKeyRecord,
    passphrase: string,
  ) => {
    closeCompose();
    doSend(async (params) => {
      if (pgpInline) {
        // Inline: the text an armored message, each file encrypted on its own.
        return buildInlinePgp({
          mode: "encrypt",
          text: params.body,
          draftId: params.draftId,
          files: useComposeStore.getState().attachments,
          privateKeyArmored: keyRecord.private_key_enc,
          passphrase,
          publicKeyArmoreds: pubKeys,
        });
      }
      // The whole body (text, HTML, attachments) encrypted, signed inside.
      const { part } = await fetchPgpBody(params);
      const { ciphertext } = await encryptMessage({
        publicKeyArmoreds: pubKeys,
        content: part,
        privateKeyArmored: keyRecord.private_key_enc,
        passphrase,
      });
      return { mode: "encrypt", signature: null, ciphertext, micalg: "pgp-sha256", signed_part: null, inline: false, files: [] };
    });
  }, [closeCompose, doSend, pgpInline]);

  const handleMissingKeysConfirm = useCallback(async () => {
    if (!missingKeysPending) return;
    const { pubKeys, keyRecord, passphrase } = missingKeysPending;
    setMissingKeysPending(null);
    setPgpSending(true);
    try {
      await doEncryptAndSend(pubKeys, keyRecord, passphrase);
    } catch (e) {
      toast.error(e instanceof Error ? e.message : translate("compose.pgp")("failed"));
    } finally {
      setPgpSending(false);
    }
  }, [missingKeysPending, doEncryptAndSend]);

  const handlePgpSend = useCallback(async (passphrase: string) => {
    setPassphraseOpen(false);
    if (!pgpKeys || pgpKeys.length === 0) return;

    setPgpSending(true);
    try {
      // The From address's own key (as Settings → Accounts shows it), else the newest.
      const fromEmail = identities?.find((i) => i.id === fromIdentityId)?.email;
      const key = (fromEmail ? await ownSigningKey(fromEmail, pgpKeys, identities ?? []) : null) ?? pgpKeys[0];
      const keyRecord = await (await import("@/lib/api")).apiGet<PgpKeyRecord>(`/pgp/keys/${key.id}`);
      if (pgpMode === "sign") {
        closeCompose();
        doSend(async (params) => {
          if (pgpInline) {
            // Inline: a cleartext signature, each file with its own .sig.
            return buildInlinePgp({
              mode: "sign",
              text: params.body,
              draftId: params.draftId,
              files: useComposeStore.getState().attachments,
              privateKeyArmored: keyRecord.private_key_enc,
              passphrase,
            });
          }
          // RFC 3156: the signature covers the body exactly as it is sent.
          const { part } = await fetchPgpBody(params);
          const { signature, micalg } = await signContent({
            privateKeyArmored: keyRecord.private_key_enc,
            passphrase,
            part,
          });
          return { mode: "sign", signature, ciphertext: null, micalg, signed_part: part, inline: false, files: [] };
        });
      } else {
        // Encrypt: look up recipient public keys (your own, WKD, then the server's key servers),
        // by bare address. Your own addresses this key covers (the sender, the identity it is
        // assigned to, or one its user IDs carry) need none: it is in already.
        const lower = (a: string) => a.trim().toLowerCase();
        const covered = new Set<string>();
        const senderEmail = identities?.find((i) => i.id === fromIdentityId)?.email;
        if (senderEmail) covered.add(lower(senderEmail));
        for (const i of identities ?? []) {
          if (key.identity_id != null && i.id === key.identity_id) covered.add(lower(i.email));
        }
        const listed = encryptionRecipients([to, cc, bcc], covered);
        const mine = new Set((identities ?? []).map((i) => lower(i.email)));
        const coversMine = await Promise.all(
          listed.map((r) =>
            mine.has(lower(r.address))
              ? keyForAddress({ armored: key.public_key, email: r.address }).catch(() => null)
              : null,
          ),
        );
        const recipients = listed.filter((_, i) => !coversMine[i]);

        const results = await Promise.all(
          recipients.map((r) => lookupPublicKey(r.address).catch(() => null))
        );

        const pubKeys: string[] = [key.public_key];
        const missingRecipients: string[] = [];
        for (let i = 0; i < recipients.length; i++) {
          const found = results[i];
          if (found) {
            pubKeys.push(found.key);
            // Say where a key not from the address's own domain (or your own keys) came from.
            if (found.source !== "wkd" && found.source !== "own") {
              toast.info(translate("compose.pgp")("keyFromServer", { address: recipients[i].address, server: found.source }));
            }
          } else {
            // Shown with the name; looked up by the address.
            missingRecipients.push(recipients[i].label);
          }
        }

        if (missingRecipients.length > 0) {
          // Pause and show the missing-keys dialog; resume via handleMissingKeysConfirm.
          setMissingKeysPending({ recipients: missingRecipients, pubKeys, keyRecord, passphrase });
          return;
        }

        await doEncryptAndSend(pubKeys, keyRecord, passphrase);
      }
    } catch (e) {
      toast.error(e instanceof Error ? e.message : translate("compose.pgp")("failed"));
    } finally {
      setPgpSending(false);
    }
  }, [pgpMode, pgpInline, pgpKeys, to, cc, bcc, closeCompose, doSend, doEncryptAndSend, fromIdentityId, identities, setPassphraseOpen]);

  return { pgpSending, handlePgpSend, missingKeysPending, setMissingKeysPending, handleMissingKeysConfirm };
}
