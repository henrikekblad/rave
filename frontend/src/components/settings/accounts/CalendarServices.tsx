"use client";

import { useState, type ReactNode } from "react";
import { CalendarDays, CalendarPlus, Contact, ListTodo, Loader2, RefreshCw, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { DemoLocked, LOCKED_CLASS, useDemo } from "@/components/shared/DemoLocked";
import { confirmDialog } from "@/components/shared/ConfirmDialog";
import { DetachChoice } from "@/components/tasks/DetachChoice";
import { EVENT_COLORS, getEventColorClasses } from "@/components/calendar/calendarUtils";
import { useCalDavAccounts, useCalDavDialog, type CalDavAccount } from "@/hooks/useCalDavAccounts";
import { useOAuthStart, type OAuthOptions } from "@/hooks/useFetchAccounts";
import {
  calendarOn,
  needsSignIn,
  signInAgainParts,
  useConnectGoogle,
  useDismissGoogleContactsSummary,
  useGoogleCalendarSwitch,
  useGoogleContactsSwitch,
  useGoogleTaskList,
  useGoogleTasksSwitch,
  useSelectGoogleCalendar,
  useSyncGoogle,
} from "@/hooks/useGoogleCalendars";
import { useGraphCalendars, useRefreshGraph, useRemoveGraph, useUpdateGraphCalendar, type GraphAccount } from "@/hooks/useGraphCalendars";
import { ApiRequestError, errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { useQueryClient } from "@tanstack/react-query";
import { MicrosoftDeviceSignIn } from "./MicrosoftDeviceSignIn";
import { StatusBadge } from "../SettingsUi";
import { formatAgo } from "../format";
import { caldavError } from "./CalDavAccountCard";
import { ServiceRow } from "./ServiceRow";
import type { AccountsContext, ConnectedAccount } from "./model";
import type { GoogleAccount } from "@/hooks/useGoogleCalendars";

/*
 * The calendar, contacts and tasks services of an account card (split from
 * AccountCard): Google's (calendar, Contacts, Tasks), Outlook's calendar
 * through Microsoft Graph, else a calendar & contacts account (CalDAV/CardDAV).
 */

/** The calendar & contacts account of the same user, by its sign-in name (an address, mostly). */
function davAccountOf(account: ConnectedAccount, dav: CalDavAccount[]): CalDavAccount | undefined {
  const names = new Set([account.email, account.mail?.username ?? ""].map((n) => n.trim().toLowerCase()).filter(Boolean));
  return dav.find((d) => names.has(d.username.trim().toLowerCase()));
}

/**
 * Calendars, address books and task lists of an account without its own sync
 * (IMAP; Outlook's contacts) come from a calendar & contacts account
 * (CalDAV/CardDAV): the one already added for the same user, else a button
 * that adds one (locked in the demo, which cannot connect to other servers).
 */
function DavService({ account, kind }: { account: ConnectedAccount; kind: "calendar" | "contacts" }) {
  const t = useTranslations("settings.accounts");
  const demo = useDemo();
  const caldav = useCalDavAccounts();
  const openCalDav = useCalDavDialog((d) => d.openNew);
  const available = !!caldav.data?.available;
  const linked = available ? davAccountOf(account, caldav.data!.accounts) : undefined;
  const icon = kind === "calendar" ? CalendarDays : Contact;
  const title = t(kind === "calendar" ? "calendar" : "contacts");
  const testId = `service-dav-${kind}`;
  if (linked) {
    return (
      <ServiceRow
        icon={icon}
        part={kind}
        title={title}
        testId={testId}
        description={t("davLinked", { name: linked.name })}
        control={<StatusBadge tone="ok">{t("davConnected")}</StatusBadge>}
      />
    );
  }
  const outlook = kind === "contacts" && account.provider === "microsoft" ? `${t("contactsOutlook")} ` : "";
  const how = !available && !demo ? t("davNotConfigured") : t(kind === "calendar" ? "davCalendar" : "davContacts");
  return (
    <ServiceRow icon={icon} part={kind} title={title} testId={testId} description={outlook + how}>
      {available ? (
        <Button variant="outline" size="sm" onClick={openCalDav}>
          <CalendarPlus className="size-4" />
          {t("addCalDav")}
        </Button>
      ) : (
        demo && (
          <DemoLocked reason="lockedServers" align="start">
            {(locked) => (
              <Button variant="outline" size="sm" className={LOCKED_CLASS} {...locked}>
                <CalendarPlus className="size-4" />
                {t("addCalDav")}
              </Button>
            )}
          </DemoLocked>
        )
      )}
    </ServiceRow>
  );
}

/** Contacts: Google Contacts on a Google account, else from a calendar & contacts account. */
export function ContactsService({ account, ctx }: { account: ConnectedAccount; ctx: AccountsContext }) {
  const t = useTranslations("settings.accounts");
  if (account.provider !== "google") return <DavService account={account} kind="contacts" />;
  if (!ctx.googleConfigured) return <ServiceRow icon={Contact} part="contacts" title={t("contacts")} description={t("contactsNotConfigured")} />;
  // Contacts ride on the Google connection the calendar switch makes.
  if (!account.calendar) return <ServiceRow icon={Contact} part="contacts" title={t("contacts")} description={t("contactsNeedsCalendar")} />;
  return <GoogleContactsService account={account} ctx={ctx} />;
}

/** The state of a Microsoft calendar in words. */
function graphStatus(t: ReturnType<typeof useTranslations<"calendar.caldav">>, tm: ReturnType<typeof useTranslations<"calendar.microsoft">>, a: GraphAccount): string {
  if (a.refreshing) return t("refreshing");
  if (a.status === "needs_consent") return tm("needsConsent");
  if (a.status === "pending") return t("pending");
  if (a.status === "error") {
    const code = a.error === "auth" ? "denied" : a.error;
    const reason = t("notSynced", { reason: caldavError(t, code, a.error_detail) });
    return a.last_ok_at ? `${reason}; ${t("lastGood", { time: formatAgo(a.last_ok_at) })}` : reason;
  }
  return a.last_ok_at ? t("synced", { time: formatAgo(a.last_ok_at) }) : t("pending");
}

const colorSelect =
  "h-8 rounded-md border border-input bg-background px-2 text-sm text-foreground outline-none focus:border-ring focus:ring-[3px] focus:ring-ring/50 dark:bg-input/30";

/**
 * Calendar of a Microsoft account (Outlook.com / Microsoft 365, through
 * Microsoft Graph): turning it on signs in again to allow calendar access;
 * then its calendars with show/hide and colours, the sync state and "Sync now".
 */
function MicrosoftCalendarService({ account, ctx }: { account: ConnectedAccount; ctx: AccountsContext }) {
  const t = useTranslations("settings.accounts");
  const tm = useTranslations("calendar.microsoft");
  const tdav = useTranslations("calendar.caldav");
  const tcal = useTranslations("calendar");
  const tsc = useTranslations("settings.calendars");
  const tc = useTranslations("common");
  const { data } = useGraphCalendars();
  const start = useOAuthStart();
  const remove = useRemoveGraph();
  const refresh = useRefreshGraph();
  const update = useUpdateGraphCalendar();
  const qc = useQueryClient();
  // Turning Calendar on with a code (no app of the admin's): its options while it is shown.
  const [deviceSignIn, setDeviceSignIn] = useState<OAuthOptions | null>(null);
  const mail = account.mail;
  const source = mail ? data?.accounts.find((a) => a.fetch_account_id === mail.id) : undefined;

  // Calendars of an account signed in with a code still sync when no sign-in is offered now.
  if (!data?.available || (!ctx.oauth.includes("microsoft") && !source)) {
    return <ServiceRow icon={CalendarDays} part="calendar" title={t("calendar")} description={tm("notConfigured")} />;
  }
  if (!mail || mail.auth !== "microsoft") {
    return <ServiceRow icon={CalendarDays} part="calendar" title={t("calendar")} description={tm("needsMicrosoftSignIn")} />;
  }

  const turnOn = () => {
    const options: OAuthOptions = {
      name: mail.name,
      fetch_spam: mail.fetch_spam,
      apply_filters: mail.apply_filters,
      cleanup_days: mail.cleanup_days,
      backfill_days: null,
      receive: mail.enabled,
      calendar: true,
      login_hint: account.email,
    };
    if (ctx.oauthDevice?.includes("microsoft")) setDeviceSignIn(options);
    else start.mutate({ provider: "microsoft", options }, { onError: (e) => toast.error(errorMessage(e)) });
  };
  const toggle = (on: boolean) => {
    if (on) turnOn();
    else if (source) {
      void confirmDialog({ message: tm("confirmOff", { email: account.email }), confirmLabel: tc("turnOff"), destructive: true }).then(
        (ok) => ok && remove.mutate(source.id, { onError: (e) => toast.error(errorMessage(e)) }),
      );
    }
  };
  const syncNow = () =>
    source &&
    refresh.mutate(source.id, {
      onError: (e) => toast.error(e instanceof ApiRequestError && e.code === "CALENDAR_MICROSOFT_BUSY" ? tdav("busy") : errorMessage(e)),
    });
  const failing = source?.status === "error" || source?.status === "needs_consent";

  return (
    <ServiceRow
      icon={CalendarDays}
      part="calendar"
      title={t("calendar")}
      description={source ? t("calendarOn") : tm("calendarOff")}
      testId="service-calendar"
      control={<Switch aria-label={t("calendar")} checked={source != null} disabled={start.isPending || remove.isPending || deviceSignIn != null} onChange={toggle} />}
    >
      {deviceSignIn && (
        <MicrosoftDeviceSignIn
          options={deviceSignIn}
          onConnected={() => {
            setDeviceSignIn(null);
            void qc.invalidateQueries({ queryKey: ["calendar-microsoft"] });
          }}
          onCancel={() => setDeviceSignIn(null)}
        />
      )}
      {source && (
        <>
          <p className={cn("text-xs", failing ? "text-destructive" : "text-muted-foreground")} role="status" data-testid="graph-status">
            {graphStatus(tdav, tm, source)}
          </p>
          {source.status === "needs_consent" && (
            <Button variant="outline" size="sm" onClick={turnOn} disabled={start.isPending || deviceSignIn != null}>
              {start.isPending && <Loader2 className="size-4 animate-spin" />}
              {t("signIn")}
            </Button>
          )}
          {source.calendars.length > 0 && (
            <ul className="divide-y divide-border rounded-md border border-border bg-background" data-testid="graph-calendars">
              {source.calendars.map((c) => (
                <li key={c.id} className="flex flex-wrap items-center gap-3 px-3 py-2 text-sm">
                  <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-3">
                    <input
                      type="checkbox"
                      checked={c.visible}
                      aria-label={tdav("showCalendar", { name: c.name })}
                      disabled={update.isPending}
                      onChange={(e) => update.mutate({ account: source.id, calendar: c.id, visible: e.target.checked })}
                    />
                    <span className={cn("size-3 shrink-0 rounded-full", getEventColorClasses(c.color).dot)} aria-hidden />
                    <span className="min-w-0 flex-1 truncate">{c.name}</span>
                  </label>
                  {c.is_primary && <span className="text-[11px] text-muted-foreground">{tsc("primary")}</span>}
                  {!c.can_write && <span className="text-[11px] text-muted-foreground">{tdav("readOnlyCalendar")}</span>}
                  <span className="text-[11px] text-muted-foreground">{tdav("events", { count: c.events })}</span>
                  <select
                    aria-label={tdav("colorOf", { name: c.name })}
                    className={colorSelect}
                    value={c.color}
                    onChange={(e) => update.mutate({ account: source.id, calendar: c.id, color: e.target.value })}
                  >
                    {EVENT_COLORS.map((col) => (
                      <option key={col.value} value={col.value}>
                        {tcal(`colors.${col.value}`)}
                      </option>
                    ))}
                  </select>
                </li>
              ))}
            </ul>
          )}
          {source.status !== "needs_consent" && (
            <Button variant="outline" size="sm" onClick={syncNow} disabled={refresh.isPending || source.refreshing}>
              <RefreshCw className={cn("size-4", (refresh.isPending || source.refreshing) && "animate-spin")} /> {tdav("refreshNow")}
            </Button>
          )}
        </>
      )}
    </ServiceRow>
  );
}

/**
 * Google refused the account's sign-in (its password changed, or Rave's
 * access was removed): what stopped, and "Sign in again", which asks Google
 * once for every part that is on (the mail of the same address takes the
 * new sign-in too).
 */
function GoogleSignInAgain({ cal, testId }: { cal: GoogleAccount; testId: string }) {
  const t = useTranslations("settings.accounts");
  const connect = useConnectGoogle();
  return (
    <>
      <p className="text-xs text-destructive" role="status" data-testid={`${testId}-sign-in`}>
        {t("googleSignIn", { email: cal.email })}
      </p>
      <Button variant="outline" size="sm" onClick={() => connect.mutate(signInAgainParts(cal), { onError: (e) => toast.error(errorMessage(e)) })} disabled={connect.isPending}>
        {connect.isPending && <Loader2 className="size-4 animate-spin" />}
        {t("signInAgain")}
      </Button>
    </>
  );
}

/** Calendar: Google's calendar connection (one sign-in with mail), Outlook's through Microsoft Graph, else a calendar & contacts account. */
export function CalendarService({ account, ctx }: { account: ConnectedAccount; ctx: AccountsContext }) {
  const t = useTranslations("settings.accounts");
  const tcal = useTranslations("settings.calendars");
  const tg = useTranslations("settings.accounts.googleCalendar");
  const tdav = useTranslations("calendar.caldav");
  const connect = useConnectGoogle();
  const switcher = useGoogleCalendarSwitch();
  const select = useSelectGoogleCalendar();
  const sync = useSyncGoogle();
  const [asking, setAsking] = useState(false);
  const cal = account.calendar;

  if (account.provider === "microsoft") {
    return <MicrosoftCalendarService account={account} ctx={ctx} />;
  }
  if (account.provider !== "google") {
    return <DavService account={account} kind="calendar" />;
  }
  if (!ctx.googleConfigured) {
    return <ServiceRow icon={CalendarDays} part="calendar" title={t("calendar")} description={t("calendarNotConfigured")} />;
  }

  const approve = () => connect.mutate({ hint: cal?.email ?? account.email, calendar: true }, { onError: (e) => toast.error(errorMessage(e)) });
  // Not connected yet: connect (its calendar on); connected: on again, asking Google for the calendar if it was not granted.
  // Off: the account stays connected for its other parts; asks whether its events stay in Rave first.
  const toggle = (on: boolean) => {
    if (!on) {
      if (cal) setAsking(true);
    } else if (!cal) {
      connect.mutate(account.email, { onError: (e) => toast.error(errorMessage(e)) });
    } else {
      switcher.mutate(
        { id: cal.id, enabled: true },
        {
          onSuccess: (r) => {
            if (r.needs_scope) approve();
          },
          onError: (e) => toast.error(errorMessage(e)),
        },
      );
    }
  };
  const confirmOff = (keep: boolean) => {
    if (!cal) return;
    switcher.mutate(
      { id: cal.id, enabled: false, keep },
      {
        onSuccess: (r) => {
          if (r.kept_in != null) toast.success(tg("kept", { count: r.events, name: tg("keptName", { email: cal.email }) }));
        },
        onSettled: () => setAsking(false),
        onError: (e: Error) => toast.error(errorMessage(e)),
      },
    );
  };

  return (
    <ServiceRow
      icon={CalendarDays}
      part="calendar"
      title={t("calendar")}
      description={calendarOn(cal) ? t("calendarOn") : t("calendarOff")}
      testId="service-calendar"
      control={<Switch aria-label={t("calendar")} checked={calendarOn(cal)} disabled={connect.isPending || switcher.isPending} onChange={toggle} />}
    >
      {asking && cal && (
        <DetachChoice
          message={tg("offQuestion", { name: cal.email })}
          confirmLabel={tdav("tasks.switchOff")}
          pending={switcher.isPending}
          onConfirm={confirmOff}
          onCancel={() => setAsking(false)}
          labels={{ legend: tg("detachLegend"), keep: tg("detachKeep"), keepHint: tg("detachKeepHint"), remove: tg("detachRemove"), removeHint: tg("detachRemoveHint") }}
        />
      )}
      {calendarOn(cal) && cal.needs_sign_in && <GoogleSignInAgain cal={cal} testId="service-calendar" />}
      {calendarOn(cal) &&
        !cal.needs_sign_in &&
        (cal.calendars.length === 0 ? (
          <p className="text-xs text-muted-foreground">{tcal("fetching")}</p>
        ) : (
          <>
            <ul className="divide-y divide-border rounded-md border border-border bg-background">
              {cal.calendars.map((c) => (
                <li key={c.calendar_id}>
                  <label className="flex cursor-pointer items-center gap-3 px-3 py-2 text-sm">
                    <input
                      type="checkbox"
                      checked={c.selected}
                      disabled={select.isPending}
                      onChange={(e) => select.mutate({ account_id: cal.id, calendar_id: c.calendar_id, selected: e.target.checked })}
                    />
                    <span
                      className={cn("size-3 shrink-0 rounded-full", getEventColorClasses(null).bg)}
                      style={c.color ? { backgroundColor: c.color } : undefined}
                    />
                    <span className="min-w-0 flex-1 truncate">{c.summary}</span>
                    {c.primary && <span className="text-[11px] text-muted-foreground">{tcal("primary")}</span>}
                    {(c.access_role === "reader" || c.access_role === "freeBusyReader") && (
                      <span className="text-[11px] text-muted-foreground">{tcal("readOnly")}</span>
                    )}
                  </label>
                </li>
              ))}
            </ul>
            <Button variant="outline" size="sm" onClick={() => sync.mutate()} disabled={sync.isPending}>
              <RefreshCw className={cn("size-4", sync.isPending && "animate-spin")} /> {tcal("updateNow")}
            </Button>
          </>
        ))}
    </ServiceRow>
  );
}

/** A Google Cloud console page Google gave to enable an API (https, console hosts only). */
function safeConsoleUrl(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    const u = new URL(url);
    const host = u.hostname;
    const ok = u.protocol === "https:" && !u.username && !u.password && !u.port;
    return ok && (host === "console.developers.google.com" || host === "console.cloud.google.com") ? u.href : null;
  } catch {
    return null;
  }
}

/**
 * Tasks: Google Tasks of the account's Google connection, two-way. Needs the
 * Tasks scope at Google, asked for (an added grant) when it is switched on;
 * switching it or a list off asks whether the tasks stay in Rave.
 */
export function GoogleTasksService({ account, ctx }: { account: ConnectedAccount; ctx: AccountsContext }) {
  const t = useTranslations("settings.accounts.googleTasks");
  const tdav = useTranslations("calendar.caldav");
  const toggle = useGoogleTasksSwitch();
  const list = useGoogleTaskList();
  const connect = useConnectGoogle();
  const [asking, setAsking] = useState<{ list: number | null; name: string } | null>(null);
  const cal = account.calendar;
  if (account.provider !== "google" || !ctx.googleConfigured || !cal) return null;
  const tasks = cal.tasks;
  const on = !!tasks?.enabled;
  const needsScope = tasks?.status === "needs_scope" || (on && cal.tasks_scope === false);
  // The calendar as it is: one turned off stays off (and one never granted is not asked for).
  const approve = () =>
    connect.mutate({ hint: cal.email, calendar: calendarOn(cal), tasks: true }, { onError: (e) => toast.error(errorMessage(e)) });
  const switchOn = () =>
    toggle.mutate(
      { id: cal.id, enabled: true },
      {
        onSuccess: (r) => {
          if (r.needs_scope) approve();
        },
        onError: (e) => toast.error(errorMessage(e)),
      },
    );
  const confirmOff = (keep: boolean) => {
    if (!asking) return;
    const done = { onSettled: () => setAsking(null), onError: (e: Error) => toast.error(errorMessage(e)) };
    if (asking.list === null) toggle.mutate({ id: cal.id, enabled: false, keep }, done);
    else list.mutate({ id: cal.id, list: asking.list, enabled: false, keep }, done);
  };
  let status: ReactNode = null;
  const signIn = on && !needsScope && needsSignIn(cal, tasks);
  const enableUrl = tasks?.error_code === "api_disabled" ? safeConsoleUrl(tasks.error_detail) : null;
  // A refused sign-in is said, with its button, by GoogleSignInAgain.
  if (signIn) status = null;
  else if (on && needsScope) status = t("needsScope");
  else if (on && tasks.status === "pending") status = tdav("pending");
  else if (on && tasks.status === "error" && enableUrl)
    status = t.rich("apiDisabled", {
      link: (chunks) => (
        <a href={enableUrl} target="_blank" rel="noopener noreferrer" className="underline">
          {chunks}
        </a>
      ),
    });
  else if (on && tasks.status === "error") status = t("error", { reason: tasks.error ?? "" });
  else if (on && tasks.last_ok_at) status = tdav("synced", { time: formatAgo(tasks.last_ok_at) });
  return (
    <ServiceRow
      icon={ListTodo}
      part="tasks"
      title={t("title")}
      description={on ? t("on") : t("off")}
      testId="service-google-tasks"
      control={
        <Switch
          aria-label={t("title")}
          checked={on}
          disabled={toggle.isPending}
          onChange={(v: boolean) => (v ? switchOn() : setAsking({ list: null, name: cal.email }))}
        />
      }
    >
      {asking && (
        <DetachChoice
          message={asking.list === null ? t("offQuestion", { name: asking.name }) : tdav("tasks.listOffQuestion", { name: asking.name })}
          confirmLabel={tdav("tasks.switchOff")}
          pending={toggle.isPending || list.isPending}
          onConfirm={confirmOff}
          onCancel={() => setAsking(null)}
        />
      )}
      {status && (
        <p className={cn("text-xs", tasks?.status === "error" ? "text-destructive" : "text-muted-foreground")} role="status">
          {status}
        </p>
      )}
      {signIn && <GoogleSignInAgain cal={cal} testId="service-google-tasks" />}
      {on && needsScope && (
        <Button variant="outline" size="sm" onClick={approve} disabled={connect.isPending}>
          {connect.isPending && <Loader2 className="size-4 animate-spin" />}
          {t("approve")}
        </Button>
      )}
      {on && tasks.lists.length > 0 && (
        <ul className="divide-y divide-border rounded-md border border-border bg-background" data-testid="google-task-lists">
          {tasks.lists.map((l) => (
            <li key={l.id}>
              <label className={cn("flex cursor-pointer items-center gap-3 px-3 py-2 text-sm", !l.enabled && "text-muted-foreground")}>
                <input
                  type="checkbox"
                  checked={l.enabled}
                  disabled={list.isPending}
                  aria-label={tdav("tasks.syncList", { name: l.name })}
                  onChange={(e) =>
                    e.target.checked
                      ? list.mutate({ id: cal.id, list: l.id, enabled: true }, { onError: (err) => toast.error(errorMessage(err)) })
                      : setAsking({ list: l.id, name: l.name })
                  }
                />
                <span className="min-w-0 flex-1 truncate">{l.name}</span>
                {l.enabled && <span className="text-[11px] text-muted-foreground">{tdav("tasks.count", { count: l.tasks })}</span>}
              </label>
            </li>
          ))}
        </ul>
      )}
      {on && <p className="text-xs text-muted-foreground">{t("limits")}</p>}
    </ServiceRow>
  );
}

/**
 * Contacts: Google Contacts ("My Contacts") of the account's Google
 * connection, two-way, as an address book. Needs the contacts scope at
 * Google, asked for (an added grant) when it is switched on; switching it
 * off asks whether the contacts stay in Rave. After the first sync, how it
 * went (contacts of Rave's own linked, contacts added) until dismissed.
 */
function GoogleContactsService({ account, ctx }: { account: ConnectedAccount; ctx: AccountsContext }) {
  const t = useTranslations("settings.accounts.googleContacts");
  const tdav = useTranslations("calendar.caldav");
  const toggle = useGoogleContactsSwitch();
  const dismiss = useDismissGoogleContactsSummary();
  const connect = useConnectGoogle();
  const [asking, setAsking] = useState(false);
  const cal = account.calendar;
  if (account.provider !== "google" || !ctx.googleConfigured || !cal) return null;
  const contacts = cal.contacts;
  const on = !!contacts?.enabled;
  const needsScope = contacts?.status === "needs_scope" || (on && cal.contacts_scope === false);
  // The calendar as it is: one turned off stays off (and one never granted is not asked for).
  const approve = () =>
    connect.mutate({ hint: cal.email, calendar: calendarOn(cal), contacts: true }, { onError: (e) => toast.error(errorMessage(e)) });
  const switchOn = () =>
    toggle.mutate(
      { id: cal.id, enabled: true },
      {
        onSuccess: (r) => {
          if (r.needs_scope) approve();
        },
        onError: (e) => toast.error(errorMessage(e)),
      },
    );
  const confirmOff = (keep: boolean) =>
    toggle.mutate({ id: cal.id, enabled: false, keep }, { onSettled: () => setAsking(false), onError: (e: Error) => toast.error(errorMessage(e)) });
  let status: ReactNode = null;
  const signIn = on && !needsScope && needsSignIn(cal, contacts);
  const enableUrl = contacts?.error_code === "api_disabled" ? safeConsoleUrl(contacts.error_detail) : null;
  // A refused sign-in is said, with its button, by GoogleSignInAgain.
  if (signIn) status = null;
  else if (on && needsScope) status = t("needsScope");
  else if (on && contacts.status === "pending") status = tdav("pending");
  else if (on && contacts.status === "error" && enableUrl)
    status = t.rich("apiDisabled", {
      link: (chunks) => (
        <a href={enableUrl} target="_blank" rel="noopener noreferrer" className="underline">
          {chunks}
        </a>
      ),
    });
  else if (on && contacts.status === "error") status = t("error", { reason: contacts.error ?? "" });
  else if (on && contacts.last_ok_at) status = tdav("synced", { time: formatAgo(contacts.last_ok_at) });
  const summary = on ? contacts.summary : null;
  return (
    <ServiceRow
      icon={Contact}
      part="contacts"
      title={t("title")}
      description={on ? t("on") : t("off")}
      testId="service-google-contacts"
      control={
        <Switch aria-label={t("title")} checked={on} disabled={toggle.isPending} onChange={(v: boolean) => (v ? switchOn() : setAsking(true))} />
      }
    >
      {asking && (
        <DetachChoice
          message={t("offQuestion", { name: cal.email })}
          confirmLabel={tdav("tasks.switchOff")}
          pending={toggle.isPending}
          onConfirm={confirmOff}
          onCancel={() => setAsking(false)}
          labels={{ legend: t("detachLegend"), keep: t("detachKeep"), keepHint: t("detachKeepHint"), remove: t("detachRemove"), removeHint: t("detachRemoveHint") }}
        />
      )}
      {status && (
        <p className={cn("text-xs", contacts?.status === "error" ? "text-destructive" : "text-muted-foreground")} role="status">
          {status}
        </p>
      )}
      {signIn && <GoogleSignInAgain cal={cal} testId="service-google-contacts" />}
      {on && needsScope && (
        <Button variant="outline" size="sm" onClick={approve} disabled={connect.isPending}>
          {connect.isPending && <Loader2 className="size-4 animate-spin" />}
          {t("approve")}
        </Button>
      )}
      {summary && (
        <div className="flex items-start gap-2 rounded-md border border-border bg-muted/60 p-2 text-xs" data-testid="google-contacts-summary">
          <p className="min-w-0 flex-1">{t("summary", { linked: summary.linked, added: summary.added })}</p>
          <button type="button" className="text-muted-foreground hover:text-foreground" aria-label={t("dismissSummary")} onClick={() => dismiss.mutate(cal.id)}>
            <X className="size-3.5" />
          </button>
        </div>
      )}
      {on && contacts.book && !needsScope && (
        <p className="text-xs text-muted-foreground" data-testid="google-contacts-book">
          {t("book", { name: contacts.book.name, count: contacts.book.contacts })}
        </p>
      )}
      {on && <p className="text-xs text-muted-foreground">{t("limits")}</p>}
    </ServiceRow>
  );
}
