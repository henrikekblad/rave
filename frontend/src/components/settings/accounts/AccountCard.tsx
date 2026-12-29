"use client";

import { useState } from "react";
import { Check, KeyRound, Loader2, Lock, Mail, Pencil, Send, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { DemoLocked, useDemo } from "@/components/shared/DemoLocked";
import type { PointMenuItem } from "@/components/shared/PointMenu";
import {
  useAutoconfig,
  isSignInError,
  useDeleteFetchAccount,
  useFetchAccounts,
  useSaveFetchAccount,
  useSetSend,
  type FetchAccount,
  type RemoveOptions,
  type SendResult,
} from "@/hooks/useFetchAccounts";
import { calendarOn, useDisconnectGoogle } from "@/hooks/useGoogleCalendars";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import type { Identity } from "@/types/identity";
import { SendThroughForm } from "../SendThrough";
import { fieldLabelClass, inputClass } from "../SettingsUi";
import { formatAgo } from "../format";
import { AccountColourRow } from "./AccountColour";
import { ReceiveSettings } from "./ReceiveSettings";
import { SignInForm } from "./SignInForm";
import { AddMailPanel } from "./AddMailPanel";
import { MailStatus } from "./MailStatus";
import { GoogleDriveImport } from "./GoogleDriveImport";
import { ProviderIcon } from "./ProviderIcon";
import { AddressSummary } from "./AddressSummary";
import { CardShell, PartChip, revealPart, type AccountPart, type RowTone } from "./CardShell";
import { CalendarService, ContactsService, GoogleTasksService } from "./CalendarServices";
import { ServiceRow } from "./ServiceRow";
import { accountInput, nameTaken, routedThrough, routesThrough, sendsThrough, smtpServerName, type AccountsContext, type ConnectedAccount } from "./model";

/** Mail for a calendar-only account: off until its choices are made. */
function AddMailRow({ account, ctx }: { account: ConnectedAccount; ctx: AccountsContext }) {
  const t = useTranslations("settings.accounts");
  const [open, setOpen] = useState(false);
  return (
    <ServiceRow
      icon={Mail}
      part="mail"
      title={t("mail")}
      description={t("mailAddHint")}
      testId="service-mail"
      control={<Switch aria-label={t("receive")} checked={open} onChange={() => setOpen(!open)} />}
    >
      {open && <AddMailPanel account={account} ctx={ctx} onCancel={() => setOpen(false)} />}
    </ServiceRow>
  );
}

/** The addresses that lose their route, and what that means here. */
function UnroutedList({ identities, smtpDefault, intro }: { identities: Identity[]; smtpDefault: boolean; intro: string }) {
  const t = useTranslations("settings.accounts");
  return (
    <div className="space-y-1">
      <p className="text-sm">{intro}</p>
      <ul className="list-inside list-disc text-sm" data-testid="affected-addresses">
        {identities.map((i) => (
          <li key={i.id}>{i.email}</li>
        ))}
      </ul>
      <p className={smtpDefault ? "text-xs text-muted-foreground" : "text-xs text-destructive"}>
        {smtpDefault ? t("sendOffDefault") : t("sendOffNoDefault")}
      </p>
    </div>
  );
}

/** Mail: receive and send, and the account's addresses. */
function MailService({ account, ctx }: { account: ConnectedAccount; ctx: AccountsContext }) {
  const t = useTranslations("settings.accounts");
  const td = useTranslations("demo");
  const demo = useDemo();
  const tc = useTranslations("common");
  const mail = account.mail;
  const save = useSaveFetchAccount();
  const setSend = useSetSend();
  const autoconfig = useAutoconfig();
  const [confirmOff, setConfirmOff] = useState(false);
  const routed = routedThrough(account, ctx.identities);
  const sending = routed.length > 0;

  if (!ctx.fetchEnabled) {
    // The demo's example accounts: their mail is in the demo already, nothing is fetched.
    return (
      <ServiceRow icon={Mail} part="mail" title={t("mail")} description={demo ? td("accountMail") : t("mailUnavailable")}>
        {demo && mail && (
          <div className="rounded-md border border-border bg-background px-3">
            <AccountColourRow id={mail.id} colour={mail.colour} />
          </div>
        )}
      </ServiceRow>
    );
  }

  if (!mail) {
    // A calendar-only Google account: the toggle opens the choices for mail
    // (spam, existing mail, Google sign-in or an app password).
    return <AddMailRow account={account} ctx={ctx} />;
  }

  const toggleReceive = (on: boolean) =>
    save.mutate(
      { id: mail.id, input: accountInput(mail, { enabled: on }) },
      {
        onSuccess: () => toast.success(on ? t("receiveOn") : t("receiveOff")),
        onError: (e) => toast.error(errorMessage(e)),
      },
    );

  const sendResult = (on: boolean) => (r: SendResult) => {
    if (on) {
      const updated = r.updated ?? [account.email];
      if (updated.length > 0) toast.success(t("sendOn", { email: updated.join(", ") }));
      else toast.success(t("sendNothingChanged"));
      for (const s of r.skipped ?? []) toast(t("sendSkipped", { email: s.email, via: smtpServerName(s.via) }));
    } else {
      toast.success(t("sendOff"));
      const unrouted = r.unrouted ?? [];
      if (!ctx.smtpDefault && unrouted.length > 0) toast.error(t("unroutedWarning", { emails: unrouted.join(", ") }));
    }
  };

  // A JMAP account signed in with an API token: no SMTP server takes that.
  const tokenOnly = mail.auth === "token";

  const toggleSend = (on: boolean) => {
    if (!on) {
      // Turning off removes every route through the account: say which first.
      setConfirmOff(true);
      return;
    }
    const go = (server?: { host: string; port: number; security: string }) =>
      setSend.mutate({ id: mail.id, enabled: true, ...server }, { onSuccess: sendResult(true), onError: (e) => toast.error(errorMessage(e)) });
    // The outgoing server from the lookup is only a suggestion; the server
    // keeps the login to the account's own.
    if (mail.auth === "password" && mail.username.includes("@")) {
      autoconfig.mutate(mail.username, {
        onSuccess: (r) => go(r.smtp ? { host: r.smtp.host, port: r.smtp.port, security: r.smtp.security } : undefined),
        onError: () => go(),
      });
    } else {
      go();
    }
  };

  const turnOff = () =>
    setSend.mutate(
      { id: mail.id, enabled: false },
      {
        onSuccess: (r) => {
          setConfirmOff(false);
          sendResult(false)(r);
        },
        onError: (e) => toast.error(errorMessage(e)),
      },
    );

  return (
    <>
      <ServiceRow
        icon={Mail}
        part="mail"
        title={t("receive")}
        description={mail.own_mailbox ? t("receiveOwnMailbox") : t("receiveDescription")}
        testId="service-receive"
        control={<Switch aria-label={t("receive")} checked={mail.enabled && !mail.own_mailbox} disabled={save.isPending || !!mail.own_mailbox} onChange={toggleReceive} />}
      >
        {mail.enabled && <ReceiveSettings mail={mail} ctx={ctx} />}
      </ServiceRow>
      <ServiceRow
        icon={Send}
        title={t("send")}
        description={
          !ctx.identitySmtp ? t("sendUnavailable") : tokenOnly && !sending ? t("jmap.sendToken") : t("sendDescription", { email: account.email })
        }
        testId="service-send"
        control={
          <Switch
            aria-label={t("send")}
            checked={sending}
            disabled={!ctx.identitySmtp || setSend.isPending || autoconfig.isPending || confirmOff || (tokenOnly && !sending)}
            onChange={toggleSend}
          />
        }
      >
        {confirmOff && (
          <div className="space-y-3 rounded-md border border-border bg-background p-3" role="group" aria-label={t("sendOffTitle", { name: account.name })} data-testid="send-off-confirm">
            <p className="text-sm font-medium">{t("sendOffTitle", { name: account.name })}</p>
            <UnroutedList identities={routed} smtpDefault={ctx.smtpDefault} intro={t("sendOffList")} />
            <div className="flex flex-wrap gap-2">
              <Button type="button" size="sm" variant="destructive" onClick={turnOff} disabled={setSend.isPending}>
                {setSend.isPending && <Loader2 className="size-4 animate-spin" />}
                {t("sendOffConfirm")}
              </Button>
              <Button type="button" size="sm" variant="ghost" onClick={() => setConfirmOff(false)}>
                {tc("cancel")}
              </Button>
            </div>
          </div>
        )}
      </ServiceRow>
    </>
  );
}

/**
 * Renaming an account: the name the inbox's per-account entries and the
 * account lists show, kept as typed (also the address itself). Empty names
 * it after its address. Another account's name is refused, so no two look
 * alike.
 */
function RenamePanel({ mail, onDone }: { mail: FetchAccount; onDone: () => void }) {
  const t = useTranslations("settings.accounts");
  const tc = useTranslations("common");
  const others = (useFetchAccounts({ poll: false }).data?.accounts ?? []).filter((a) => a.id !== mail.id);
  const save = useSaveFetchAccount();
  const [name, setName] = useState(mail.name);
  const [error, setError] = useState<string | null>(null);
  const id = `account-rename-${mail.id}`;

  const submit = () => {
    const trimmed = name.trim();
    if (nameTaken(trimmed, others)) {
      setError(t("nameTaken"));
      return;
    }
    if (trimmed === mail.name) {
      onDone();
      return;
    }
    setError(null);
    save.mutate(
      { id: mail.id, input: accountInput(mail, { name: trimmed }) },
      {
        onSuccess: () => {
          toast.success(t("renamed", { name: trimmed || mail.username }));
          onDone();
        },
        onError: (e) => setError(errorMessage(e)),
      },
    );
  };

  return (
    <form
      className="space-y-3 border-t border-border p-4"
      data-testid="rename-panel"
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <div>
        <label htmlFor={id} className={fieldLabelClass}>{t("accountName")}</label>
        <input
          id={id}
          value={name}
          maxLength={100}
          onChange={(e) => {
            setName(e.target.value);
            setError(null);
          }}
          className={inputClass}
          placeholder={mail.username}
          aria-describedby={`${id}-hint`}
          aria-invalid={error ? true : undefined}
          autoFocus
        />
        <p id={`${id}-hint`} className="mt-1 text-xs text-muted-foreground">{t("renameHint")}</p>
      </div>
      {error && (
        <p className="text-sm text-destructive" role="alert">
          {error}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button type="submit" disabled={save.isPending}>
          {save.isPending ? <Loader2 className="size-4 animate-spin" /> : <Check className="size-4" />}
          {tc("save")}
        </Button>
        <Button type="button" variant="ghost" onClick={onDone}>
          {tc("cancel")}
        </Button>
      </div>
    </form>
  );
}

/** Removing an account: what happens to its identity and calendar and to addresses sending through it; local mail stays. */
function RemovePanel({ account, ctx, onCancel }: { account: ConnectedAccount; ctx: AccountsContext; onCancel: () => void }) {
  const t = useTranslations("settings.accounts");
  const tc = useTranslations("common");
  const remove = useDeleteFetchAccount();
  const disconnect = useDisconnectGoogle();
  const [opts, setOpts] = useState<RemoveOptions>({ identity: "keep", calendar: "keep", tasks: "keep", contacts: "keep" });
  // Synced Google tasks and contacts leave with the calendar connection: they stay in Rave by default.
  const hasTasks = !!account.calendar?.tasks?.enabled;
  const hasContacts = !!account.calendar?.contacts?.enabled;
  const [routing, setRouting] = useState<number | null>(null);
  const mail = account.mail;
  // Addresses that send through the account and stay: they lose their route.
  const affected = routedThrough(account, ctx.identities).filter(
    (i) => !(opts.identity === "delete" && i.account_id === mail?.id && !i.is_default),
  );

  const go = () => {
    const done = {
      onSuccess: (r?: { unrouted?: string[] }) => {
        toast.success(t("removed", { name: account.name }));
        const unrouted = r?.unrouted ?? [];
        if (!ctx.smtpDefault && unrouted.length > 0) toast.error(t("unroutedWarning", { emails: unrouted.join(", ") }));
      },
      onError: (e: Error) => toast.error(errorMessage(e)),
    };
    if (mail) remove.mutate({ id: mail.id, ...opts }, done);
    else if (account.calendar)
      disconnect.mutate(
        { id: account.calendar.id, keepTasks: opts.tasks !== "remove", keepContacts: opts.contacts !== "remove" },
        { onSuccess: () => done.onSuccess(), onError: done.onError },
      );
  };

  const choice = (name: keyof RemoveOptions, value: string, label: string) => (
    <label className="flex items-center gap-2 text-sm">
      <input type="radio" name={`${name}-${account.key}`} checked={(opts[name] ?? "keep") === value} onChange={() => setOpts((o) => ({ ...o, [name]: value }))} />
      {label}
    </label>
  );

  return (
    <div className="space-y-3 border-t border-border bg-destructive/5 p-4" data-testid="remove-panel" role="group" aria-label={t("removeTitle", { name: account.name })}>
      <p className="text-sm font-medium">{t("removeTitle", { name: account.name })}</p>
      {mail && account.identities.length > 0 && (
        <fieldset className="space-y-1">
          <legend className="mb-1 text-xs font-medium text-muted-foreground">{t("removeIdentity")}</legend>
          {choice("identity", "keep", ctx.smtpDefault ? t("removeIdentityKeep") : t("removeIdentityKeepNoDefault"))}
          {choice("identity", "delete", t("removeIdentityDelete"))}
        </fieldset>
      )}
      {affected.length > 0 && (
        <div className="space-y-2" data-testid="remove-routes">
          <p className="text-sm">{t("removeRoutes", { name: account.name })}</p>
          <ul className="divide-y divide-border rounded-md border border-border bg-background">
            {affected.map((i) => (
              <li key={i.id} className="space-y-2 p-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="truncate text-sm">{i.email}</span>
                  <Button type="button" size="sm" variant="outline" onClick={() => setRouting(routing === i.id ? null : i.id)} aria-expanded={routing === i.id}>
                    {t("chooseRoute")}
                  </Button>
                </div>
                {routing === i.id && <SendThroughForm identity={i} onDone={() => setRouting(null)} excludeAccount={mail?.id} />}
              </li>
            ))}
          </ul>
          <p className={ctx.smtpDefault ? "text-xs text-muted-foreground" : "text-xs text-destructive"}>
            {ctx.smtpDefault ? t("removeRoutesDefault") : t("removeRoutesNoDefault")}
          </p>
        </div>
      )}
      {mail && account.calendar && (
        <fieldset className="space-y-1">
          <legend className="mb-1 text-xs font-medium text-muted-foreground">{t("removeCalendar")}</legend>
          {choice("calendar", "keep", t("removeCalendarKeep"))}
          {choice("calendar", "disconnect", t("removeCalendarDisconnect"))}
        </fieldset>
      )}
      {hasTasks && (!mail || opts.calendar === "disconnect") && (
        <fieldset className="space-y-1" data-testid="remove-tasks-choice">
          <legend className="mb-1 text-xs font-medium text-muted-foreground">{t("removeTasks")}</legend>
          {choice("tasks", "keep", t("removeTasksKeep"))}
          {choice("tasks", "remove", t("removeTasksRemove"))}
        </fieldset>
      )}
      {hasContacts && (!mail || opts.calendar === "disconnect") && (
        <fieldset className="space-y-1" data-testid="remove-contacts-choice">
          <legend className="mb-1 text-xs font-medium text-muted-foreground">{t("removeContacts")}</legend>
          {choice("contacts", "keep", t("removeContactsKeep"))}
          {choice("contacts", "remove", t("removeContactsRemove"))}
        </fieldset>
      )}
      <p className="text-xs text-muted-foreground">{mail ? t("removeMailStays") : t("removeCalendarOnly")}</p>
      <div className="flex flex-wrap gap-2">
        <Button type="button" variant="destructive" size="sm" onClick={go} disabled={remove.isPending || disconnect.isPending}>
          {(remove.isPending || disconnect.isPending) && <Loader2 className="size-4 animate-spin" />}
          {t("remove")}
        </Button>
        <Button type="button" variant="ghost" size="sm" onClick={onCancel}>
          {tc("cancel")}
        </Button>
      </div>
    </div>
  );
}

type PartView = { part: AccountPart; tone: "ok" | "error" | "muted"; title?: string };

/**
 * What an account brings, as chips: its mail (receiving, sending), and for
 * Google its calendar, contacts and tasks, each green when on (red for a
 * problem). A Google account also shows the parts it does not use yet, in
 * grey: each chip leads to the part's switch on the card, where it is turned
 * on or off without disconnecting the account.
 */
function accountParts(
  account: ConnectedAccount,
  ctx: AccountsContext,
  state: { failing: boolean; sending: boolean; demo: boolean },
  t: ReturnType<typeof useTranslations<"settings.accounts">>,
): PartView[] {
  const out: PartView[] = [];
  const google = account.provider === "google" && ctx.googleConfigured;
  const receiving = !!account.mail?.enabled;
  const offTitle = t("chipOff");
  if (receiving || state.sending) {
    const title = receiving && state.sending ? t("partMailBoth") : receiving ? t("chipReceiving") : t("chipSending");
    out.push({ part: "mail", tone: state.failing ? "error" : "ok", title: state.failing ? t("chipReceiveFailed") : title });
  } else if (google && !state.demo) {
    out.push({ part: "mail", tone: "muted", title: offTitle });
  }
  const cal = account.calendar;
  // Google refused the sign-in: every part that is on has stopped.
  const refused = cal?.needs_sign_in ? { tone: "error" as const, title: t("signInAgain") } : null;
  if (calendarOn(cal)) out.push({ part: "calendar", tone: "ok", ...refused });
  else if (google) out.push({ part: "calendar", tone: "muted", title: offTitle });
  if (google) {
    const c = cal?.contacts;
    out.push(c?.enabled ? { part: "contacts", tone: c.status === "error" ? "error" : "ok", ...refused } : { part: "contacts", tone: "muted", title: offTitle });
    const k = cal?.tasks;
    out.push(k?.enabled ? { part: "tasks", tone: k.status === "error" ? "error" : "ok", ...refused } : { part: "tasks", tone: "muted", title: offTitle });
  }
  return out;
}

/** An account's problem in words, or null: a failing fetch, mail left at the source. */
export function accountProblem(account: ConnectedAccount): string | null {
  const mail = account.mail;
  if (!mail?.enabled) return null;
  const failing = mail.last_error && (!mail.last_ok_at || (mail.last_error_at ?? 0) >= mail.last_ok_at);
  return failing ? (mail.last_error_code ?? mail.last_error) : null;
}

/**
 * How an account's row looks (the list sorts by it): red when only a new
 * sign-in fixes it, yellow while fetching fails for another reason or a
 * Google part reports an error (red when Google refused its sign-in), grey
 * when nothing of it is on, else green.
 */
export function accountTone(account: ConnectedAccount, ctx: AccountsContext, demo: boolean): RowTone {
  const mail = account.mail;
  if (demo && !mail?.enabled) return "ok";
  if (accountProblem(account) != null) return isSignInError(mail?.last_error_code) ? "broken" : "attention";
  const cal = account.calendar;
  // Google refused the sign-in of a part that is on: only signing in again fixes it.
  if (cal?.needs_sign_in && (cal.contacts?.enabled || cal.tasks?.enabled || calendarOn(cal))) return "broken";
  if (cal?.contacts?.enabled && cal.contacts.status === "error") return "attention";
  if (cal?.tasks?.enabled && cal.tasks.status === "error") return "attention";
  if (!mail?.enabled && !sendsThrough(account, ctx.identities) && !account.calendar) return "off";
  return "ok";
}

/** The service an account is on, for a row whose account has no name of its own. */
function serviceName(account: ConnectedAccount, t: ReturnType<typeof useTranslations<"settings.accounts">>): string {
  if (account.provider === "google") return account.mail ? "Gmail" : "Google";
  if (account.provider === "microsoft") return "Outlook";
  return t("parts.mail");
}

/**
 * One connected account as a row: its name (or the service) and address,
 * the chips for what it brings and how it is doing, Edit (or Sign in again)
 * and a ⋯ menu (Rename, Sign-in settings, Remove); opened, its fetch status,
 * addresses and parts.
 */
export function AccountCard({
  account,
  ctx,
  open,
  onToggle,
}: {
  account: ConnectedAccount;
  ctx: AccountsContext;
  open: boolean;
  onToggle: () => void;
}) {
  const t = useTranslations("settings.accounts");
  const to = useTranslations("settings.otherAccounts");
  const td = useTranslations("demo");
  const tc = useTranslations("common");
  const tchat = useTranslations("settings.chat");
  const [panel, setPanel] = useState<"remove" | "signin" | "rename" | null>(null);
  const demo = useDemo();
  const mail = account.mail;
  const failing = accountProblem(account) != null;
  const signInFailed = failing && isSignInError(mail?.last_error_code);
  const sending = sendsThrough(account, ctx.identities);
  // The demo's example accounts are never fetched, yet their mail is in the inbox: labelled, not "Off".
  const demoAccount = demo && !mail?.enabled;
  const tone = accountTone(account, ctx, demo);
  const cardId = `account-card-${account.key}`;
  const parts = accountParts(account, ctx, { failing, sending, demo: demoAccount }, t);

  const statusText = demoAccount
    ? td("demoAccount")
    : signInFailed
      ? tchat("stateSignedOut")
      : failing
        ? t("statusFetchFailed")
        : mail?.enabled
          ? mail.last_ok_at
            ? t("statusChecked", { ago: formatAgo(mail.last_ok_at).toLocaleLowerCase() })
            : to("neverFetched")
          : sending
            ? t("statusSendingOnly")
            : account.calendar
              ? tchat("stateConnected")
              : t("chipOff");

  const chips = (
    <span className="flex flex-wrap items-center gap-1.5" data-testid="account-parts">
      {parts.map((p) => (
        <PartChip key={p.part} part={p.part} label={t(`parts.${p.part}` as "parts.mail")} tone={p.tone} title={p.title} onClick={() => revealPart(cardId, p.part)} />
      ))}
    </span>
  );

  const menu: PointMenuItem[] = demo
    ? []
    : [
        ...(mail ? [{ key: "rename", label: tc("rename"), icon: <Pencil className="size-4" />, onSelect: () => setPanel("rename") }] : []),
        ...(mail ? [{ key: "signin", label: t("signInSettingsShort"), icon: <KeyRound className="size-4" />, onSelect: () => setPanel("signin") }] : []),
        { key: "remove", label: t("remove"), icon: <Trash2 className="size-4" />, destructive: true, onSelect: () => setPanel("remove") },
      ];

  const action = demo ? (
    // The demo's example accounts: shown, never changed. One lock in place
    // of the actions, which looked usable.
    <DemoLocked reason="lockedServers" note="popover">
      {(locked) => (
        <Button type="button" size="sm" variant="ghost" className="cursor-help gap-1.5 text-xs text-muted-foreground" data-testid="demo-example-account" {...locked}>
          <Lock className="size-3.5" aria-hidden />
          {td("exampleAccount")}
        </Button>
      )}
    </DemoLocked>
  ) : signInFailed && mail ? (
    <Button type="button" size="sm" onClick={() => setPanel("signin")} aria-label={tchat("signInAgainNamed", { name: account.name, network: account.email })}>
      {tchat("signInAgain")}
    </Button>
  ) : (
    <Button type="button" size="sm" variant="outline" onClick={onToggle} aria-expanded={open} aria-label={t("editAccount", { name: account.name })}>
      {tc("edit")}
    </Button>
  );

  return (
    <CardShell
      cardKey={account.key}
      label={account.name}
      open={open}
      onToggle={onToggle}
      avatar={<ProviderIcon provider={account.provider} />}
      name={account.name !== account.email ? account.name : serviceName(account, t)}
      identity={account.email}
      chips={chips}
      status={{ tone, text: statusText }}
      action={action}
      menu={menu}
      menuLabel={t("rowMenu", { name: account.name })}
      panel={
        <>
          {panel === "rename" && mail && <RenamePanel mail={mail} onDone={() => setPanel(null)} />}
          {panel === "signin" && mail && (
            <div className="border-t border-border p-4">
              <SignInForm account={mail} ctx={ctx} onDone={() => setPanel(null)} />
            </div>
          )}
          {panel === "remove" && <RemovePanel account={account} ctx={ctx} onCancel={() => setPanel(null)} />}
        </>
      }
    >
      <div className="divide-y divide-border border-t border-border">
        <div className="space-y-1 px-4 py-3">
          {demoAccount && (
            <p className="text-xs text-muted-foreground" data-testid="demo-account-hint">
              {td("demoAccountHint")}
            </p>
          )}
          {failing && <p className="line-clamp-3 text-xs text-destructive" data-testid="summary-error">{mail!.last_error}</p>}
          {mail?.enabled && <MailStatus mail={mail} />}
          <p className="text-xs text-muted-foreground">
            <AddressSummary identities={account.identities} ownRoute={(r) => mail != null && routesThrough(r, mail.id)} />
          </p>
        </div>
        <MailService account={account} ctx={ctx} />
        <CalendarService account={account} ctx={ctx} />
        <GoogleTasksService account={account} ctx={ctx} />
        <ContactsService account={account} ctx={ctx} />
        <GoogleDriveImport account={account} ctx={ctx} />
      </div>
    </CardShell>
  );
}
