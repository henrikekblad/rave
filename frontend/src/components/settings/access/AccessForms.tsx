"use client";

import { useState, type FormEvent, type ReactNode } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import {
  MCP_SCOPES,
  useCreateAppToken,
  useCreateCaldavPassword,
  useCreateMcpToken,
  useCreateWebdavPassword,
  useTokenSharedMailboxes,
  type CreatedAppToken,
  type McpScope,
} from "@/hooks/useAppTokens";
import { useChatAvailable } from "@/hooks/useChat";
import { useFilesEnabled } from "@/hooks/useFiles";
import { useNotebookEnabled } from "@/hooks/useNotebook";
import { useServerCapability } from "@/hooks/usePgp";
import { ApiRequestError } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { DEFAULT_SCOPES, ScopeFields, SharedMailboxFields, offeredScopes } from "./agents";
import { CaldavHowTo, WebdavHowTo } from "./dav";
import { ExpiryField, NEVER, expiryAt, type Expiry } from "./ExpiryField";

/** What "Give access" can make (connections are made by the app, not here). */
export type GiveKind = "caldav" | "webdav" | "agent" | "badge";

interface FormProps {
  onCreated: (token: CreatedAppToken, kind: GiveKind) => void;
  onCancel: () => void;
}

/** A failed create: said in a toast, except a re-authentication the user cancelled (nothing happened). */
function failed(message: (error: string) => string) {
  return (err: Error) => {
    if (err instanceof ApiRequestError && err.code === "REAUTH_REQUIRED") return;
    toast.error(message(err.message));
  };
}

function FormShell({ testId, onSubmit, canSubmit, pending, onCancel, children }: {
  testId: string;
  onSubmit: () => void;
  canSubmit: boolean;
  pending: boolean;
  onCancel: () => void;
  children: ReactNode;
}) {
  const tc = useTranslations("common");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (canSubmit && !pending) onSubmit();
  };
  return (
    <form onSubmit={submit} className="space-y-4 p-4" data-testid={testId}>
      {children}
      <div className="flex gap-2">
        <Button type="submit" size="sm" disabled={!canSubmit || pending}>
          {tc("create")}
        </Button>
        <Button type="button" variant="outline" size="sm" onClick={onCancel}>
          {tc("cancel")}
        </Button>
      </div>
    </form>
  );
}

function NameInput({ value, onChange, label, placeholder }: { value: string; onChange: (v: string) => void; label: string; placeholder: string }) {
  return (
    <Input autoFocus value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} aria-label={label} maxLength={64} />
  );
}

/** A token for a program that reads only the unread count (the rave-badge script). */
export function BadgeForm({ onCreated, onCancel }: FormProps) {
  const t = useTranslations("settings.appTokens");
  const create = useCreateAppToken();
  const [name, setName] = useState("");
  const [expiry, setExpiry] = useState<Expiry>(NEVER);
  const at = expiryAt(expiry);
  return (
    <FormShell
      testId="badge-token-form"
      canSubmit={!!name.trim() && at !== undefined}
      pending={create.isPending}
      onCancel={onCancel}
      onSubmit={() =>
        create.mutate({ name: name.trim(), expires_at: at ?? null }, { onSuccess: (token) => onCreated(token, "badge"), onError: failed((error) => t("createFailed", { error })) })
      }
    >
      <NameInput value={name} onChange={setName} label={t("name")} placeholder={t("namePlaceholder")} />
      <ExpiryField idPrefix="badge" value={expiry} onChange={setExpiry} />
    </FormShell>
  );
}

/** An app password for opening My files as a drive (WebDAV). */
export function WebdavForm({ onCreated, onCancel }: FormProps) {
  const t = useTranslations("settings.webdav");
  const create = useCreateWebdavPassword();
  const [name, setName] = useState("");
  const [expiry, setExpiry] = useState<Expiry>(NEVER);
  const at = expiryAt(expiry);
  return (
    <FormShell
      testId="webdav-form"
      canSubmit={!!name.trim() && at !== undefined}
      pending={create.isPending}
      onCancel={onCancel}
      onSubmit={() =>
        create.mutate({ name: name.trim(), expires_at: at ?? null }, { onSuccess: (token) => onCreated(token, "webdav"), onError: failed((error) => t("createFailed", { error })) })
      }
    >
      <WebdavHowTo />
      <NameInput value={name} onChange={setName} label={t("name")} placeholder={t("namePlaceholder")} />
      <ExpiryField idPrefix="webdav" value={expiry} onChange={setExpiry} neverHint />
    </FormShell>
  );
}

/** An app password for a phone's or computer's calendar and address-book apps (CalDAV, CardDAV), optionally for Files too. */
export function CaldavForm({ onCreated, onCancel }: FormProps) {
  const t = useTranslations("settings.caldav");
  const files = useServerCapability("files_webdav", false);
  const calendarsOn = useServerCapability("calendar_dav", false);
  const contactsOn = useServerCapability("contacts_dav", false);
  const create = useCreateCaldavPassword();
  const [name, setName] = useState("");
  const [calendars, setCalendars] = useState(true);
  const [contacts, setContacts] = useState(true);
  const [withFiles, setWithFiles] = useState(false);
  const [expiry, setExpiry] = useState<Expiry>(NEVER);
  const at = expiryAt(expiry);
  const reaches = { calendars: calendarsOn && calendars, contacts: contactsOn && contacts };
  return (
    <FormShell
      testId="caldav-form"
      canSubmit={!!name.trim() && at !== undefined && (reaches.calendars || reaches.contacts)}
      pending={create.isPending}
      onCancel={onCancel}
      onSubmit={() =>
        create.mutate(
          { name: name.trim(), ...reaches, withFiles: files && withFiles, expires_at: at ?? null },
          { onSuccess: (token) => onCreated(token, "caldav"), onError: failed((error) => t("createFailed", { error })) },
        )
      }
    >
      <CaldavHowTo />
      <NameInput value={name} onChange={setName} label={t("name")} placeholder={t("namePlaceholder")} />
      {calendarsOn && contactsOn && (
        <>
          <SwitchRow label={t("calendars")} checked={calendars} onChange={setCalendars} />
          <SwitchRow label={t("contacts")} checked={contacts} onChange={setContacts} />
          {!calendars && !contacts && <p className="text-xs text-destructive">{t("pickOne")}</p>}
        </>
      )}
      {files && <SwitchRow label={t("withFiles")} checked={withFiles} onChange={setWithFiles} />}
      <ExpiryField idPrefix="caldav" value={expiry} onChange={setExpiry} neverHint />
    </FormShell>
  );
}

function SwitchRow({ label, checked, onChange }: { label: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <div className="flex items-center gap-2 text-sm">
      <Switch aria-label={label} checked={checked} onChange={onChange} />
      <span aria-hidden>{label}</span>
    </div>
  );
}

/** An AI agent's token (MCP): a name, what it may do, and how long. */
export function AgentForm({ onCreated, onCancel }: FormProps) {
  const t = useTranslations("settings.agents");
  const create = useCreateMcpToken();
  const offered = offeredScopes(useChatAvailable(), useFilesEnabled(), useNotebookEnabled());
  const [name, setName] = useState("");
  const [scopes, setScopes] = useState<McpScope[]>(DEFAULT_SCOPES);
  const [expiry, setExpiry] = useState<Expiry>(NEVER);
  // Shared mailboxes: none unless the user ticks them.
  const sharedMailboxes = useTokenSharedMailboxes().data ?? [];
  const [shared, setShared] = useState<number[]>([]);
  const at = expiryAt(expiry);
  const toggle = (s: McpScope) => setScopes((cur) => (cur.includes(s) ? cur.filter((x) => x !== s) : [...cur, s]));
  return (
    <FormShell
      testId="mcp-token-form"
      canSubmit={!!name.trim() && scopes.length > 0 && at !== undefined}
      pending={create.isPending}
      onCancel={onCancel}
      onSubmit={() =>
        create.mutate(
          { name: name.trim(), scopes: MCP_SCOPES.filter((s) => scopes.includes(s)), expires_at: at ?? null, shared_mailboxes: shared },
          { onSuccess: (token) => onCreated(token, "agent"), onError: failed((error) => t("createFailed", { error })) },
        )
      }
    >
      <p className="text-xs text-muted-foreground">{t("safety")}</p>
      <NameInput value={name} onChange={setName} label={t("name")} placeholder={t("namePlaceholder")} />
      <ScopeFields offered={offered} scopes={scopes} toggle={toggle} />
      <SharedMailboxFields mailboxes={sharedMailboxes} ticked={shared} onChange={setShared} />
      <ExpiryField idPrefix="agent" value={expiry} onChange={setExpiry} neverHint />
    </FormShell>
  );
}
