"use client";

import { useState } from "react";
import { Check, Loader2, Send } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { useSaveIdentitySmtp, useTestIdentitySmtp } from "@/hooks/useIdentities";
import { useAutoconfig, useFetchAccounts } from "@/hooks/useFetchAccounts";
import { useServerCapability } from "@/hooks/usePgp";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import type { Identity, IdentitySmtpInput, IdentitySmtpMode } from "@/types/identity";
import { fieldLabelClass, inputClass, selectClass } from "./SettingsUi";
import { withAddress } from "./accounts/model";

/** "jmap": a JMAP account's own server sends (EmailSubmission), no SMTP. */
type Security = "tls" | "starttls" | "jmap";
const PORT: Record<Security, number> = { tls: 465, starttls: 587, jmap: 443 };

/** Settings → Identities → Send through: the server mail from this identity goes out through. */
export function SendThroughForm({
  identity,
  onDone,
  excludeAccount,
  initialMode,
}: {
  identity: Identity;
  onDone: () => void;
  excludeAccount?: number;
  /** The route to start at when the address has none of its own (another server, from + Add). */
  initialMode?: IdentitySmtpMode;
}) {
  const t = useTranslations("settings.identities");
  const tc = useTranslations("common");
  const fetchEnabled = useServerCapability("fetch_accounts", false);
  // Without a default outgoing server here, "this server" is no choice.
  const smtpDefault = useServerCapability("smtp_default", true);
  const { data: fetchData } = useFetchAccounts({ enabled: fetchEnabled });
  // Not the account being removed (choosing another route before removing it).
  const accounts = (fetchEnabled ? (fetchData?.accounts ?? []) : []).filter((a) => a.id !== excludeAccount);
  // The route it has now; not the one through the account being removed.
  const s = identity.smtp && !(identity.smtp.mode === "account" && identity.smtp.account_id === excludeAccount) ? identity.smtp : null;
  const [mode, setMode] = useState<IdentitySmtpMode>(s?.mode ?? initialMode ?? (smtpDefault ? "default" : accounts.length > 0 ? "account" : "custom"));
  const [accountId, setAccountId] = useState<number | null>(s?.account_id ?? null);
  const [host, setHost] = useState(s?.host ?? "");
  const [port, setPort] = useState(String(s?.port ?? 587));
  const [security, setSecurity] = useState<Security>(s?.security ?? "starttls");
  const [username, setUsername] = useState(s?.mode === "custom" ? s.username : "");
  const [password, setPassword] = useState("");
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);
  const save = useSaveIdentitySmtp();
  const test = useTestIdentitySmtp();
  const autoconfig = useAutoconfig();
  const chosen = mode === "account" ? accounts.find((a) => a.id === accountId) : undefined;
  // A JMAP account sends through its own server; with an API token, only there.
  const jmapAccount = chosen?.protocol === "jmap";
  const tokenOnly = jmapAccount && chosen?.auth === "token";
  const viaJmap = jmapAccount && security === "jmap";

  const input = (): IdentitySmtpInput =>
    mode === "default"
      ? { mode }
      : {
          mode,
          account_id: mode === "account" ? accountId : null,
          host: host.trim(),
          port: parseInt(port, 10) || PORT[security],
          security,
          username: mode === "custom" ? username.trim() : undefined,
          password: mode === "custom" && password ? password : undefined,
        };

  // Picking an account fills in its outgoing server when it can be found.
  const pickAccount = (id: number) => {
    setAccountId(id);
    setResult(null);
    const account = accounts.find((a) => a.id === id);
    if (account?.protocol === "jmap") {
      setSecurity("jmap");
      setHost(account.host);
      setPort(String(PORT.jmap));
      return;
    }
    if (security === "jmap") {
      setSecurity("starttls");
      setPort(String(PORT.starttls));
    }
    if (!account || !account.username.includes("@")) return;
    autoconfig.mutate(account.username, {
      onSuccess: (r) => {
        if (!r.smtp) return;
        setHost(r.smtp.host);
        setPort(String(r.smtp.port));
        setSecurity(r.smtp.security === "starttls" ? "starttls" : "tls");
      },
    });
  };

  const runTest = (send: boolean) => {
    setResult(null);
    test.mutate(
      { ...input(), identity_id: identity.id, send },
      {
        onSuccess: (r) => setResult({ ok: true, text: r.sent_to ? t("testSent", { to: r.sent_to }) : t("testLoggedIn") }),
        onError: (e) => setResult({ ok: false, text: errorMessage(e) }),
      },
    );
  };

  const submit = () =>
    save.mutate(
      { id: identity.id, input: input() },
      {
        onSuccess: () => {
          toast.success(t("sendThroughSaved"));
          onDone();
        },
        onError: (e) => setResult({ ok: false, text: errorMessage(e) }),
      },
    );

  const ready =
    mode === "default" ||
    (mode === "account"
      ? accountId != null && (viaJmap || (!!host.trim() && security !== "jmap"))
      : host.trim() && username.trim() && (password || s?.has_password));

  return (
    <div className="space-y-3 rounded-lg border border-border bg-accent/30 p-4" data-testid="send-through">
      <div>
        <label htmlFor={`send-mode-${identity.id}`} className={fieldLabelClass}>
          {t("sendThrough")}
        </label>
        <select
          id={`send-mode-${identity.id}`}
          value={mode}
          onChange={(e) => {
            setMode(e.target.value as IdentitySmtpMode);
            setResult(null);
          }}
          className={`${selectClass} w-full py-2`}
        >
          {(smtpDefault || mode === "default") && <option value="default">{t("modeDefault")}</option>}
          {accounts.length > 0 && <option value="account">{t("modeAccount")}</option>}
          <option value="custom">{t("modeCustom")}</option>
        </select>
      </div>

      {mode === "account" && (
        <div>
          <label htmlFor={`send-account-${identity.id}`} className={fieldLabelClass}>
            {t("account")}
          </label>
          <select
            id={`send-account-${identity.id}`}
            value={accountId ?? ""}
            onChange={(e) => pickAccount(Number(e.target.value))}
            className={`${selectClass} w-full py-2`}
          >
            <option value="" disabled>
              {t("chooseAccount")}
            </option>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {withAddress(a.name, a.username)}
              </option>
            ))}
          </select>
          <p className="mt-1 text-xs text-muted-foreground">{t("accountHint")}</p>
        </div>
      )}

      {jmapAccount && (
        <div>
          <label htmlFor={`smtp-via-${identity.id}`} className={fieldLabelClass}>{t("viaLabel")}</label>
          <select
            id={`smtp-via-${identity.id}`}
            value={security === "jmap" ? "jmap" : "smtp"}
            onChange={(e) => {
              const v: Security = e.target.value === "jmap" ? "jmap" : "starttls";
              setSecurity(v);
              setPort(String(PORT[v]));
              if (v !== "jmap") setHost("");
              setResult(null);
            }}
            className={`${selectClass} w-full py-2`}
          >
            <option value="jmap">{t("viaJmap")}</option>
            {!tokenOnly && <option value="smtp">{t("viaSmtp")}</option>}
          </select>
          <p className="mt-1 text-xs text-muted-foreground">{tokenOnly ? t("viaJmapTokenHint") : t("viaJmapHint")}</p>
        </div>
      )}

      {mode !== "default" && !viaJmap && (
        <div className="grid gap-3 sm:grid-cols-2">
          <div>
            <label htmlFor={`smtp-host-${identity.id}`} className={fieldLabelClass}>{t("smtpHost")}</label>
            <input id={`smtp-host-${identity.id}`} value={host} onChange={(e) => setHost(e.target.value)} className={inputClass} placeholder="smtp.example.com" />
          </div>
          <div className="flex gap-2">
            <div className="w-24">
              <label htmlFor={`smtp-port-${identity.id}`} className={fieldLabelClass}>{t("smtpPort")}</label>
              <input id={`smtp-port-${identity.id}`} inputMode="numeric" value={port} onChange={(e) => setPort(e.target.value.replace(/\D/g, ""))} className={inputClass} />
            </div>
            <div className="min-w-0 flex-1">
              <label htmlFor={`smtp-security-${identity.id}`} className={fieldLabelClass}>{t("smtpSecurity")}</label>
              <select
                id={`smtp-security-${identity.id}`}
                value={security === "jmap" ? "starttls" : security}
                onChange={(e) => {
                  const v = e.target.value as Security;
                  setSecurity(v);
                  setPort(String(PORT[v]));
                  setResult(null);
                }}
                className={`${selectClass} w-full py-2`}
              >
                <option value="starttls">{t("securityStarttls")}</option>
                <option value="tls">{t("securityTls")}</option>
              </select>
            </div>
          </div>
          {mode === "custom" && (
            <>
              <div>
                <label htmlFor={`smtp-user-${identity.id}`} className={fieldLabelClass}>{t("smtpUsername")}</label>
                <input id={`smtp-user-${identity.id}`} autoComplete="off" value={username} onChange={(e) => setUsername(e.target.value)} className={inputClass} />
              </div>
              <div>
                <label htmlFor={`smtp-pass-${identity.id}`} className={fieldLabelClass}>{t("smtpPassword")}</label>
                <input
                  id={`smtp-pass-${identity.id}`}
                  type="password"
                  autoComplete="new-password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  className={inputClass}
                  placeholder={s?.has_password ? t("passwordKeep") : undefined}
                />
              </div>
            </>
          )}
        </div>
      )}
      <p className="text-xs text-muted-foreground">{mode === "default" ? t("defaultHint") : t("sentCopyHint")}</p>

      {result && (
        <p className={result.ok ? "text-sm text-green-700 dark:text-green-400" : "text-sm text-destructive"} role={result.ok ? "status" : "alert"}>
          {result.text}
        </p>
      )}

      <div className="flex flex-wrap items-center gap-2">
        {mode !== "default" && (
          <>
            <Button type="button" variant="outline" size="sm" onClick={() => runTest(false)} disabled={!ready || test.isPending}>
              {test.isPending && <Loader2 className="size-4 animate-spin" />}
              {t("testLogin")}
            </Button>
            <Button type="button" variant="outline" size="sm" onClick={() => runTest(true)} disabled={!ready || test.isPending}>
              <Send className="size-4" />
              {t("sendTest")}
            </Button>
          </>
        )}
        <Button type="button" size="sm" onClick={submit} disabled={!ready || save.isPending}>
          {save.isPending ? <Loader2 className="size-4 animate-spin" /> : <Check className="size-4" />}
          {tc("save")}
        </Button>
        <Button type="button" variant="ghost" size="sm" onClick={onDone}>
          {tc("cancel")}
        </Button>
      </div>
    </div>
  );
}
