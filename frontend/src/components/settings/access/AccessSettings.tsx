"use client";

import { useState, type FormEvent, type ReactNode } from "react";
import { Bot, CalendarDays, HardDrive, Home, KeyRound, Plug, Plus, Webhook, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  ACCESS_KINDS,
  MCP_SCOPES,
  accessKind,
  isCaldavToken,
  isCarddavToken,
  isWebdavToken,
  useAppTokens,
  useRevokeAppToken,
  useTokenSharedMailboxes,
  useUpdateAppToken,
  widensExpiry,
  widensScopes,
  widensShared,
  type AccessKind,
  type AppToken,
  type CreatedAppToken,
  type McpScope,
  type TokenChange,
} from "@/hooks/useAppTokens";
import { useChatAvailable } from "@/hooks/useChat";
import { useFilesEnabled } from "@/hooks/useFiles";
import { useNotebookEnabled } from "@/hooks/useNotebook";
import { useServerCapability } from "@/hooks/usePgp";
import { reauthenticateSecurity, useAccessReauthStore } from "@/hooks/useReauth";
import { useSettingsRequirements } from "@/hooks/useSettingsRequirements";
import { ApiRequestError } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { isNativeApp } from "@/lib/nativeBridge";
import { cn } from "@/lib/utils";
import { focusSettingsTarget } from "@/lib/settingsTarget";
import { confirmDialog } from "@/components/shared/ConfirmDialog";
import { formatAgo, formatDate, formatDateTime } from "../format";
import { ReauthPrompt } from "../ReauthDialog";
import { LIST_FILTER_FROM, SegmentedControl, SettingsLoading, SettingsPage, SettingsSection } from "../SettingsUi";
import { AgentAuditSection, AgentSetupSection, CopyButton, ScopeChips, ScopeFields, SharedChips, SharedMailboxFields, mcpEndpoint, offeredScopes, scopesOf } from "./agents";
import { AgentForm, BadgeForm, CaldavForm, WebdavForm, type GiveKind } from "./AccessForms";
import { CaldavHowTo, CopyField, WebdavHowTo, caldavUrl, raveUrl, webdavUrl } from "./dav";
import { ExpiryField, expiryAt, expiryOf, type Expiry } from "./ExpiryField";
import { WebhooksSection } from "../WebhooksSettings";
import { HOME_ASSISTANT_TARGET, HomeAssistantSection } from "./homeassistant";
import { AddChooser, type AddChoice } from "../accounts/AddChooser";

/** More rows than this: a filter by kind above the list. */

const ICONS: Record<AccessKind, LucideIcon> = { agent: Bot, connection: Plug, caldav: CalendarDays, webdav: HardDrive, badge: KeyRound };

/** The groups of Give access…: who or what gets in, and the webhooks that send out. */
type GiveGroup = "agents" | "apps" | "unread" | "out";
const GIVE_GROUPS: GiveGroup[] = ["agents", "apps", "unread", "out"];
const GIVE_GROUP_OF: Record<GiveKind | "webhook", GiveGroup> = { agent: "agents", caldav: "apps", webdav: "apps", badge: "unread", webhook: "out" };

const GIVE_ICONS: Record<GiveKind, ReactNode> = {
  agent: <Bot className="size-5" />,
  caldav: <CalendarDays className="size-5" />,
  webdav: <HardDrive className="size-5" />,
  badge: <KeyRound className="size-5" />,
};

/** The element id of a Give access… choice (and with none, of the chooser). */
export const giveTargetId = (choice?: string) => (choice ? `setting-give-${choice}` : "setting-give");

/** Most recently used first; one never used counts from when it was made. */
export function byLastUse(a: AppToken, b: AppToken): number {
  return (b.last_used_at ?? b.created_at) - (a.last_used_at ?? a.created_at) || b.created_at - a.created_at;
}

/** Asked for when an app password is made, or a token gets more (mounted only while asking). */
function AccessReauthDialog() {
  const t = useTranslations("settings.access");
  const open = useAccessReauthStore((s) => s.pending !== null);
  if (!open) return null;
  return (
    <ReauthPrompt
      store={useAccessReauthStore}
      reauthenticate={reauthenticateSecurity}
      title={t("reauthTitle")}
      description={t("reauthDescription")}
      idPrefix="access-reauth"
    />
  );
}

/**
 * Settings → Apps & access: everything that gets into the user's Rave without
 * their password, in one list (AI agents' tokens, apps connected by signing
 * in, app passwords for calendars and Files, unread-count tokens), each with
 * when it was made, last used and stops working. "Give access" asks what for
 * and shows only that kind's form; a token is shown once, the server keeps a
 * hash. Webhooks (once a tab of their own) are a section below the list: they
 * send out rather than let in, as the section says.
 */
export function AccessSettings() {
  const t = useTranslations("settings.access");
  const ta = useTranslations("settings.agents");
  const has = useSettingsRequirements();
  const mcp = useServerCapability("mcp", false);
  const mcpOauth = useServerCapability("mcp_oauth", false);
  const webdav = useServerCapability("files_webdav", false);
  const caldav = useServerCapability("calendar_dav", false);
  const carddav = useServerCapability("contacts_dav", false);
  const tokens = useAppTokens();
  const revoke = useRevokeAppToken();
  const [giving, setGiving] = useState<GiveKind | null>(null);
  const [choosing, setChoosing] = useState(false);
  // Picking Webhook opens the webhooks section's form (a new number each time).
  const [hookRequest, setHookRequest] = useState(0);
  const [created, setCreated] = useState<{ token: CreatedAppToken; kind: GiveKind } | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [filter, setFilter] = useState<AccessKind | "all">("all");

  // One choice for a phone's calendars and contacts (CalDAV, CardDAV), whichever the server offers.
  const offered: GiveKind[] = [...(caldav || carddav ? (["caldav"] as const) : []), ...(webdav ? (["webdav"] as const) : []), ...(mcp ? (["agent"] as const) : []), "badge"];
  const rows = [...(tokens.data ?? [])].sort(byLastUse);
  const kindsHere = ACCESS_KINDS.filter((k) => rows.some((r) => accessKind(r) === k));
  const shown = filter === "all" ? rows : rows.filter((r) => accessKind(r) === filter);

  const onCreated = (token: CreatedAppToken, kind: GiveKind) => {
    setCreated({ token, kind });
    setGiving(null);
  };

  const remove = async (token: AppToken) => {
    const message = accessKind(token) === "connection" ? ta("confirmDisconnect", { name: token.name }) : t("confirmRevoke", { name: token.name });
    if (!(await confirmDialog({ message, confirmLabel: t("revoke"), destructive: true }))) return;
    revoke.mutate(token.id, {
      onSuccess: () => toast.success(t("revoked")),
      onError: (err) => toast.error(t("revokeFailed", { error: err.message })),
    });
  };

  // The same chooser as Accounts' + Add: what it is for, grouped.
  const choices: AddChoice<GiveGroup>[] = [
    ...offered.map((kind) => ({
      id: kind,
      group: GIVE_GROUP_OF[kind],
      icon: GIVE_ICONS[kind],
      label: t(`choose.${kind}`),
      hint: kind === "badge" && isNativeApp() ? t("choose.badgeHintApp") : t(`choose.${kind}Hint`),
      onPick: () => {
        setGiving(kind);
        focusSettingsTarget("setting-give-form");
      },
    })),
    // Home Assistant signs in with a client ID and secret made in its section.
    ...(mcp && mcpOauth
      ? [
          {
            id: "homeassistant",
            group: "agents" as const,
            icon: <Home className="size-5" />,
            label: t("choose.homeAssistant"),
            hint: t("choose.homeAssistantHint"),
            onPick: () => focusSettingsTarget(HOME_ASSISTANT_TARGET),
          },
        ]
      : []),
    ...(has("webhooks")
      ? [
          {
            id: "webhook",
            group: "out" as const,
            icon: <Webhook className="size-5" />,
            label: t("choose.webhook"),
            hint: t("choose.webhookHint"),
            onPick: () => {
              setHookRequest((n) => n + 1);
              focusSettingsTarget("setting-webhooks");
            },
          },
        ]
      : []),
  ];

  const giveButton = giving === null && (
    <Button variant="outline" size="sm" onClick={() => setChoosing(true)} data-testid="give-access">
      <Plus className="size-4" />
      {t("give")}
    </Button>
  );

  return (
    <SettingsPage
      title={t("title")}
      description={
        <>
          {t("description")}
          {has("webhooks") && (
            <>
              {" "}
              <button type="button" className="underline underline-offset-2 hover:text-foreground" onClick={() => focusSettingsTarget("setting-webhooks")}>
                {t("webhooksLink")}
              </button>
            </>
          )}
        </>
      }
      actions={giveButton}
    >
      {giving !== null && (
        <SettingsSection id="setting-give-form" title={t(`choose.${giving}`)}>
          {giving === "badge" && <BadgeForm onCreated={onCreated} onCancel={() => setGiving(null)} />}
          {giving === "webdav" && <WebdavForm onCreated={onCreated} onCancel={() => setGiving(null)} />}
          {giving === "caldav" && <CaldavForm onCreated={onCreated} onCancel={() => setGiving(null)} />}
          {giving === "agent" && <AgentForm onCreated={onCreated} onCancel={() => setGiving(null)} />}
        </SettingsSection>
      )}
      {created && <CreatedPanel token={created.token} kind={created.kind} onDone={() => setCreated(null)} />}

      <SettingsSection
        id="setting-access"
        title={t("listTitle")}
        description={t("listDescription")}
        actions={
          rows.length > LIST_FILTER_FROM && (
            <SegmentedControl
              ariaLabel={t("filterLabel")}
              value={filter}
              options={[{ value: "all" as const, label: t("filterAll") }, ...kindsHere.map((k) => ({ value: k, label: t(`kinds.${k}`) }))]}
              onChange={setFilter}
            />
          )
        }
      >
        {tokens.isLoading && (
          <div className="p-4">
            <SettingsLoading label={t("loading")} />
          </div>
        )}
        {tokens.isError && <p className="p-4 text-sm text-destructive">{t("loadFailed")}</p>}
        {tokens.data?.length === 0 && <p className="p-4 text-sm text-muted-foreground">{t("none")}</p>}
        {shown.map((token) => (
          <AccessRow
            key={token.id}
            token={token}
            editing={editing === token.id}
            onEdit={() => setEditing(token.id)}
            onDone={() => setEditing(null)}
            onRevoke={() => void remove(token)}
            revoking={revoke.isPending && revoke.variables === token.id}
          />
        ))}
      </SettingsSection>

      {has("webhooks") && <WebhooksSection addRequest={hookRequest} />}

      <SettingsSection id="setting-access-addresses" title={t("addressesTitle")} description={t("addressesDescription")}>
        {caldav && <AddressRow id="setting-calendar-dav" label={t("calendarsAddress")} value={caldavUrl()} testId="caldav-url" />}
        {carddav && <AddressRow id="setting-contacts-dav" label={t("contactsAddress")} value={caldavUrl()} testId="carddav-url" />}
        {webdav && <AddressRow id="setting-files-webdav" label={t("kinds.webdav")} value={webdavUrl()} testId="webdav-url" />}
        {mcp && <AddressRow id="setting-mcp-endpoint" label={ta("endpoint")} hint={ta("endpointHint")} value={mcpEndpoint()} testId="mcp-endpoint" />}
        <AddressRow id="setting-app-tokens" label={t("kinds.badge")} hint={t("badgeAddressHint")} value={raveUrl() || "/"} testId="rave-url" />
      </SettingsSection>

      {mcp && <AgentSetupSection token={created?.kind === "agent" ? created.token.token : null} />}
      {mcp && (
        <HomeAssistantSection
          onAppPassword={
            caldav
              ? () => {
                  setGiving("caldav");
                  focusSettingsTarget("setting-give-form");
                }
              : undefined
          }
        />
      )}
      {mcp && <AgentAuditSection enabled />}
      {choosing && (
        <AddChooser
          title={t("chooseTitle")}
          description={t("chooseDescription")}
          groups={GIVE_GROUPS.map((g) => ({ id: g, label: t(`group.${g}`) }))}
          choices={choices}
          targetId={giveTargetId}
          testId="give-chooser"
          onClose={() => setChoosing(false)}
        />
      )}
      <AccessReauthDialog />
    </SettingsPage>
  );
}

/** What a phone's app password reaches: calendars, contacts, Files. */
function phoneParts(scope: string, labels: { calendars: string; contacts: string; files: string }): string[] {
  return [
    ...(isCaldavToken(scope) ? [labels.calendars] : []),
    ...(isCarddavToken(scope) ? [labels.contacts] : []),
    ...(isWebdavToken(scope) ? [labels.files] : []),
  ];
}

function AddressRow({ id, label, hint, value, testId }: { id: string; label: string; hint?: string; value: string; testId: string }) {
  return (
    <div id={id} className="scroll-mt-6 space-y-1.5 p-4">
      <div className="text-sm font-medium">{label}</div>
      {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
      <div className="flex items-center gap-2">
        <code className="min-w-0 flex-1 select-all break-all rounded-md border border-border bg-muted px-2 py-1 font-mono text-xs" data-testid={testId}>
          {value}
        </code>
        <CopyButton text={value} label={label} />
      </div>
    </div>
  );
}

/** The new token or app password, shown once, with what to do with it. */
function CreatedPanel({ token, kind, onDone }: { token: CreatedAppToken; kind: GiveKind; onDone: () => void }) {
  const t = useTranslations("settings.access");
  const tc = useTranslations("common");
  const ta = useTranslations("settings.agents");
  const tb = useTranslations("settings.appTokens");
  const tw = useTranslations("settings.webdav");
  const tcal = useTranslations("settings.caldav");
  const testId = { agent: "new-mcp-token", badge: "new-app-token", webdav: "new-webdav-password", caldav: "new-caldav-password" }[kind];
  return (
    <SettingsSection title={t("createdTitle", { name: token.name })}>
      <div className="space-y-3 p-4" data-testid={testId}>
        {kind === "agent" && (
          <>
            <p className="text-sm">{ta("createdFor", { name: token.name })}</p>
            <div className="flex items-center gap-2">
              <code className="min-w-0 flex-1 select-all break-all rounded-md border border-border bg-muted px-3 py-2 font-mono text-sm">{token.token}</code>
              <CopyButton text={token.token} label={ta("tokenLabel")} />
            </div>
          </>
        )}
        {kind === "badge" && (
          <>
            <p className="text-sm">{tb("createdFor", { name: token.name })}</p>
            <div className="flex items-center gap-2">
              <code className="min-w-0 flex-1 select-all break-all rounded-md border border-border bg-muted px-3 py-2 font-mono text-sm">{token.token}</code>
              <CopyButton text={token.token} label={tb("name")} />
            </div>
          </>
        )}
        {kind === "webdav" && (
          <>
            <WebdavHowTo login={token.login} />
            <CopyField label={tw("passwordFor", { name: token.name })} value={token.token} testId="webdav-password" />
          </>
        )}
        {kind === "caldav" && (
          <>
            <CaldavHowTo login={token.login} />
            <CopyField label={tcal("passwordFor", { name: token.name })} value={token.token} testId="caldav-password" />
          </>
        )}
        <p role="note" className="rounded-md bg-amber-500/10 px-3 py-2 text-xs text-amber-700 dark:text-amber-400">
          {kind === "webdav" ? tw("shownOnce") : kind === "caldav" ? tcal("shownOnce") : ta("shownOnce")}
        </p>
        <div className="flex justify-end">
          <Button size="sm" onClick={onDone}>
            {tc("done")}
          </Button>
        </div>
      </div>
    </SettingsSection>
  );
}

/** One thing with access: what it is, when made and used, when it stops; Edit and Revoke. */
function AccessRow({
  token,
  editing,
  onEdit,
  onDone,
  onRevoke,
  revoking,
}: {
  token: AppToken;
  editing: boolean;
  onEdit: () => void;
  onDone: () => void;
  onRevoke: () => void;
  revoking: boolean;
}) {
  const t = useTranslations("settings.access");
  const ta = useTranslations("settings.agents");
  const tw = useTranslations("settings.webdav");
  const tcal = useTranslations("settings.caldav");
  const kind = accessKind(token);
  const Icon = ICONS[kind];
  const [shownAt] = useState(() => Date.now() / 1000);
  const ended = token.expires_at != null && token.expires_at <= shownAt;
  const idleText = kind === "webdav" ? tw("expired") : kind === "caldav" ? tcal("expired") : ta("expired");
  const sharedIds = token.shared_mailboxes ?? [];
  const sharedMailboxes = useTokenSharedMailboxes(sharedIds.length > 0).data ?? [];
  return (
    <div data-testid="access-row" data-kind={kind}>
      <div className="flex items-center gap-3 p-4">
        <div className="rounded-md bg-muted p-1.5 text-muted-foreground">
          <Icon className="size-4" />
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
            <span className="truncate text-sm font-medium">{token.name}</span>
            <span className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-[11px] text-muted-foreground" data-testid="access-kind">
              {t(`kinds.${kind}`)}
            </span>
          </div>
          {(kind === "agent" || kind === "connection") && <ScopeChips scope={token.scope} />}
          {(kind === "agent" || kind === "connection") && <SharedChips ids={sharedIds} mailboxes={sharedMailboxes} />}
          <p className="mt-1 text-xs text-muted-foreground">
            {t("created", { time: formatDateTime(token.created_at) })}
            {" · "}
            {token.last_used_at ? t("lastUsed", { ago: formatAgo(token.last_used_at).toLocaleLowerCase() }) : t("neverUsed")}
            {token.expires_at != null && !ended && (
              <span data-testid="access-expires">
                {" · "}
                {t("expires", { date: formatDate(token.expires_at) })}
              </span>
            )}
            {kind === "caldav" && ` · ${phoneParts(token.scope, { calendars: tcal("calendarsShort"), contacts: tcal("contactsShort"), files: tcal("alsoFiles") }).join(", ")}`}
          </p>
          {token.expired && (
            <p className="mt-1 text-xs text-destructive" data-testid="access-expired">
              {ended ? t("ended", { date: formatDate(token.expires_at as number) }) : idleText}
            </p>
          )}
        </div>
        {!editing && (
          <Button variant="outline" size="sm" onClick={onEdit} aria-label={t("editNamed", { name: token.name })}>
            {t("edit")}
          </Button>
        )}
        <Button variant="outline" size="sm" onClick={onRevoke} disabled={revoking} aria-label={t("revokeNamed", { name: token.name })}>
          {t("revoke")}
        </Button>
      </div>
      {editing && <EditForm token={token} kind={kind} onDone={onDone} />}
    </div>
  );
}

/** Edit what this kind has: an agent's (or connection's) permissions, and any token's name and end date. */
function EditForm({ token, kind, onDone }: { token: AppToken; kind: AccessKind; onDone: () => void }) {
  const t = useTranslations("settings.access");
  const tc = useTranslations("common");
  const update = useUpdateAppToken();
  const agent = kind === "agent" || kind === "connection";
  const offered = offeredScopes(useChatAvailable(), useFilesEnabled(), useNotebookEnabled());
  // A scope the token has stays offered (to untick) even where it is no longer offered for new tokens.
  const editOffered = MCP_SCOPES.filter((s) => offered.includes(s) || scopesOf(token.scope).includes(s));
  const [name, setName] = useState(token.name);
  const [scopes, setScopes] = useState<McpScope[]>(scopesOf(token.scope));
  const sharedMailboxes = useTokenSharedMailboxes(agent).data ?? [];
  const [shared, setShared] = useState<number[]>(token.shared_mailboxes ?? []);
  const [expiry, setExpiry] = useState<Expiry>(expiryOf(token.expires_at));
  // The date is sent only once touched: a token made "in 30 days" ends at that hour, not at the end of the day shown.
  const [expiryTouched, setExpiryTouched] = useState(false);
  const toggle = (s: McpScope) => setScopes((cur) => (cur.includes(s) ? cur.filter((x) => x !== s) : [...cur, s]));
  const at = expiryAt(expiry);

  const change: TokenChange = { id: token.id };
  if (name.trim() && name.trim() !== token.name) change.name = name.trim();
  const ordered = MCP_SCOPES.filter((s) => scopes.includes(s));
  if (agent && ordered.join(" ") !== scopesOf(token.scope).join(" ")) change.scopes = ordered;
  const sortedShared = [...shared].sort((a, b) => a - b);
  if (agent && sortedShared.join(",") !== [...(token.shared_mailboxes ?? [])].sort((a, b) => a - b).join(",")) change.shared_mailboxes = sortedShared;
  if (expiryTouched && at !== undefined && at !== (token.expires_at ?? null)) change.expires_at = at;
  const widens =
    (change.scopes !== undefined && widensScopes(token.scope, change.scopes)) ||
    (change.expires_at !== undefined && widensExpiry(token.expires_at, change.expires_at)) ||
    (change.shared_mailboxes !== undefined && widensShared(token.shared_mailboxes, change.shared_mailboxes));
  const valid = !!name.trim() && (!agent || scopes.length > 0) && (!expiryTouched || at !== undefined);

  const save = (e: FormEvent) => {
    e.preventDefault();
    if (!valid) return;
    if (Object.keys(change).length === 1) return onDone();
    update.mutate(change, {
      onSuccess: () => {
        toast.success(t("updated"));
        onDone();
      },
      onError: (err) => {
        // The re-authentication was cancelled: nothing changed, the form stays open.
        if (err instanceof ApiRequestError && err.code === "REAUTH_REQUIRED") return;
        toast.error(t("updateFailed", { error: err.message }));
      },
    });
  };

  return (
    <form onSubmit={save} className={cn("space-y-4 px-4 pb-4")} data-testid="access-edit-form">
      <Input value={name} onChange={(e) => setName(e.target.value)} aria-label={t("name")} maxLength={64} />
      {agent && <ScopeFields offered={editOffered} scopes={scopes} toggle={toggle} />}
      {agent && <SharedMailboxFields mailboxes={sharedMailboxes} ticked={shared} onChange={setShared} />}
      <ExpiryField
        idPrefix={`edit-${token.id}`}
        value={expiry}
        onChange={(e) => {
          setExpiry(e);
          setExpiryTouched(true);
        }}
        neverHint={kind !== "badge"}
      />
      {widens && <p className="text-xs text-muted-foreground">{t("widenNote")}</p>}
      <div className="flex gap-2">
        <Button type="submit" size="sm" disabled={!valid || update.isPending}>
          {tc("save")}
        </Button>
        <Button type="button" variant="outline" size="sm" onClick={onDone}>
          {tc("cancel")}
        </Button>
      </div>
    </form>
  );
}
