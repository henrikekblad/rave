"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { Copy, ExternalLink, Loader2, RotateCcw } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  useDeviceSignInCancel,
  useDeviceSignInStart,
  useDeviceSignInStatus,
  type DeviceSignIn,
  type OAuthOptions,
} from "@/hooks/useFetchAccounts";
import { copyText } from "@/lib/clipboard";
import { useTranslations } from "@/lib/i18n";
import { SignInError } from "./SignInError";

const FAILED_KEY = {
  imap: "failedImap",
  limit: "failedLimit",
  other_account: "failedOtherAccount",
  failed: "failed",
} as const;

/**
 * Sign in with Microsoft with a code (no app of the admin's on this server,
 * backend fetch/oauth_device.rs): starts at once, shows the code and the
 * link to Microsoft's page, and waits while the server polls Microsoft. The
 * status line is a live region; the code takes the focus when it appears.
 * `onConnected` runs once the account is saved.
 */
export function MicrosoftDeviceSignIn({
  options,
  onConnected,
  onCancel,
}: {
  options: OAuthOptions;
  onConnected: (email: string) => void;
  onCancel: () => void;
}) {
  const t = useTranslations("settings.accounts.deviceSignIn");
  const tc = useTranslations("common");
  const start = useDeviceSignInStart();
  const cancel = useDeviceSignInCancel();
  const [attempt, setAttempt] = useState(0);
  const [started, setStarted] = useState<DeviceSignIn | null>(null);
  const [startError, setStartError] = useState<unknown>(null);
  const status = useDeviceSignInStatus(attempt, started?.state === "pending");
  const codeRef = useRef<HTMLParagraphElement>(null);
  const done = useRef(false);
  const startMutate = start.mutate;
  const optionsRef = useRef(options);

  const begin = useCallback(() => {
    setStartError(null);
    setStarted(null);
    setAttempt((n) => n + 1);
    startMutate(optionsRef.current, { onSuccess: setStarted, onError: setStartError });
  }, [startMutate]);

  // Started as soon as it is shown: the button that showed it was the click.
  useEffect(() => {
    startMutate(optionsRef.current, { onSuccess: setStarted, onError: setStartError });
  }, [startMutate]);

  // The server's answer once it has one; "none" after a start: the sign-in was lost (a restart).
  const polled = status.data;
  const current: DeviceSignIn | null = polled ? (polled.state === "none" ? { state: "expired" } : polled) : started;
  const userCode = current?.state === "pending" ? current.user_code : null;

  useEffect(() => {
    if (userCode) codeRef.current?.focus();
  }, [userCode]);

  const connectedAs = current?.state === "connected" ? current.email : null;
  useEffect(() => {
    if (connectedAs && !done.current) {
      done.current = true;
      onConnected(connectedAs);
    }
  }, [connectedAs, onConnected]);

  const stop = () => {
    if (current?.state === "pending") cancel.mutate();
    onCancel();
  };

  const copy = async () => {
    if (userCode && (await copyText(userCode))) toast.success(t("copied"));
  };

  const ended =
    current?.state === "declined"
      ? t("declined")
      : current?.state === "expired"
        ? t("expired")
        : current?.state === "failed"
          ? t(FAILED_KEY[current.reason] ?? "failed")
          : null;

  return (
    <div className="w-full space-y-3 rounded-md border border-border bg-background p-3" data-testid="ms-device-sign-in">
      {current?.state === "pending" ? (
        <>
          <p className="text-sm">{t("instructions")}</p>
          <div className="flex flex-wrap items-center gap-2">
            <p
              ref={codeRef}
              tabIndex={-1}
              aria-label={t("codeLabel", { code: current.user_code.split("").join(" ") })}
              className="min-w-0 flex-1 select-all rounded-md bg-muted px-3 py-2 text-center font-mono text-2xl tracking-widest outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
              data-testid="ms-device-code"
            >
              {current.user_code}
            </p>
            <Button type="button" variant="outline" size="sm" onClick={() => void copy()}>
              <Copy className="size-4" />
              {t("copy")}
            </Button>
          </div>
          <a
            href={current.verification_uri}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex items-center gap-1.5 text-sm text-primary underline-offset-4 hover:underline"
          >
            <ExternalLink className="size-4" />
            {t("openPage", { page: current.verification_uri.replace(/^https:\/\//, "") })}
          </a>
          <p className="text-xs text-muted-foreground">{t("note")}</p>
        </>
      ) : null}

      <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status" aria-live="polite" data-testid="ms-device-status">
        {current?.state === "pending" ? (
          <>
            <Loader2 className="size-4 animate-spin" />
            {t("waiting")}
          </>
        ) : current?.state === "connected" ? (
          t("connected", { email: current.email })
        ) : !current && !startError ? (
          <>
            <Loader2 className="size-4 animate-spin" />
            {t("starting")}
          </>
        ) : null}
      </p>

      {ended && (
        <p className="text-sm text-destructive" role="alert">
          {ended}
        </p>
      )}
      <SignInError error={startError} />

      {current?.state !== "connected" && (
        <div className="flex flex-wrap items-center gap-2">
          {(!!ended || startError != null) && (
            <Button type="button" variant="outline" size="sm" onClick={begin} disabled={start.isPending}>
              <RotateCcw className="size-4" />
              {t("startOver")}
            </Button>
          )}
          <Button type="button" variant="ghost" size="sm" onClick={stop}>
            {tc("cancel")}
          </Button>
        </div>
      )}
    </div>
  );
}
