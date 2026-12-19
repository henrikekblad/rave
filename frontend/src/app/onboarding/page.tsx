"use client";

import { useEffect, useState } from "react";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { apiGet } from "@/lib/api";
import { useTranslations } from "@/lib/i18n";

interface InvitationStatus {
  valid: boolean;
  reason: string | null;
  login: string | null;
}

interface Provider {
  id: string;
  display_name: string;
}

interface ProvidersResponse {
  providers: Provider[];
}

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";

/**
 * The page an SSO invitation email links to. The server checks the token
 * again when the SSO flow starts and when the provider callback returns;
 * this page only shows the state and starts the provider flow.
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
  const [providers, setProviders] = useState<Provider[]>([]);

  useEffect(() => {
    if (!token) return;
    let cancelled = false;
    Promise.all([
      apiGet<InvitationStatus>(`/auth/invitations/${encodeURIComponent(token)}`).catch(() => ({
        valid: false,
        reason: "invalid",
        login: null,
      })),
      apiGet<ProvidersResponse>("/auth/providers").catch(() => ({ providers: [] })),
    ]).then(([invitation, providerList]) => {
      if (cancelled) return;
      setStatus(invitation);
      setProviders(providerList.providers ?? []);
      setLoading(false);
    });
    return () => {
      cancelled = true;
    };
  }, [token]);

  function start(providerId: string) {
    if (!token) return;
    window.location.assign(
      `${BASE}/api/auth/invitations/${encodeURIComponent(token)}/start?provider=${encodeURIComponent(providerId)}`,
    );
  }

  const errorKey = (
    reason: string | null | undefined,
  ): "expired" | "used" | "invalid" | "emailMismatch" | "emailUnverified" | "disabled" | "unavailable" | "noProvider" | "linkedElsewhere" | "failed" => {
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
      default:
        return "failed";
    }
  };

  const statusError = status && !status.valid ? status.reason : null;
  const effectiveError = queryError ?? statusError;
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
                {canRetry ? (
                  providers.length === 0 ? (
                    <p role="alert" className="text-sm text-destructive">
                      {t("noProvider")}
                    </p>
                  ) : (
                    providers.map((provider) => (
                      <Button
                        key={provider.id}
                        type="button"
                        className="w-full"
                        size="lg"
                        onClick={() => start(provider.id)}
                      >
                        {ta("continueWithProvider", { provider: provider.display_name })}
                      </Button>
                    ))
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
