"use client";

import { useEffect, useState } from "react";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { apiGet } from "@/lib/api";
import { useTranslations } from "@/lib/i18n";
import { rememberOnboardingShortcuts } from "@/lib/shortcuts/onboardingChoice";
import { SHORTCUT_PRESETS, type ShortcutPresetId } from "@/lib/shortcuts/presets";
import { cn } from "@/lib/utils";

interface InvitationStatus {
  valid: boolean;
  reason: string | null;
  login: string | null;
  provider?: { id: string; display_name: string } | null;
}

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";

/**
 * The page an SSO invitation email links to. The server checks the token
 * again when the SSO flow starts and when the provider callback returns;
 * this page only shows the state and starts the provider flow.
 *
 * Before that, the new user may pick a keyboard shortcut set by the mail
 * program they know best (board card #250, issue #168); it is optional, no
 * choice keeps the default, and it is saved to the account after sign-in
 * (lib/shortcuts/onboardingChoice).
 */
export default function OnboardingPage() {
  const t = useTranslations("auth.onboarding");
  const ta = useTranslations("auth");
  const [token] = useState<string | null>(() => {
    if (typeof window === "undefined") return null;
    return new URLSearchParams(window.location.search).get("token");
  });
  const [queryError] = useState<string | null>(() => {
    if (typeof window === "undefined") return null;
    return new URLSearchParams(window.location.search).get("error");
  });
  const [loading, setLoading] = useState(Boolean(token));
  const [status, setStatus] = useState<InvitationStatus | null>(null);
  const [shortcutSet, setShortcutSet] = useState<ShortcutPresetId | null>(null);

  // Read the token once, then take it out of the address bar (and browser
  // history) so it is not left on screen or sent on with later navigations.
  useEffect(() => {
    if (typeof window === "undefined") return;
    const url = new URL(window.location.href);
    if (!url.searchParams.has("token")) return;
    url.searchParams.delete("token");
    window.history.replaceState(window.history.state, "", `${url.pathname}${url.search}${url.hash}`);
  }, []);

  useEffect(() => {
    if (!token) return;
    let cancelled = false;
    apiGet<InvitationStatus>(`/auth/invitations/${encodeURIComponent(token)}`)
      .catch(() => ({ valid: false, reason: "invalid", login: null, provider: null }))
      .then((invitation) => {
        if (cancelled) return;
        setStatus(invitation);
        setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [token]);

  function start(providerId: string) {
    if (!token) return;
    if (shortcutSet && status?.login) rememberOnboardingShortcuts(shortcutSet, status.login);
    window.location.assign(
      `${BASE}/api/auth/invitations/${encodeURIComponent(token)}/start?provider=${encodeURIComponent(providerId)}`,
    );
  }

  const errorKey = (
    reason: string | null | undefined,
  ): "expired" | "used" | "invalid" | "emailMismatch" | "emailUnverified" | "disabled" | "unavailable" | "noProvider" | "linkedElsewhere" | "alreadyLinked" | "accountUsed" | "failed" => {
    switch (reason) {
      case "expired":
        return "expired";
      case "used":
        return "used";
      case "revoked":
      case "invalid":
        return "invalid";
      case "email_mismatch":
        return "emailMismatch";
      case "email_unverified":
        return "emailUnverified";
      case "disabled":
        return "disabled";
      case "unavailable":
        return "unavailable";
      case "provider":
        return "noProvider";
      case "linked_elsewhere":
        return "linkedElsewhere";
      case "already_linked":
        return "alreadyLinked";
      case "account_used":
        return "accountUsed";
      default:
        return "failed";
    }
  };

  const statusError = status && !status.valid ? status.reason : null;
  const effectiveError = queryError ?? statusError;
  const provider = status?.provider ?? null;
  const canRetry = Boolean(token) && status?.valid === true;

  return (
    <div className="flex min-h-screen items-center justify-center bg-background px-4 py-8">
      <div className="w-full max-w-sm">
        <div className="mb-8 text-center">
          <h1 className="text-3xl font-bold tracking-tight text-foreground">Rave</h1>
        </div>
        <Card className="rounded-lg">
          <CardHeader>
            <CardTitle className="text-lg">{t("title")}</CardTitle>
            <CardDescription>
              {status?.login ? t("descriptionFor", { login: status.login }) : t("description")}
            </CardDescription>
          </CardHeader>
          <CardContent>
            {loading ? (
              <div className="flex justify-center py-4">
                <div className="size-6 animate-spin rounded-full border-4 border-muted border-t-primary" />
              </div>
            ) : (
              <div className="flex flex-col gap-3">
                {effectiveError && (
                  <div role="alert" className="rounded-md bg-destructive/10 px-4 py-3 text-sm text-destructive wrap-anywhere">
                    {t(errorKey(effectiveError))}
                  </div>
                )}
                {canRetry && provider && <ShortcutSetStep value={shortcutSet} onChange={setShortcutSet} />}
                {canRetry ? (
                  provider ? (
                    <Button
                      type="button"
                      className="w-full"
                      size="lg"
                      onClick={() => start(provider.id)}
                    >
                      {ta("continueWithProvider", { provider: provider.display_name })}
                    </Button>
                  ) : (
                    <p role="alert" className="text-sm text-destructive">
                      {t("noProvider")}
                    </p>
                  )
                ) : (
                  !effectiveError && (
                    <div role="alert" className="rounded-md bg-destructive/10 px-4 py-3 text-sm text-destructive wrap-anywhere">
                      {t("invalid")}
                    </div>
                  )
                )}
              </div>
            )}
          </CardContent>
        </Card>
      </div>
    </div>
  );
}

/**
 * The optional step: which mail program's keys the user knows best. Nothing
 * is picked at first (the default set stays); a picked one can be taken back.
 */
function ShortcutSetStep({ value, onChange }: { value: ShortcutPresetId | null; onChange: (v: ShortcutPresetId | null) => void }) {
  const t = useTranslations("auth.onboarding");
  const ts = useTranslations("shortcuts");
  const th = useTranslations("settings.shortcuts");
  return (
    <fieldset className="mb-2 flex flex-col gap-2" data-testid="onboarding-shortcuts">
      <legend className="mb-1 text-sm font-medium text-foreground">{t("shortcutsTitle")}</legend>
      <p className="text-xs text-muted-foreground">{t("shortcutsDescription")}</p>
      <div role="radiogroup" aria-label={t("shortcutsTitle")} className="grid gap-2">
        {SHORTCUT_PRESETS.map((p) => (
          <label
            key={p}
            className={cn(
              "flex cursor-pointer items-start gap-3 rounded-lg border p-2.5 text-sm transition-colors",
              p === value ? "border-primary bg-primary/5" : "border-border hover:bg-accent/50",
            )}
          >
            <input
              type="radio"
              name="onboarding-shortcut-set"
              value={p}
              checked={p === value}
              onChange={() => onChange(p)}
              className="mt-0.5 size-4 shrink-0 cursor-pointer accent-primary"
            />
            <span>
              <span className="block font-medium">{ts(`presets.${p}`)}</span>
              <span className="block text-xs text-muted-foreground">{th(`hints.${p}`)}</span>
            </span>
          </label>
        ))}
      </div>
      <p className="text-xs text-muted-foreground">
        {value ? t("shortcutsLater") : t("shortcutsSkip")}{" "}
        {value && (
          <button type="button" className="underline hover:text-foreground" onClick={() => onChange(null)}>
            {t("shortcutsClear")}
          </button>
        )}
      </p>
    </fieldset>
  );
}
