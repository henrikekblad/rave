"use client";

import { Fragment, useEffect, useRef, useState, type ReactNode } from "react";
import { Download, Plus } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { useExportNotice } from "@/hooks/useAdmin";
import { useCalDavAccounts, useCalDavDialog } from "@/hooks/useCalDavAccounts";
import { SHARED_OAUTH_KEY, useFetchAccounts } from "@/hooks/useFetchAccounts";
import { useUiStore } from "@/stores/useUiStore";
import { useGoogleCalendars } from "@/hooks/useGoogleCalendars";
import { useIdentities } from "@/hooks/useIdentities";
import { useImmichAccount } from "@/hooks/useImmich";
import { useServerCapability } from "@/hooks/usePgp";
import { useDemo } from "@/components/shared/DemoLocked";
import { NetworkIcon } from "@/components/chat/NetworkIcon";
import { AddAccountModal } from "@/components/accounts/AddAccountModal";
import { useCalendarSubscriptions, useSubscriptionDialog } from "@/hooks/useCalendarSubscriptions";
import { useChatState } from "@/hooks/useChat";
import { networkName } from "@/lib/chat";
import { getLocale, translate, useTranslations } from "@/lib/i18n";
import { addTargetId } from "@/lib/addSources";
import { focusSettingsTarget, useSettingsTarget } from "@/lib/settingsTarget";
import { formatDate } from "../format";
import { LIST_FILTER_FROM, SegmentedControl, SettingsLoading, SettingsPage, SettingsSection } from "../SettingsUi";
import { AccountCard, accountProblem, accountTone } from "./AccountCard";
import { AccountsOverview, type AddressAdding, type OverviewRow } from "./AccountsOverview";
import { AddAccountForm } from "./AddAccountForm";
import { ACCOUNT_GROUPS, AddChooser, CHOICE_ICONS, type AddChoice, type ChoiceGroup } from "./AddChooser";
import { BridgeLoginHost, bridgeNetwork, ChatAccountCard, chatRowTone, MoreNetworks, useBridgeLoginDialog, useChatAccountRemoval, useChatAccounts } from "./ChatAccounts";
import { OVERVIEW_ID } from "./AddressSummary";
import { CalDavAccountCard, caldavTone } from "./CalDavAccountCard";
import { CalDavDialog } from "./CalDavDialog";
import { CalendarSubscriptions } from "./CalendarSubscriptions";
import { ImmichCard, ImmichDialog, immichTone, useImmichDialog } from "./ImmichCard";
import { MailboxCard } from "./MailboxCard";
import { connectedAccounts, withAddress, MAILBOX_KEY, outgoingServers, ownerKey, type AccountsContext, type ConnectedAccount } from "./model";
import { OutgoingServerCard } from "./OutgoingServerCard";
import { ProviderIcon } from "./ProviderIcon";
import { accountsQuery, caldavKinds, connectedKinds, filterChoices, filterRows, showOfQuery, sortRows, type AccountRow, type AccountsShow } from "./rowOrder";
import { useCardsOpen } from "./useCardsOpen";
import { FeatureImportExport } from "../import/FeatureImportExport";

/** The search's entry for outgoing servers (settingsRegistry): their rows in the list. */
const OUTGOING_SERVERS_ID = "setting-outgoing-servers";

/** Back from a provider's sign-in: `?fetch_oauth=<outcome>` (mail) or `?google=<outcome>` (calendar). */
const MAIL_OUTCOMES = {
  connected: ["oauthConnected", "success"],
  cancelled: ["oauthCancelled", "error"],
  expired: ["oauthExpired", "error"],
  imap: ["oauthImap", "error"],
  limit: ["oauthLimit", "error"],
  unavailable: ["oauthFailed", "error"],
  failed: ["oauthFailed", "error"],
} as const;

const CALENDAR_OUTCOMES = {
  connected: ["outcomeConnected", "success"],
  cancelled: ["outcomeCancelled", "error"],
  expired: ["outcomeExpired", "error"],
  failed: ["outcomeFailed", "error"],
  unavailable: ["outcomeUnavailable", "error"],
} as const;

/** What a Google connect turned on (`&connected=calendar,contacts,tasks,drive`) → its name's key. */
const GOOGLE_FEATURES = { calendar: "featureCalendars", contacts: "featureContacts", tasks: "featureTasks", drive: "featureDrive" } as const;

/**
 * The message for a Google connect that went through: the account and what
 * it turned on ("anna@gmail.com connected: calendars and Google Drive"), or
 * the general one from servers that do not say.
 */
function googleConnectedText(q: URLSearchParams): string {
  const t = translate("settings.calendars");
  const account = q.get("account");
  const names = (q.get("connected") ?? "")
    .split(",")
    .filter((f): f is keyof typeof GOOGLE_FEATURES => f in GOOGLE_FEATURES)
    .map((f) => t(GOOGLE_FEATURES[f]));
  if (!account || names.length === 0) return t("outcomeConnected");
  let what: string;
  try {
    what = new Intl.ListFormat(getLocale(), { type: "conjunction" }).format(names);
  } catch {
    what = names.join(", ");
  }
  return t("outcomeConnectedWhat", { account, what });
}

/** Say how a sign-in went, then drop the note from the URL. Returns which sign-in it was. */
function announceOutcome(): "mail" | "calendar" | null {
  const q = new URLSearchParams(window.location.search);
  // A Drive connect started in Files goes back there (FilesImport takeDriveConnectReturn).
  if (q.has("google_for")) return null;
  const mail = window.location.search.match(/[?&]fetch_oauth=(\w+)/);
  const calendar = window.location.search.match(/[?&]google=(\w+)/);
  if (!mail && !calendar) return null;
  let text: string;
  let kind: "success" | "error";
  if (mail) {
    const [key, k] = MAIL_OUTCOMES[mail[1] as keyof typeof MAIL_OUTCOMES] ?? MAIL_OUTCOMES.failed;
    text = translate("settings.otherAccounts")(key);
    kind = k;
  } else {
    const [key, k] = CALENDAR_OUTCOMES[calendar![1] as keyof typeof CALENDAR_OUTCOMES] ?? CALENDAR_OUTCOMES.failed;
    text = key === "outcomeConnected" ? googleConnectedText(q) : translate("settings.calendars")(key);
    kind = k;
  }
  if (kind === "success") toast.success(text);
  else toast.error(text);
  history.replaceState(null, "", window.location.pathname + window.location.hash);
  return mail ? "mail" : "calendar";
}

/**
 * Settings → My account → Accounts. One way to add (*+ Add*, a chooser
 * grouped by what an account brings) and one list of accounts: the mailbox
 * on this server first, then every other account (mail, Google, Microsoft,
 * calendar & contacts, chat networks, Immich), each card with chips for what
 * it brings; after the mail accounts the outgoing (SMTP) servers addresses
 * send through, one row per server. Below the list what you send as: the
 * addresses (the one place they are added, edited and deleted).
 */
export function AccountsSettings() {
  const t = useTranslations("settings.accounts");
  const tch = useTranslations("settings.accounts.chooser");
  const tm = useTranslations("settings.mailbox");
  const tchat = useTranslations("settings.chat");
  const fetchEnabled = useServerCapability("fetch_accounts", false);
  const identitySmtp = useServerCapability("identity_smtp", false);
  const smtpDefault = useServerCapability("smtp_default", true);
  // The public demo cannot connect to other servers: the chooser shows what
  // could be added, nothing pickable, and a line on top says what this page is for.
  const demo = useDemo();
  const settingsQuery = useUiStore((s) => s.settingsQuery);
  const td = useTranslations("demo");
  // The demo lists its example accounts (never fetched; the feature is off there).
  const listAccounts = fetchEnabled || demo;
  const fetch = useFetchAccounts({ enabled: listAccounts });
  const identities = useIdentities();
  const google = useGoogleCalendars();
  const caldav = useCalDavAccounts();
  const caldavAccounts = caldav.data?.available ? caldav.data.accounts : [];
  const openCalDav = useCalDavDialog((d) => d.openNew);
  const subscriptions = useCalendarSubscriptions();
  const openSubscription = useSubscriptionDialog((d) => d.openNew);
  // Immich (#99): with Files on the server; one server per user.
  const immich = useImmichAccount(true);
  const immichAccount = immich.data?.account ?? null;
  const openImmich = useImmichDialog((d) => d.openNew);
  // Chat accounts (bridged networks), on the same list.
  const chat = useChatAccounts();
  const chatState = useChatState().data;
  const openBridgeLogin = useBridgeLoginDialog((s) => s.open);
  const chatRemoval = useChatAccountRemoval();
  // An administrator exported this mailbox: told here until dismissed.
  const exportNotice = useExportNotice();
  const [choosing, setChoosing] = useState(false);
  // The choice a settings search pointed at ("gmail", "chat-whatsapp").
  const [pickAt, setPickAt] = useState<string | null>(null);
  // Adding a mail or Google account (the form under the heading); `mail`: ticked to start; `jmap`: on a JMAP server.
  const [adding, setAdding] = useState<{ mail: boolean; jmap?: boolean } | null>(null);
  const [addingMailbox, setAddingMailbox] = useState(false);
  // + Add → Address to send from, or Send through another server: the address form (below the overview's heading).
  const [addingAddress, setAddingAddress] = useState<AddressAdding | null>(null);
  // Back from a provider's sign-in: which one, until its card is opened.
  const oauthReturn = useRef<"mail" | "calendar" | null>(null);
  const refetchCalendars = google.refetch;

  useEffect(() => {
    const outcome = announceOutcome();
    if (!outcome) return;
    // A shared mailbox's sign-in (Administration → Shared mailboxes): back there.
    if (outcome === "mail" && sessionStorage.getItem(SHARED_OAUTH_KEY)) {
      sessionStorage.removeItem(SHARED_OAUTH_KEY);
      useUiStore.getState().setSettingsTab("users");
      return;
    }
    oauthReturn.current = outcome;
    // A first calendar sync runs in the background; show its calendars when they arrive.
    const t1 = setTimeout(() => void refetchCalendars(), 3000);
    const t2 = setTimeout(() => void refetchCalendars(), 10000);
    return () => {
      clearTimeout(t1);
      clearTimeout(t2);
    };
  }, [refetchCalendars]);

  const loading = (listAccounts && fetch.isLoading) || identities.isLoading || google.isLoading;
  const allIdentities = identities.data ?? [];
  const accounts = connectedAccounts(listAccounts ? (fetch.data?.accounts ?? []) : [], allIdentities, google.data?.accounts ?? []);
  const servers = identitySmtp ? outgoingServers(allIdentities) : [];
  const mailboxIdentities = allIdentities.filter((i) => ownerKey(i, accounts) === MAILBOX_KEY);

  const cards = [
    { key: MAILBOX_KEY, error: null },
    ...accounts.map((a) => ({ key: a.key, error: accountProblem(a) })),
    ...caldavAccounts.map((a) => ({ key: `caldav-${a.id}`, error: a.status === "error" || a.status === "needs_auth" ? (a.error ?? a.status) : null })),
    ...chat.cards.map((c) => ({ key: c.key, error: c.error })),
    ...(immichAccount ? [{ key: "immich", error: immich.data?.problem && immich.data.problem !== "unreachable" ? immich.data.problem : null }] : []),
    ...servers.map((s) => ({ key: s.key, error: null })),
  ];
  const cardsOpen = useCardsOpen(cards, !loading);
  const { openCard } = cardsOpen;

  // Back from a provider's sign-in: open the account it was for (the newest).
  useEffect(() => {
    if (loading || !oauthReturn.current) return;
    const latest =
      oauthReturn.current === "mail"
        ? [...accounts].filter((a) => a.mail).sort((a, b) => b.mail!.id - a.mail!.id)[0]
        : [...accounts].filter((a) => a.calendar).sort((a, b) => b.calendar!.id - a.calendar!.id)[0];
    if (latest) openCard(latest.key);
    oauthReturn.current = null;
  }, [loading, accounts, openCard]);

  // A search result or link pointing into a card: open that card first.
  const target = useSettingsTarget((s) => s.id);
  const targetSeq = useSettingsTarget((s) => s.seq);
  const claims: Record<string, string[]> = {
    [MAILBOX_KEY]: ["setting-mailbox", "setting-auto-empty"],
    ...Object.fromEntries(accounts.map((a) => [a.key, [`account-card-${a.key}`]])),
    ...Object.fromEntries(servers.map((s) => [s.key, [`account-card-${s.key}`]])),
    ...Object.fromEntries(caldavAccounts.map((a) => [`caldav-${a.id}`, [`account-card-caldav-${a.id}`]])),
    ...Object.fromEntries(chat.cards.map((c) => [c.key, [`account-card-${c.key}`]])),
  };
  const claimed = target ? Object.keys(claims).filter((k) => claims[k].includes(target)) : [];
  // A search result for a kind of account ("gmail", "whatsapp"): the chooser, at that choice.
  const addTarget = target && (target === addTargetId() || target.startsWith(`${addTargetId()}-`)) ? target : null;
  useEffect(() => {
    if (loading || !addTarget) return;
    const source = addTarget === addTargetId() ? null : addTarget.slice(addTargetId().length + 1);
    // Once per request (cleared below), like the cards a search opens.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setPickAt(source);
    setChoosing(true);
    useSettingsTarget.getState().clear();
  }, [loading, addTarget, targetSeq]);
  // Outgoing servers are rows in the list: a search for them goes to the
  // first one (to + Add at another server when there is none), and a link to
  // a row as it was per login (`account-card-smtp-<host>-<login>`) to its server's row.
  const outgoingAt = !target
    ? null
    : target === OUTGOING_SERVERS_ID
      ? servers[0]
        ? `account-card-${servers[0].key}`
        : addTargetId("smtp")
      : (() => {
          const s = servers.find((s) => s.formerKeys.some((k) => target === `account-card-${k}`));
          return s ? `account-card-${s.key}` : null;
        })();
  useEffect(() => {
    if (loading || !outgoingAt) return;
    focusSettingsTarget(outgoingAt, useUiStore.getState().effectiveAnimationMode !== "off");
  }, [loading, outgoingAt, targetSeq]);
  const claimedKey = claimed.join(",");
  useEffect(() => {
    if (loading || !claimedKey) return;
    for (const k of claimedKey.split(",")) openCard(k);
    // A filter could hide it: show them all.
    if (useUiStore.getState().settingsQuery) useUiStore.getState().setSettingsTabQuery("accounts", "");
    // Done: a later visit to this tab does not open it again (asked again, seq, does).
    useSettingsTarget.getState().clear();
  }, [loading, claimedKey, targetSeq, openCard]);

  if (loading) return <SettingsLoading label={t("loading")} />;

  const ctx: AccountsContext = {
    fetchEnabled: fetchEnabled && !fetch.isError,
    identitySmtp,
    lmtp: fetch.data?.lmtp ?? false,
    allowPlain: fetch.data?.allow_plain ?? false,
    oauth: fetch.data?.oauth ?? [],
    oauthDevice: fetch.data?.oauth_device ?? [],
    googleConfigured: google.data?.configured ?? false,
    spamScan: fetch.data?.spam_scan ?? false,
    smtpDefault,
    identities: allIdentities,
  };

  const rows: OverviewRow[] = allIdentities.map((identity) => {
    const owner = accounts.find((a) => a.key === ownerKey(identity, accounts));
    return {
      identity,
      // A switched-off account still owns the address: named, marked off.
      // The demo's example accounts are never fetched, but their mail is there.
      receivesIn: !owner
        ? t("receivesMailbox")
        : owner.mail
          ? owner.mail.enabled
            ? owner.name
            : demo
              ? td("receivesDemo", { name: owner.name })
              : t("receivesOff", { name: owner.name })
          : null,
      fetched: !owner || !!owner.mail?.enabled || (demo && !!owner.mail),
      fixedEmail: owner != null && identity.email.toLowerCase() === owner.email.toLowerCase(),
    };
  });
  const receiveOptions = [
    { id: null, label: t("receivesMailbox") },
    ...accounts.flatMap((a) => (a.mail ? [{ id: a.mail.id, label: withAddress(a.name, a.email) }] : [])),
  ];
  // The default address first, then as listed.
  rows.sort((a, b) => Number(b.identity.is_default) - Number(a.identity.is_default));

  // The chooser: every kind of account, grouped by what it brings; what this
  // server cannot add is shown greyed with why (all of it in the demo).
  const addMail = (mail: boolean, jmap = false) => () => setAdding({ mail, jmap });
  const addAddress = (kind: AddressAdding) => () => {
    setAddingAddress(kind);
    focusSettingsTarget(OVERVIEW_ID);
  };
  // The overview's Add address: the chooser at that choice, as the feature tabs' + Add.
  const chooseAt = (source: string) => () => {
    setPickAt(source);
    setChoosing(true);
  };
  const off = (why: string) => ({ disabled: true, hint: why });
  const notHere = tch("notOnServer");
  const offered: AddChoice[] = [
    {
      id: "gmail",
      group: "mail",
      icon: <ProviderIcon provider="google" className="size-5 border-0 bg-transparent" />,
      label: tch("gmail"),
      hint: tch("gmailHint"),
      onPick: addMail(true),
      ...(!ctx.fetchEnabled && !ctx.googleConfigured ? off(notHere) : {}),
    },
    {
      id: "microsoft",
      group: "mail",
      icon: <ProviderIcon provider="microsoft" className="size-5 border-0 bg-transparent" />,
      label: tch("microsoft"),
      hint: tch("microsoftHint"),
      onPick: addMail(true),
      ...(!ctx.fetchEnabled ? off(notHere) : {}),
    },
    { id: "imap", group: "mail", icon: CHOICE_ICONS.imap, label: tch("imap"), hint: tch("imapHint"), onPick: addMail(true), ...(!ctx.fetchEnabled ? off(notHere) : {}) },
    { id: "jmap", group: "mail", icon: CHOICE_ICONS.jmap, label: tch("jmap"), hint: tch("jmapHint"), onPick: addMail(true, true), ...(!ctx.fetchEnabled ? off(notHere) : {}) },
    // Not an account: an address sent from through this mailbox, or through another server (which always belongs to an address).
    { id: "address", group: "mail", icon: CHOICE_ICONS.address, label: tch("address"), hint: tch("addressHint"), onPick: addAddress("address") },
    {
      id: "smtp",
      group: "mail",
      icon: CHOICE_ICONS.smtp,
      label: tch("smtp"),
      hint: tch("smtpHint"),
      onPick: addAddress("smtp"),
      ...(!identitySmtp ? off(notHere) : {}),
    },
    {
      id: "google",
      group: "calendar",
      icon: <ProviderIcon provider="google" className="size-5 border-0 bg-transparent" />,
      label: tch("google"),
      hint: tch("googleHint"),
      onPick: addMail(false),
      ...(!ctx.googleConfigured ? off(notHere) : {}),
    },
    {
      id: "caldav",
      group: "calendar",
      icon: CHOICE_ICONS.caldav,
      label: tch("caldav"),
      hint: tch("caldavHint"),
      onPick: openCalDav,
      ...(!caldav.data?.available ? off(notHere) : {}),
    },
    {
      id: "subscription",
      group: "calendar",
      icon: CHOICE_ICONS.subscription,
      label: tch("subscription"),
      hint: tch("subscriptionHint"),
      onPick: () => openSubscription(),
      ...(!subscriptions.data?.available && !demo ? off(notHere) : {}),
    },
    ...chat.bridges.map((b) => {
      const network = bridgeNetwork(b);
      return {
        id: `chat-${network}`,
        group: "chat" as const,
        icon: <NetworkIcon network={network} className="size-6" />,
        label: networkName(network),
        hint: b.error ? tchat("bridgeError", { network: networkName(network) }) : b.active_login ? tchat("continueLogin") : tch("chatHint"),
        onPick: () => openBridgeLogin(b.id),
        disabled: !!b.error,
      };
    }),
    {
      id: "immich",
      group: "photos",
      icon: CHOICE_ICONS.immich,
      label: tch("immich"),
      hint: immichAccount ? tch("immichConnected") : tch("immichHint"),
      onPick: openImmich,
      disabled: !!immichAccount,
      ...(!immich.available && !demo ? off(notHere) : {}),
    },
    { id: "rave", group: "rave", icon: CHOICE_ICONS.rave, label: tch("rave"), hint: tch("raveHint"), onPick: () => setAddingMailbox(true) },
  ];
  // The demo connects nowhere; its addresses can still be added, as with the overview's button.
  const choices = demo ? offered.map((c) => (c.id === "rave" || c.id === "address" ? c : { ...c, disabled: true })) : offered;
  const chooserNotes: Partial<Record<ChoiceGroup, ReactNode>> = {};
  if (chat.available && chat.bridges.length > 0) {
    chooserNotes.chat = <MoreNetworks have={chat.bridges.flatMap((b) => [b.id.toLowerCase(), bridgeNetwork(b)])} highlight={pickAt} />;
  } else if (!chat.available && chatState?.mode && !demo) {
    // Chat is set up on the server but off for this user (or without bridges).
    chooserNotes.chat = (
      <button
        type="button"
        className="underline underline-offset-2 hover:text-foreground"
        onClick={() => {
          setChoosing(false);
          useUiStore.getState().setSettingsTab("chat");
        }}
      >
        {chatState.connected ? tch("chatNoBridges") : tch("chatOff")}
      </button>
    );
  }

  const connectedRow = (a: ConnectedAccount): AccountRow => ({
    key: a.key,
    tone: accountTone(a, ctx, demo),
    kinds: connectedKinds(a),
    node: <AccountCard account={a} ctx={ctx} open={cardsOpen.isOpen(a.key)} onToggle={() => cardsOpen.toggle(a.key)} />,
  });
  // Every account as a row; those that need the user first.
  const accountRows = sortRows([
    {
      key: MAILBOX_KEY,
      tone: "ok" as const,
      kinds: ["mail" as const],
      node: (
        <MailboxCard identities={mailboxIdentities} open={cardsOpen.isOpen(MAILBOX_KEY)} onToggle={() => cardsOpen.toggle(MAILBOX_KEY)} smtpDefault={smtpDefault} />
      ),
    },
    ...accounts.filter((a) => a.mail).map(connectedRow),
    // After the mail accounts, the servers their addresses send through (no status of their own).
    ...servers.map((s) => ({
      key: s.key,
      tone: "ok" as const,
      kinds: ["sending" as const],
      node: <OutgoingServerCard server={s} open={cardsOpen.isOpen(s.key)} onToggle={() => cardsOpen.toggle(s.key)} />,
    })),
    // Google accounts without mail (calendars, contacts, tasks).
    ...accounts.filter((a) => !a.mail).map(connectedRow),
    ...caldavAccounts.map((a) => ({
      key: `caldav-${a.id}`,
      tone: caldavTone(a),
      kinds: caldavKinds(a),
      node: <CalDavAccountCard account={a} open={cardsOpen.isOpen(`caldav-${a.id}`)} onToggle={() => cardsOpen.toggle(`caldav-${a.id}`)} />,
    })),
    ...chat.cards.map((c) => ({
      key: c.key,
      tone: chatRowTone(c.bridge, c.login),
      kinds: ["chat" as const],
      node: (
        <ChatAccountCard
          bridge={c.bridge}
          login={c.login}
          open={cardsOpen.isOpen(c.key)}
          onToggle={() => cardsOpen.toggle(c.key)}
          onRemove={chatRemoval.start}
        />
      ),
    })),
    ...(immichAccount
      ? [
          {
            key: "immich",
            tone: immichTone(immich.data?.problem ?? null),
            kinds: ["photos" as const],
            node: <ImmichCard account={immichAccount} problem={immich.data?.problem ?? null} open={cardsOpen.isOpen("immich")} onToggle={() => cardsOpen.toggle("immich")} />,
          },
        ]
      : []),
  ]);

  // A long list gets a filter (kept in the page's query, so the feature tabs' links can open it filtered);
  // a list opened filtered keeps it, to be turned off.
  const filter = filterChoices(accountRows, showOfQuery(settingsQuery));
  const shownRows = filterRows(accountRows, filter.show);
  const filterOn = accountRows.length > LIST_FILTER_FROM || filter.show !== "all";
  const showLabel = (v: AccountsShow) =>
    v === "all" ? t("filterAll") : v === "attention" ? t("filterAttention", { count: filter.attention }) : v === "sending" ? t("chipSending") : t(`parts.${v}`);

  const nothingYet = accounts.length === 0 && servers.length === 0 && caldavAccounts.length === 0 && !immichAccount && chat.cards.length === 0;

  return (
    <SettingsPage
      title={t("title")}
      description={t("description")}
      actions={
        <Button type="button" onClick={() => setChoosing(true)} data-testid="accounts-add">
          <Plus className="size-4" />
          {t("add")}
        </Button>
      }
    >
      {demo && (
        <p role="note" data-testid="demo-accounts-intro" className="rounded-lg border border-border bg-muted/40 px-4 py-3 text-sm text-muted-foreground">
          {td("accountsIntro")}
        </p>
      )}
      {exportNotice.exportedAt != null && (
        <div role="status" className="flex flex-wrap items-center gap-3 rounded-lg border border-amber-500/30 bg-amber-500/10 p-4">
          <Download className="size-4 shrink-0 text-amber-700 dark:text-amber-400" />
          <p className="min-w-48 flex-1 text-sm">{tm("exportNotice", { date: formatDate(exportNotice.exportedAt) })}</p>
          <Button variant="outline" size="sm" disabled={exportNotice.dismissing} onClick={exportNotice.dismiss}>
            {tm("exportNoticeDismiss")}
          </Button>
        </div>
      )}
      {fetch.isError && fetchEnabled && <p className="text-sm text-destructive">{t("loadFailed")}</p>}
      {adding && <AddAccountForm ctx={ctx} mail={adding.mail} jmap={adding.jmap} onDone={() => setAdding(null)} />}

      <SettingsSection
        id="setting-connected-accounts"
        title={t("connected")}
        description={t("connectedDescription")}
        card={false}
        actions={
          filterOn && (
            <SegmentedControl
              ariaLabel={t("filterLabel")}
              value={filter.show}
              options={filter.choices.map((v) => ({ value: v, label: showLabel(v) }))}
              onChange={(v) => useUiStore.getState().setSettingsTabQuery("accounts", accountsQuery(v))}
            />
          )
        }
      >
        <div className="space-y-4">
          {shownRows.map((r) => (
            <Fragment key={r.key}>{r.node}</Fragment>
          ))}
          {nothingYet && <div className="rounded-xl border border-dashed border-border p-6 text-center text-sm text-muted-foreground">{t("none")}</div>}
          {chat.failed && <p className="text-sm text-destructive">{tchat("loadFailed")}</p>}
        </div>
      </SettingsSection>

      <CalendarSubscriptions add={false} />

      <FeatureImportExport feature="mail" />

      <SettingsSection
        id={OVERVIEW_ID}
        title={t("overview")}
        description={t("overviewDescription")}
        card={false}
        actions={
          !addingAddress && (
            <Button type="button" variant="outline" size="sm" onClick={chooseAt("address")} data-testid="overview-add-address">
              <Plus className="size-4" />
              {tm("addAddress")}
            </Button>
          )
        }
      >
        <AccountsOverview rows={rows} receiveOptions={receiveOptions} adding={addingAddress} onAddDone={() => setAddingAddress(null)} />
      </SettingsSection>

      {choosing && (
        <AddChooser
          title={tch("title")}
          description={tch("description")}
          groups={ACCOUNT_GROUPS.map((g) => ({ id: g, label: tch(`group.${g}`) }))}
          choices={choices}
          notes={chooserNotes}
          focus={pickAt}
          intro={demo ? <p className="rounded-md bg-muted/60 px-3 py-2 text-xs text-muted-foreground">{td("lockedServers")}</p> : undefined}
          onClose={() => {
            setChoosing(false);
            setPickAt(null);
          }}
        />
      )}
      <CalDavDialog />
      <ImmichDialog allowsPrivate={immich.data?.allows_private ?? false} />
      <BridgeLoginHost />
      {chatRemoval.dialog}
      <AddAccountModal open={addingMailbox} onClose={() => setAddingMailbox(false)} />
    </SettingsPage>
  );
}
