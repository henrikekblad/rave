"use client";

import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Copy, ExternalLink, Loader2, RotateCcw } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  DEVICE_SIGN_IN_PATH,
  useAccountsApi,
  useDeviceSignInStart,
  useDeviceSignInStatus,
  type DeviceSignIn,
  type OAuthOptions,
} from "@/hooks/useFetchAccounts";
import { ApiRequestError } from "@/lib/apiErrors";
import { copyText } from "@/lib/clipboard";
import { useTranslations } from "@/lib/i18n";
import { SignInError } from "./SignInError";

/** What an administrator does when Microsoft refuses Rave's app: their own app. */
const OWN_APP_DOCS_URL = "https://rave.sensnology.se/docs/other-accounts#microsoft-without-your-own-app-sign-in-with-a-code";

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
  const api = useAccountsApi();
  const start = useDeviceSignInStart();
  const [attempt, setAttempt] = useState(0);
  const [started, setStarted] = useState<DeviceSignIn | null>(null);
  const [startError, setStartError] = useState<unknown>(null);
  const status = useDeviceSignInStatus(attempt, started?.state === "pending");
  const codeRef = useRef<HTMLParagraphElement>(null);
  const done = useRef(false);
  const startAsync = start.mutateAsync;
  const optionsRef = useRef(options);
  // For the way out: whether a code is pending at the server, and the API to end it with.
  const pending = useRef(false);
  const gone = useRef(false);
  const apiRef = useRef(api);
  useEffect(() => {
    apiRef.current = api;
  });

  /** End the server's sign-in: the user gave up here, so no account may be added afterwards. */
  const cancelAtServer = useCallback(() => {
    pending.current = false;
    void apiRef.current.del(DEVICE_SIGN_IN_PATH).catch(() => undefined);
  }, []);

  const run = useCallback(() => {
    startAsync(optionsRef.current).then(
      (s) => {
        // Closed while it was starting: end the code it got.
        if (gone.current) {
          if (s.state === "pending") cancelAtServer();
          return;
        }
        pending.current = s.state === "pending";
        setStarted(s);
      },
      (e: unknown) => {
        if (!gone.current) setStartError(e);
      },
    );
  }, [startAsync, cancelAtServer]);

  const begin = () => {
    setStartError(null);
    setStarted(null);
    setAttempt((n) => n + 1);
    run();
  };

  // Started as soon as it is shown (the button that showed it was the click);
  // closed (the form cancelled, the page left) while a code is pending: ended
  // at the server too. A reload ends nothing: the code can still be used and
  // the account appears, but the panel is gone.
  useEffect(() => {
    gone.current = false;
    run();
    return () => {
      gone.current = true;
      if (pending.current) cancelAtServer();
    };
  }, [run, cancelAtServer]);

  const polled = status.data;
  const current: DeviceSignIn | null = polled ?? started;
  const userCode = current?.state === "pending" ? current.user_code : null;

  useEffect(() => {
    pending.current = current?.state === "pending";
  });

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
    if (current?.state === "pending") cancelAtServer();
    onCancel();
  };

  const copy = async () => {
    if (userCode && (await copyText(userCode))) toast.success(t("copied"));
  };

  const ownApp = (chunks: ReactNode) => (
    <a href={OWN_APP_DOCS_URL} target="_blank" rel="noopener noreferrer" className="underline">
      {chunks}
    </a>
  );
  const refusedAtStart = startError instanceof ApiRequestError && startError.code === "FETCH_OAUTH_REFUSED";
  const ended: ReactNode =
    current?.state === "declined"
      ? t("declined")
      : current?.state === "expired"
        ? t("expired")
        : // The server no longer knows it (Rave restarted).
          current?.state === "none"
          ? t("lost")
          : current?.state === "failed"
            ? current.reason === "refused"
              ? t.rich("failedRefused", { link: ownApp })
              : t(FAILED_KEY[current.reason] ?? "failed")
            : refusedAtStart
              ? t.rich("refused", { error: startError.detail ?? "", link: ownApp })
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

      {ended != null && (
        <p className="text-sm text-destructive" role="alert">
          {ended}
        </p>
      )}
      {!refusedAtStart && <SignInError error={startError} />}

      {current?.state !== "connected" && (
        <div className="flex flex-wrap items-center gap-2">
          {(ended != null || startError != null) && (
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
