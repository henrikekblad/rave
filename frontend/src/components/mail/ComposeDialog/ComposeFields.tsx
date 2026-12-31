"use client";

import type { RefObject } from "react";
import { AlertTriangle } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import { useComposeStore } from "@/stores/useComposeStore";
import type { Identity } from "@/types/identity";
import { RecipientInput } from "./RecipientInput";
import { countRecipients } from "./utils";

/** From, To, Cc, Bcc and Subject, and a warning for a long list of recipients. */
export function ComposeFields({
  identities,
  onIdentityChange,
  toInputRef,
}: {
  identities: Identity[] | undefined;
  onIdentityChange: (id: number | null) => void;
  toInputRef: RefObject<HTMLInputElement | null>;
}) {
  const t = useTranslations("compose");
  const { to, cc, bcc, subject, showCc, showBcc, fromIdentityId, setField, setShowCc, setShowBcc } = useComposeStore();
  return (
    <>
      <div className="flex flex-col border-b border-border">
        {identities && identities.length > 1 && (
          <div className="flex items-center border-b border-border/50 px-4">
            <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
              {t("from")}
            </label>
            <select
              value={fromIdentityId ?? ""}
              onChange={(e) => onIdentityChange(e.target.value ? Number(e.target.value) : null)}
              className="flex-1 bg-transparent py-2 text-sm outline-none"
            >
              {identities.map((identity) => (
                <option key={identity.id} value={identity.id}>
                  {identity.display_name
                    ? `${identity.display_name} <${identity.email}>`
                    : identity.email}
                </option>
              ))}
            </select>
          </div>
        )}
        <div className="flex items-center border-b border-border/50 px-4">
          <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
            {t("to")}
          </label>
          <RecipientInput
            inputRef={toInputRef}
            value={to}
            onChange={(v) => setField("to", v)}
            placeholder={t("recipients")}
          />
          <div className="ml-2 flex items-center gap-1">
            {!showCc && (
              <button
                className="text-xs text-muted-foreground hover:text-foreground"
                onClick={() => setShowCc(true)}
              >
                {t("cc")}
              </button>
            )}
            {!showBcc && (
              <button
                className="text-xs text-muted-foreground hover:text-foreground"
                onClick={() => setShowBcc(true)}
              >
                {t("bcc")}
              </button>
            )}
          </div>
        </div>

        {showCc && (
          <div className="flex items-center border-b border-border/50 px-4">
            <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
              {t("cc")}
            </label>
            <RecipientInput
              value={cc}
              onChange={(v) => setField("cc", v)}
            />
          </div>
        )}

        {showBcc && (
          <div className="flex items-center border-b border-border/50 px-4">
            <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
              {t("bcc")}
            </label>
            <RecipientInput
              value={bcc}
              onChange={(v) => setField("bcc", v)}
            />
          </div>
        )}

        <div className="flex items-center px-4">
          <label className="min-w-12 shrink-0 whitespace-nowrap pr-2 text-xs text-muted-foreground">
            {t("subject")}
          </label>
          <input
            type="text"
            value={subject}
            onChange={(e) => setField("subject", e.target.value)}
            className="flex-1 bg-transparent py-2 text-sm outline-none placeholder:text-muted-foreground/50"
          />
        </div>
      </div>

      {/* Recipient count warning */}
      {countRecipients(to, cc, bcc) > 10 && (
        <div className="flex items-center gap-2 border-b border-yellow-300/50 bg-yellow-50 px-4 py-2 dark:border-yellow-700/50 dark:bg-yellow-950/30">
          <AlertTriangle className="size-4 shrink-0 text-yellow-600 dark:text-yellow-500" />
          <span className="text-xs text-yellow-700 dark:text-yellow-400">
            {t("tooManyRecipients", { count: 10 })}
          </span>
        </div>
      )}
    </>
  );
}
