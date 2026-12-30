"use client";

import { useState } from "react";
import { ArrowRight, Check, Loader2 } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { useAutoconfig, useFetchAccounts, useOAuthStart, useSaveFetchAccount, type AutoconfigResult, type OAuthOptions } from "@/hooks/useFetchAccounts";
import { useConnectGoogle } from "@/hooks/useGoogleCalendars";
import { useFilesEnabled } from "@/hooks/useFiles";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { CheckRow, fieldLabelClass, inputClass } from "../SettingsUi";
import { DeliverFolderPicker } from "./DeliverFolder";
import { ExistingMailChoice, type ExistingMail } from "./ExistingMailChoice";
import { ProviderIcon } from "./ProviderIcon";
import { JmapFields, type JmapState } from "./JmapFields";
import { MicrosoftDeviceSignIn } from "./MicrosoftDeviceSignIn";
import { SignInError } from "./SignInError";
import { DEFAULT_PORT, PROVIDER_NAME, ServerFields, type ServerState } from "./SignInForm";
import { googlePasswordRefused, nameTaken, type AccountsContext, type Provider } from "./model";

const FOUND_VIA = {
  ispdb: "foundViaIspdb",
  autoconfig: "foundViaAutoconfig",
  srv: "foundViaSrv",
  provider: "foundViaProvider",
} as const;

const APP_PASSWORD_HINT = {
  google: "hintAppPasswordGoogle",
  icloud: "hintAppPasswordIcloud",
  yahoo: "hintAppPasswordYahoo",
} as const;

/** How an admin sets up Sign in with Google / Microsoft. */
const OAUTH_DOCS_URL = "https://rave.sensnology.se/docs/other-accounts#sign-in-with-google--microsoft-oauth-20";

const SUGGESTED_NAME: Record<string, string> = { google: "Gmail", microsoft: "Outlook", icloud: "iCloud", yahoo: "Yahoo" };

/**
 * A name for the account from its address: the provider, else the domain's
 * first part; the address itself when another account already goes by that
 * (a second Gmail account), so no two look alike.
 */
export function suggestedName(email: string, provider: string | null, others: readonly { name: string; username: string }[] = []): string {
  const domain = email.split("@")[1] ?? "";
  const first = domain.split(".")[0] ?? "";
  const name = provider && SUGGESTED_NAME[provider] ? SUGGESTED_NAME[provider] : first ? first.charAt(0).toUpperCase() + first.slice(1) : email;
  return nameTaken(name, others) ? email : name;
}

/**
 * Add account: the address first (autoconfig fills in the servers), then the
 * services and one sign-in (a password, or Sign in with Google / Microsoft).
 * The account's sender identity is made from the address.
 */
export function AddAccountForm({
  ctx,
  onDone,
  mail = true,
  jmap = false,
}: {
  ctx: AccountsContext;
  onDone: () => void;
  /** False: added for its calendar & contacts, mail unticked to start. */
  mail?: boolean;
  /** An account on a JMAP server (Fastmail, Stalwart): its server and an API token or password, no lookup. */
  jmap?: boolean;
}) {
  const t = useTranslations("settings.accounts");
  const to = useTranslations("settings.otherAccounts");
  const tc = useTranslations("common");
  const ti = useTranslations("settings.accounts.import");
  const [step, setStep] = useState<"email" | "details">("email");
  const [email, setEmail] = useState("");
  const [found, setFound] = useState<AutoconfigResult | null>(null);
  const [name, setName] = useState("");
  const [senderName, setSenderName] = useState("");
  const [receive, setReceive] = useState(ctx.fetchEnabled && mail);
  // Not for a JMAP account: its token is no SMTP password, and its address gets an outgoing server of its own.
  const [send, setSend] = useState(ctx.identitySmtp && ctx.fetchEnabled && mail);
  // Google: what else the account is used for, asked of Google with the one sign-in.
  const [calendar, setCalendar] = useState(true);
  const [contacts, setContacts] = useState(false);
  const [tasks, setTasks] = useState(false);
  const [drive, setDrive] = useState(false);
  const filesOn = useFilesEnabled();
  const [deliverFolder, setDeliverFolder] = useState<string | null>(null);
  const [fetchSpam, setFetchSpam] = useState(false);
  const [applyFilters, setApplyFilters] = useState(true);
  const [existing, setExisting] = useState<ExistingMail>("new");
  const [backfillDays, setBackfillDays] = useState("7");
  const [usePassword, setUsePassword] = useState(false);
  const [server, setServer] = useState<ServerState>({ host: "", port: "993", security: "tls", username: "", password: "" });
  const [jmapLogin, setJmapLogin] = useState<JmapState>({ url: "", auth: "token", username: "", password: "" });
  const [error, setError] = useState<unknown>(null);
  const [googleRefused, setGoogleRefused] = useState(false);
  // Sign in with Microsoft with a code: the options it was started with, while it is shown.
  const [deviceSignIn, setDeviceSignIn] = useState<OAuthOptions | null>(null);
  const autoconfig = useAutoconfig();
  const save = useSaveFetchAccount();
  const oauthStart = useOAuthStart();
  const connectGoogle = useConnectGoogle();
  const others = useFetchAccounts({ enabled: ctx.fetchEnabled, poll: false }).data?.accounts ?? [];

  const provider = found?.provider ?? null;
  const oauthProvider = provider && ctx.oauth.includes(provider) ? provider : null;
  const withCode = !!oauthProvider && !!ctx.oauthDevice?.includes(oauthProvider);
  const iconProvider: Provider = provider === "google" || provider === "microsoft" ? provider : "generic";
  const calendarOffered = provider === "google" && ctx.googleConfigured;
  const google = calendarOffered ? { calendar, contacts, tasks, drive: drive && filesOn } : { calendar: false, contacts: false, tasks: false, drive: false };
  const googleWanted = google.calendar || google.contacts || google.tasks || google.drive;
  // Why Calendar or Contacts cannot be ticked here: switched on on the card
  // afterwards (Google contacts, Outlook's calendar), from a calendar &
  // contacts account (CalDAV/CardDAV), or not at all.
  const calendarHint =
    provider === "google"
      ? t("notOffered")
      : provider === "microsoft"
        ? ctx.oauth.includes("microsoft")
          ? t("onCardAfter")
          : t("notOffered")
        : t("viaCalDav");
  const contactsHint =
    provider === "google" ? (ctx.googleConfigured ? t("onCardAfter") : t("notOffered")) : provider === "microsoft" ? t("notSynced") : t("viaCalDav");
  const mailWanted = ctx.fetchEnabled && (receive || send);
  const viaOauth = !!oauthProvider && !usePassword;
  const days = Math.max(1, Math.min(365, parseInt(backfillDays, 10) || 7));
  // Outlook.com without Sign in with Microsoft on this server: the admin has to set it up.
  const hintKey =
    found?.hint === "oauth"
      ? oauthProvider
        ? "hintOauth"
        : "hintOauthNotSetUp"
      : found?.hint === "app_password" && provider && provider !== "microsoft"
        ? APP_PASSWORD_HINT[provider]
        : null;

  const lookUp = () => {
    const address = email.trim();
    if (!address.includes("@")) return;
    setError(null);
    if (jmap) {
      // No lookup: the server is typed (its domain to start with), found through /.well-known/jmap when added.
      setFound({ server: null, provider: null, hint: null });
      setName(suggestedName(address, null, others));
      setJmapLogin((old) => ({ ...old, username: address, url: old.url || (address.split("@")[1] ?? "") }));
      setStep("details");
      return;
    }
    autoconfig.mutate(address, {
      onSuccess: (r) => {
        setFound(r);
        setName(suggestedName(address, r.provider, others));
        const s = r.server;
        setServer((old) => ({
          ...old,
          username: s?.username ?? address,
          ...(s ? { host: s.host, port: String(s.port), security: s.security } : {}),
        }));
        setStep("details");
      },
      onError: () => {
        // No lookup (or no answer): enter the server by hand.
        setFound({ server: null, provider: null, hint: null });
        setName(suggestedName(address, null, others));
        setServer((old) => ({ ...old, username: address }));
        setStep("details");
      },
    });
  };

  const options = () => ({
    name: name.trim() || email.trim(),
    fetch_spam: fetchSpam,
    apply_filters: applyFilters,
    cleanup_days: null,
    backfill_days: receive && existing === "days" ? days : null,
    import_whole: receive && provider === "google" && existing === "all",
    receive,
    deliver_folder: deliverFolder,
    send: send && ctx.identitySmtp,
    sender_name: senderName.trim(),
  });

  /** The name is free (no other account goes by it); else says so. */
  const nameFree = () => {
    if (!mailWanted || !nameTaken(name, others)) return true;
    setError(t("nameTaken"));
    return false;
  };

  const addWithPassword = () => {
    setError(null);
    setGoogleRefused(false);
    if (!nameFree()) return;
    const login = jmap
      ? {
          protocol: "jmap" as const,
          jmap_url: jmapLogin.url.trim(),
          auth: jmapLogin.auth,
          host: "",
          port: 0,
          security: "tls" as const,
          username: jmapLogin.username.trim(),
          password: jmapLogin.password,
        }
      : {
          host: server.host.trim(),
          port: parseInt(server.port, 10) || DEFAULT_PORT[server.security],
          security: server.security,
          username: server.username.trim(),
          password: server.password,
        };
    save.mutate(
      {
        input: { ...options(), enabled: receive, ...login },
      },
      {
        onSuccess: (created) => {
          toast.success(!receive ? t("addedNoFetch") : existing === "all" ? ti("addedOffered") : to("added"));
          // The server took only the part before @ as the username.
          const typed = server.username.trim();
          if (typed.includes("@") && created.username === typed.split("@")[0]) toast.success(t("signInError.signedInAs", { username: created.username }));
          if (created.send_error) toast.error(t("sendNotOn", { reason: created.send_error.message }));
          // The calendar needs Google's own sign-in: that comes next.
          if (googleWanted) connectGoogle.mutate({ hint: email.trim(), ...google }, { onError: (e) => toast.error(errorMessage(e)) });
          onDone();
        },
        onError: (e) => {
          setError(e);
          setGoogleRefused(googlePasswordRefused(e, server.host));
        },
      },
    );
  };

  const signIn = () => {
    setError(null);
    setGoogleRefused(false);
    if (!mailWanted && googleWanted) {
      // No mail: Google's connection on its own, for the parts picked.
      connectGoogle.mutate({ hint: email.trim(), ...google }, { onError: (e) => setError(e) });
      return;
    }
    if (!nameFree()) return;
    const signInOptions = { ...options(), ...google, login_hint: email.trim() };
    if (withCode) {
      setDeviceSignIn(signInOptions);
      return;
    }
    oauthStart.mutate({ provider: oauthProvider!, options: signInOptions }, { onError: (e) => setError(e) });
  };

  const deviceConnected = () => {
    toast.success(!receive ? t("addedNoFetch") : to("added"));
    onDone();
  };

  const busy = save.isPending || oauthStart.isPending || connectGoogle.isPending;
  const nothing = !mailWanted && !googleWanted;
  const passwordReady = jmap
    ? jmapLogin.url.trim() && jmapLogin.username.trim() && jmapLogin.password
    : server.host.trim() && server.username.trim() && server.password;

  if (step === "email") {
    return (
      <div className="space-y-3 rounded-xl border border-border bg-accent/30 p-4" data-testid="add-account">
        <label htmlFor="add-account-email" className={fieldLabelClass}>
          {to("email")}
        </label>
        <div className="flex flex-wrap gap-2">
          <input
            id="add-account-email"
            type="email"
            autoComplete="off"
            autoFocus
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && lookUp()}
            className={`${inputClass} min-w-0 flex-1 basis-56`}
            placeholder={to("emailPlaceholder")}
          />
          <Button type="button" onClick={lookUp} disabled={autoconfig.isPending || !email.includes("@")}>
            {autoconfig.isPending ? <Loader2 className="size-4 animate-spin" /> : <ArrowRight className="size-4" />}
            {t("continue")}
          </Button>
          <Button type="button" variant="ghost" onClick={onDone}>
            {tc("cancel")}
          </Button>
        </div>
        <p className="text-xs text-muted-foreground">{t("addHint")}</p>
      </div>
    );
  }

  return (
    <div className="space-y-5 rounded-xl border border-border bg-accent/30 p-4" data-testid="add-account">
      <div className="flex items-center gap-3">
        <ProviderIcon provider={iconProvider} />
        <div className="min-w-0 flex-1">
          <div className="truncate text-sm font-semibold">{email.trim()}</div>
          <p className="text-xs text-muted-foreground">{jmap ? t("jmap.protocol") : found?.server ? to(FOUND_VIA[found.server.source]) : to("notFound")}</p>
        </div>
        <Button type="button" variant="ghost" size="sm" onClick={() => setStep("email")}>
          {t("change")}
        </Button>
      </div>

      <div className="grid gap-4 sm:grid-cols-2">
        <div>
          <label htmlFor="add-account-name" className={fieldLabelClass}>{t("accountName")}</label>
          <input id="add-account-name" value={name} onChange={(e) => setName(e.target.value)} className={inputClass} placeholder={to("namePlaceholder")} />
        </div>
        <div>
          <label htmlFor="add-account-sender" className={fieldLabelClass}>{t("senderName")}</label>
          <input id="add-account-sender" value={senderName} onChange={(e) => setSenderName(e.target.value)} className={inputClass} placeholder={t("senderNamePlaceholder")} />
        </div>
      </div>

      <fieldset className="space-y-2">
        <legend className={fieldLabelClass}>{t("services")}</legend>
        <div className="divide-y divide-border rounded-md border border-border bg-background px-3">
          <CheckRow checked={receive} disabled={!ctx.fetchEnabled} onChange={() => setReceive(!receive)} hint={!ctx.fetchEnabled ? t("notOffered") : undefined}>
            {t("serviceReceive")}
          </CheckRow>
          {receive && (
            <div className="space-y-1 pb-2 pl-7">
              <div className="flex flex-wrap items-center justify-between gap-2 py-1">
                <label htmlFor="add-account-folder" className="text-sm">{t("deliverTo")}</label>
                <DeliverFolderPicker id="add-account-folder" value={deliverFolder} onChange={setDeliverFolder} />
              </div>
              <p className="text-xs text-muted-foreground">{ctx.lmtp && applyFilters ? t("deliverySieve") : deliverFolder ? t("deliveryFolder") : ctx.lmtp ? to("deliveryLmtp") : to("deliveryAppend")}</p>
              <CheckRow checked={fetchSpam} onChange={() => setFetchSpam(!fetchSpam)}>{to("fetchSpam")}</CheckRow>
              <CheckRow checked={ctx.lmtp && applyFilters} disabled={!ctx.lmtp} onChange={() => setApplyFilters(!applyFilters)}>{to("applyFilters")}</CheckRow>
              <ExistingMailChoice
                idPrefix="add-account"
                value={existing}
                onChange={setExisting}
                days={backfillDays}
                onDays={setBackfillDays}
              />
            </div>
          )}
          <CheckRow checked={send} disabled={!ctx.identitySmtp || !ctx.fetchEnabled} onChange={() => setSend(!send)} hint={!ctx.identitySmtp ? t("notOffered") : undefined}>
            {t("serviceSend", { email: email.trim() })}
          </CheckRow>
          {calendarOffered ? (
            <>
              <CheckRow checked={calendar} onChange={() => setCalendar(!calendar)}>
                {t("serviceCalendar")}
              </CheckRow>
              <CheckRow checked={contacts} onChange={() => setContacts(!contacts)} hint={t("serviceContactsGoogle")}>
                {t("serviceContacts")}
              </CheckRow>
              <CheckRow checked={tasks} onChange={() => setTasks(!tasks)} hint={t("serviceTasksGoogle")}>
                {t("serviceTasks")}
              </CheckRow>
              {filesOn && (
                <CheckRow checked={drive} onChange={() => setDrive(!drive)} hint={t("serviceDriveGoogle")}>
                  {t("serviceDrive")}
                </CheckRow>
              )}
            </>
          ) : (
            <>
              <CheckRow checked={false} disabled onChange={() => undefined} hint={calendarHint}>
                {t("serviceCalendar")}
              </CheckRow>
              <CheckRow checked={false} disabled onChange={() => undefined} hint={contactsHint}>
                {t("serviceContacts")}
              </CheckRow>
            </>
          )}
        </div>
        {calendarOffered && <p className="text-xs text-muted-foreground" data-testid="google-parts-note">{t("googlePartsNote")}</p>}
        <p className="text-xs text-muted-foreground">{t("identityMade", { email: email.trim() })}</p>
      </fieldset>

      <div className="space-y-3">
        <div className={fieldLabelClass}>{t("signIn")}</div>
        {hintKey && !viaOauth && !googleRefused && (
          <p className="text-xs text-amber-700 dark:text-amber-400">
            {hintKey === "hintOauthNotSetUp"
              ? to.rich(hintKey, {
                  link: (chunks) => (
                    <a href={OAUTH_DOCS_URL} target="_blank" rel="noopener noreferrer" className="underline">
                      {chunks}
                    </a>
                  ),
                })
              : to(hintKey)}
          </p>
        )}
        {viaOauth && deviceSignIn ? (
          <MicrosoftDeviceSignIn options={deviceSignIn} onConnected={deviceConnected} onCancel={() => setDeviceSignIn(null)} />
        ) : viaOauth ? (
          <div className="flex flex-wrap items-center gap-3">
            <Button type="button" onClick={signIn} disabled={busy || nothing}>
              {busy ? <Loader2 className="size-4 animate-spin" /> : <ProviderIcon provider={iconProvider} className="size-5 border-0 bg-transparent" />}
              {to("signInWith", { provider: PROVIDER_NAME[oauthProvider!] ?? oauthProvider! })}
            </Button>
            {mailWanted && (
              <button type="button" className="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground" onClick={() => setUsePassword(true)}>
                {t("usePassword")}
              </button>
            )}
            <p className="w-full text-xs text-muted-foreground">{googleWanted && mailWanted ? t("oneSignIn") : withCode ? t("deviceSignIn.hint") : to("signInHint")}</p>
          </div>
        ) : jmap ? (
          <JmapFields idPrefix="add-account" value={jmapLogin} onChange={(p) => setJmapLogin((s) => ({ ...s, ...p }))} />
        ) : (
          <>
            <ServerFields idPrefix="add-account" value={server} onChange={(p) => setServer((s) => ({ ...s, ...p }))} allowPlain={ctx.allowPlain} />
            {oauthProvider && (
              <button type="button" className="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground" onClick={() => setUsePassword(false)}>
                {to("signInWith", { provider: PROVIDER_NAME[oauthProvider] ?? oauthProvider })}
              </button>
            )}
          </>
        )}
      </div>

      <SignInError error={error} />
      {!!error && googleRefused && <p className="text-xs text-amber-700 dark:text-amber-400">{to("hintAppPasswordGoogle")}</p>}

      <div className="flex flex-wrap items-center gap-2">
        {!viaOauth && (
          <Button type="button" onClick={addWithPassword} disabled={busy || !passwordReady || !mailWanted}>
            {save.isPending ? <Loader2 className="size-4 animate-spin" /> : <Check className="size-4" />}
            {t("addAccount")}
          </Button>
        )}
        <Button type="button" variant="ghost" onClick={onDone}>
          {tc("cancel")}
        </Button>
      </div>
      {!viaOauth && <p className="text-xs text-muted-foreground">{to("onlyNew")}</p>}
    </div>
  );
}
