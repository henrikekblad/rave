"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPatch, apiPost } from "@/lib/api";
import { useAccessReauthStore, withReauth } from "@/hooks/useReauth";
import { useAuthStore } from "@/stores/useAuthStore";

/**
 * What a token is for (Settings → Apps & access): an AI agent's token, an app
 * that connected by signing in (OAuth), a phone's app password for calendars,
 * contacts or both (maybe Files too; `caldav`), a Files app password, or a
 * token that reads only the unread count.
 */
export type AccessKind = "agent" | "connection" | "caldav" | "webdav" | "badge";
export const ACCESS_KINDS: readonly AccessKind[] = ["agent", "connection", "caldav", "webdav", "badge"];

/** An app token as listed (the token itself is only in the create response). */
export interface AppToken {
  id: string;
  name: string;
  scope: string;
  /** Sent by servers since Apps & access; older answers are told apart by scope ([`accessKind`]). */
  kind?: AccessKind;
  /** Unix seconds. */
  created_at: number;
  last_used_at: number | null;
  /** When it stops working (Unix seconds); null or absent: never. */
  expires_at?: number | null;
  /** It no longer works: past `expires_at`, or unused too long (agent tokens 90 days, app passwords the server's limit). */
  expired?: boolean;
  /** A connection an app made by signing in with OAuth (claude.ai): no token to copy; revoking disconnects it. */
  oauth?: boolean;
  /** An agent token's (or connection's): the shared mailboxes ticked on it (it reaches those that allow agents). */
  shared_mailboxes?: number[];
}

/** A shared mailbox the user is a member of, as Apps & access offers it to agent tokens. */
export interface TokenSharedMailbox {
  id: number;
  name: string;
  address: string;
  /** The user's role: an agent never does more there. */
  role: "read" | "send";
  /** An administrator lets members' agents reach it; only then can it be ticked. */
  agents_allowed: boolean;
}

/** The shared mailboxes the user may tick on an agent token (none: the option is not shown). */
export function useTokenSharedMailboxes(enabled = true) {
  const account = useAuthStore((s) => s.activeAccountId);
  return useQuery({
    queryKey: ["app-tokens", account, "shared-mailboxes"],
    queryFn: () => apiGet<{ mailboxes: TokenSharedMailbox[] }>("/tokens/shared-mailboxes").then((r) => r.mailboxes),
    enabled: !!account && enabled,
  });
}

export interface CreatedAppToken extends AppToken {
  /** `rave_<id>_<secret>`: shown once, the server keeps only a hash. */
  token: string;
  /** The user name a WebDAV client signs in with (the Rave login). */
  login?: string;
}

/** The scope of WebDAV app passwords (Files on your computer, `/dav/files/`). */
export const WEBDAV_SCOPE = "files:webdav";

/** Whether a token is a WebDAV app password. */
export function isWebdavToken(scope: string): boolean {
  return scope.split(/\s+/).includes(WEBDAV_SCOPE);
}

/** The scope of calendar app passwords (Calendars on your phone, CalDAV at `/dav/`). */
export const CALDAV_SCOPE = "calendar:dav";

/** Whether a token is a calendar app password (alone or together with Files). */
export function isCaldavToken(scope: string): boolean {
  return scope.split(/\s+/).includes(CALDAV_SCOPE);
}

/** The scope of contacts app passwords (Contacts on your phone, CardDAV at `/dav/`). */
export const CARDDAV_SCOPE = "contacts:dav";

/** Whether a token is a contacts app password (alone or with calendars or Files). */
export function isCarddavToken(scope: string): boolean {
  return scope.split(/\s+/).includes(CARDDAV_SCOPE);
}

/**
 * The scopes of MCP tokens (Settings → AI agents); see docs/mcp.md. The chat
 * scopes are offered only when the server offers the user chat, the Files
 * scope only when the server has Files; the server refuses them otherwise.
 */
export const MCP_SCOPES = [
  "mail.read",
  "mail.draft",
  "mail.organize",
  "mail.send",
  "calendar.read",
  "calendar.write",
  "tasks.read",
  "tasks.write",
  "contacts.read",
  "contacts.write",
  "settings.read",
  "filters.write",
  "files.read",
  "files.write",
  "notes.read",
  "notes.write",
  "chat.read",
  "chat.send",
] as const;
export type McpScope = (typeof MCP_SCOPES)[number];

/** Message keys of the scopes (settings.agents.scopes.*). */
export const SCOPE_KEYS = {
  "mail.read": "mailRead",
  "mail.draft": "mailDraft",
  "mail.organize": "mailOrganize",
  "mail.send": "mailSend",
  "calendar.read": "calendarRead",
  "calendar.write": "calendarWrite",
  "tasks.read": "tasksRead",
  "tasks.write": "tasksWrite",
  "contacts.read": "contactsRead",
  "contacts.write": "contactsWrite",
  "settings.read": "settingsRead",
  "filters.write": "filtersWrite",
  "files.read": "filesRead",
  "files.write": "filesWrite",
  "notes.read": "notesRead",
  "notes.write": "notesWrite",
  "chat.read": "chatRead",
  "chat.send": "chatSend",
} as const satisfies Record<McpScope, string>;

/** Scopes that send something in the user's name (marked in amber, with a warning). */
export const SENDING: readonly McpScope[] = ["mail.send", "chat.send"];

/** Whether a token is an AI agent's (MCP scopes) rather than a badge token. */
export function isMcpToken(scope: string): boolean {
  return scope.split(/\s+/).some((s) => (MCP_SCOPES as readonly string[]).includes(s));
}

/** What a token is for, from the server's `kind` or else its scope. */
export function accessKind(token: Pick<AppToken, "kind" | "scope" | "oauth">): AccessKind {
  if (token.kind) return token.kind;
  if (token.oauth) return "connection";
  if (isMcpToken(token.scope)) return "agent";
  if (isCaldavToken(token.scope) || isCarddavToken(token.scope)) return "caldav";
  if (isWebdavToken(token.scope)) return "webdav";
  return "badge";
}

/**
 * Everything that gets in without the password (Settings → Apps & access):
 * agent tokens, OAuth connections, app passwords and badge tokens.
 */
export function useAppTokens(enabled = true) {
  const account = useAuthStore((s) => s.activeAccountId);
  return useQuery({
    queryKey: ["app-tokens", account],
    queryFn: () => apiGet<{ tokens: AppToken[] }>("/tokens").then((r) => r.tokens),
    enabled: !!account && enabled,
  });
}

/** A badge token: reads only the unread count. */
export function useCreateAppToken() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ name, expires_at = null }: { name: string; expires_at?: number | null }) =>
      apiPost<CreatedAppToken>("/tokens", { name, expires_at }),
    onSettled: () => qc.invalidateQueries({ queryKey: ["app-tokens"] }),
  });
}

/**
 * A WebDAV app password for one device. It can change and delete files, so
 * the server wants a recent re-authentication: on REAUTH_REQUIRED the Apps &
 * access reauth dialog asks and the request is sent again.
 */
export function useCreateWebdavPassword() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ name, expires_at = null }: { name: string; expires_at?: number | null }) =>
      withReauth(useAccessReauthStore, () => apiPost<CreatedAppToken>("/tokens", { name, scope: WEBDAV_SCOPE, expires_at })),
    onSettled: () => qc.invalidateQueries({ queryKey: ["app-tokens"] }),
  });
}

/**
 * A phone's app password (one phone, calendar or address-book app): for its
 * calendars (CalDAV), its contacts (CardDAV) or both; `withFiles` lets it
 * reach Files over WebDAV too (one password for DAVx⁵ and a file app). Like a
 * WebDAV password it needs a recent re-authentication.
 */
export function useCreateCaldavPassword() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({
      name,
      calendars = true,
      contacts = false,
      withFiles,
      expires_at = null,
    }: {
      name: string;
      calendars?: boolean;
      contacts?: boolean;
      withFiles: boolean;
      expires_at?: number | null;
    }) =>
      withReauth(useAccessReauthStore, () =>
        apiPost<CreatedAppToken>("/tokens", { name, scope: phoneScope({ calendars, contacts, files: withFiles }), expires_at }),
      ),
    onSettled: () => qc.invalidateQueries({ queryKey: ["app-tokens"] }),
  });
}

/** The scope list of a phone's app password: calendars, contacts and Files as ticked. */
export function phoneScope({ calendars, contacts, files }: { calendars: boolean; contacts: boolean; files: boolean }): string {
  return [files && WEBDAV_SCOPE, calendars && CALDAV_SCOPE, contacts && CARDDAV_SCOPE].filter(Boolean).join(" ");
}

/** An agent token. One that may send (`mail.send`, `chat.send`) or change files (`files.write`) needs a recent re-authentication, as on the OAuth consent (the reauth dialog asks, then it is sent again). */
export function useCreateMcpToken() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ name, scopes, expires_at = null, shared_mailboxes = [] }: { name: string; scopes: McpScope[]; expires_at?: number | null; shared_mailboxes?: number[] }) =>
      withReauth(useAccessReauthStore, () => apiPost<CreatedAppToken>("/tokens", { name, scopes, expires_at, shared_mailboxes })),
    onSettled: () => qc.invalidateQueries({ queryKey: ["app-tokens"] }),
  });
}

/** Whether going from scope list `old` to `next` adds a permission (the server then asks for the password again). */
export function widensScopes(old: string, next: readonly string[]): boolean {
  const had = old.split(/\s+/);
  return next.some((s) => !had.includes(s));
}

/** Whether going from shared mailboxes `old` to `next` adds one (the server then asks for the password again). */
export function widensShared(old: readonly number[] | undefined, next: readonly number[]): boolean {
  return next.some((m) => !(old ?? []).includes(m));
}

/** Whether going from end date `old` to `next` gives longer (a later date, or none): the server then asks for the password again. */
export function widensExpiry(old: number | null | undefined, next: number | null): boolean {
  if (old === null || old === undefined) return false;
  return next === null || next > old;
}

/** A change to a token: an agent's permissions, and any token's name or end date (null: never). */
export interface TokenChange {
  id: string;
  scopes?: McpScope[];
  name?: string;
  expires_at?: number | null;
  /** The shared mailboxes an agent token reaches (all of them; [] none). */
  shared_mailboxes?: number[];
}

/**
 * Change a token. More permissions or a later end date need a recent
 * re-authentication: on REAUTH_REQUIRED the reauth dialog asks and the change
 * is sent again.
 */
export function useUpdateAppToken() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ...change }: TokenChange) =>
      withReauth(useAccessReauthStore, () =>
        apiPatch<{ id: string; scope: string; name: string; expires_at: number | null; shared_mailboxes?: number[] }>(`/tokens/${encodeURIComponent(id)}`, change),
      ),
    onSettled: () => {
      qc.invalidateQueries({ queryKey: ["app-tokens"] });
      qc.invalidateQueries({ queryKey: ["mcp-audit"] });
    },
  });
}

/** One MCP tool call, as the audit log keeps it (no message bodies). */
export interface McpAuditEntry {
  id: number;
  /** Unix seconds. */
  at: number;
  token_id: string;
  token_name: string;
  tool: string;
  /** JSON, strings cut short. */
  args_summary: string;
  /** "limited": refused by the rate limit (one entry a minute, however many). */
  outcome: "ok" | "error" | "limited";
  result_count: number | null;
  error: string | null;
  duration_ms: number;
  /** JSON: where a send or an invitation answer went (addresses, subject, organizer); never a body. */
  detail?: string | null;
}

/** What AI agents did in the last 30 days (newest first). */
export function useMcpAudit(enabled = true) {
  const account = useAuthStore((s) => s.activeAccountId);
  return useQuery({
    queryKey: ["mcp-audit", account],
    queryFn: () => apiGet<{ entries: McpAuditEntry[] }>("/mcp/audit?limit=100").then((r) => r.entries),
    enabled: !!account && enabled,
    refetchInterval: 30_000,
  });
}

export function useRevokeAppToken() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => apiDelete(`/tokens/${encodeURIComponent(id)}`),
    onSettled: () => qc.invalidateQueries({ queryKey: ["app-tokens"] }),
  });
}
