"use client";

import { Popover } from "radix-ui";
import { Lock, ShieldAlert, ShieldCheck, ShieldOff, ShieldQuestion } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { appLocale } from "@/lib/dateLocale";
import { useUiStore } from "@/stores/useUiStore";
import type { MessageDetail } from "@/types/message";
import type { SmimeVerdict } from "@/types/generated/SmimeVerdict";

type Tone = "good" | "bad" | "warn" | "neutral";

/** How a verdict looks: green when it holds, red when the message was changed. */
export function verdictTone(verdict: SmimeVerdict | null): Tone {
  switch (verdict) {
    case "valid":
      return "good";
    case "invalid":
      return "bad";
    case "unknown_issuer":
    case "expired":
    case "address_mismatch":
      return "warn";
    default:
      return "neutral";
  }
}

const TONE_BOX: Record<Tone, string> = {
  good: "border-green-200 bg-green-50 dark:border-green-800 dark:bg-green-950",
  bad: "border-red-200 bg-red-50 dark:border-red-800 dark:bg-red-950",
  warn: "border-amber-200 bg-amber-50 dark:border-amber-800 dark:bg-amber-950",
  neutral: "border-border bg-muted",
};

const TONE_ICON = {
  good: <ShieldCheck className="size-4 shrink-0 text-green-600 dark:text-green-400" />,
  bad: <ShieldOff className="size-4 shrink-0 text-red-600 dark:text-red-400" />,
  warn: <ShieldAlert className="size-4 shrink-0 text-amber-600 dark:text-amber-400" />,
  neutral: <ShieldQuestion className="size-4 shrink-0 text-muted-foreground" />,
} as const;

function formatDate(unix: number): string {
  return new Date(unix * 1000).toLocaleDateString(appLocale(), { year: "numeric", month: "short", day: "numeric" });
}

function Row({ label, children, mono }: { label: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="text-xs">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className={cn("break-words text-foreground", mono && "font-mono text-[11px] break-all")}>{children}</dd>
    </div>
  );
}

/**
 * The S/MIME notice above the body: who signed it and whether the signature
 * holds (click for the certificate), or that the message is encrypted and
 * cannot be opened yet. Nothing for other mail.
 */
export function SmimeBanner({ message }: { message: Pick<MessageDetail, "smime_status" | "from_address"> }) {
  const t = useTranslations("reader.smime");
  const shouldAnimate = useUiStore((s) => s.effectiveAnimationMode) !== "off";
  const status = message.smime_status;
  if (!status) return null;

  if (status.kind === "encrypted") {
    return (
      <div className="mx-4 mt-4 rounded-lg border border-blue-200 bg-blue-50 p-4 dark:border-blue-800 dark:bg-blue-950" data-testid="smime-encrypted">
        <div className="flex items-center gap-2">
          <Lock className="size-4 text-blue-600 dark:text-blue-400" />
          <span className="text-sm font-medium text-blue-800 dark:text-blue-200">{t("encrypted")}</span>
        </div>
        <p className="mt-1 text-xs text-blue-700 dark:text-blue-300">{t("encryptedLater")}</p>
      </div>
    );
  }

  const verdict = status.verdict;
  const tone = verdictTone(verdict);
  const signer = status.signer;
  const signerAddress = signer?.emails[0] ?? t("unknownSigner");
  const from = message.from_address || t("unknownSigner");
  const summary = (() => {
    switch (verdict) {
      case "valid":
        return t("valid", { address: signerAddress });
      case "invalid":
        return t("invalid");
      case "unknown_issuer":
        return t("unknownIssuer", { address: signerAddress });
      case "expired":
        return t("expired", { address: signerAddress });
      case "address_mismatch":
        return t("addressMismatch", { address: signerAddress, from });
      default:
        return t("notChecked");
    }
  })();

  // Valid when it was signed, expired since: the verdict holds, with a note.
  const expiredNote = status.expired_on != null ? t("expiredSince", { date: formatDate(status.expired_on) }) : null;
  // Changed after it was signed: often a mailing list or a forwarder, not an attack.
  const invalidHint = verdict === "invalid" ? t("invalidHint") : null;

  return (
    <Popover.Root>
      <Popover.Trigger asChild>
        <button
          type="button"
          data-testid="smime-signed"
          data-verdict={verdict ?? ""}
          title={t("showDetails")}
          className={cn("mx-4 mt-4 flex w-[calc(100%-2rem)] items-center gap-2 rounded-lg border p-3 text-left hover:opacity-90", TONE_BOX[tone])}
        >
          {TONE_ICON[tone]}
          <span className="text-xs font-medium">
            {summary}
            {expiredNote && <span className="block font-normal text-muted-foreground">{expiredNote}</span>}
            {invalidHint && (
              <span className="block font-normal text-muted-foreground" data-testid="smime-invalid-hint">
                {invalidHint}
              </span>
            )}
          </span>
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          className={cn(
            "z-50 w-96 max-w-[calc(100vw-1rem)] rounded-lg border border-border bg-background p-3 shadow-lg",
            shouldAnimate &&
              "duration-150 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95",
          )}
          side="bottom"
          align="start"
          sideOffset={6}
          collisionPadding={8}
          data-testid="smime-details"
        >
          <p className="text-sm font-medium">{t("detailsTitle")}</p>
          <p className="mt-1 text-xs text-muted-foreground">{summary}</p>
          {expiredNote && <p className="mt-1 text-xs text-muted-foreground" data-testid="smime-expired-since">{expiredNote}</p>}
          {signer ? (
            <dl className="mt-2 space-y-1.5 border-t border-border pt-2">
              <Row label={t("issuedTo")}>{signer.subject}</Row>
              {signer.emails.length > 0 && <Row label={t("addresses")}>{signer.emails.join(", ")}</Row>}
              <Row label={t("issuedBy")}>{signer.issuer}</Row>
              <Row label={t("validity")}>
                {t("validityRange", { from: formatDate(signer.not_before), until: formatDate(signer.not_after) })}
              </Row>
              {status.signed_at != null && <Row label={t("signedAt")}>{formatDate(status.signed_at)}</Row>}
              <Row label={t("fingerprint")} mono>{signer.fingerprint}</Row>
              {signer.serial && <Row label={t("serial")} mono>{signer.serial}</Row>}
              {status.reason && <Row label={t("reason")}>{status.reason}</Row>}
              <Row label={t("revocation")}>{t("revocationNotChecked")}</Row>
            </dl>
          ) : (
            status.reason && <p className="mt-2 text-xs text-muted-foreground break-words">{t("reason")}: {status.reason}</p>
          )}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
