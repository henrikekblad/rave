"use client";

import { useState } from "react";
import { AlertTriangle, Check, Copy } from "lucide-react";
import { Button } from "@/components/ui/button";
import { MCP_SCOPES, SCOPE_KEYS, SENDING, useMcpAudit, type McpScope, type TokenSharedMailbox } from "@/hooks/useAppTokens";
import { useServerCapability } from "@/hooks/usePgp";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { copyText } from "@/lib/clipboard";
import { formatAgo } from "../format";
import { CheckRow, SettingsBlock, SettingsSection } from "../SettingsUi";

/**
 * The AI agents' (MCP) parts of Settings → Apps & access: the permissions,
 * the setup snippets for the clients people use most, and what agents did.
 */

/**
 * Ticked when the form opens: reading mail, contacts and settings, drafting,
 * and reading the calendar and tasks. Never sending, nor changing the
 * calendar, tasks, contacts or filters, nor chat (personal: family and work
 * chats), nor Files (private documents).
 */
export const DEFAULT_SCOPES: McpScope[] = ["mail.read", "mail.draft", "calendar.read", "tasks.read", "contacts.read", "settings.read"];

/** The scopes offered: the chat ones only when this server has chat, the Files ones only with Files, the notes ones only with Notes. */
export function offeredScopes(chat: boolean, files = false, notes = false): McpScope[] {
  return MCP_SCOPES.filter(
    (s) => (chat || !s.startsWith("chat.")) && (files || !s.startsWith("files.")) && (notes || !s.startsWith("notes.")),
  );
}

/** A token's scopes, in the canonical order. */
export function scopesOf(scope: string): McpScope[] {
  const had = scope.split(/\s+/);
  return MCP_SCOPES.filter((s) => had.includes(s));
}

/** Where AI clients reach this server: `<origin><BASE_PATH>/api/mcp`. */
export function mcpEndpoint(origin: string = typeof window === "undefined" ? "" : window.location.origin): string {
  return `${origin}${process.env.NEXT_PUBLIC_BASE_PATH || ""}/api/mcp`;
}

/** The shell variable the Claude Code snippet reads the token into. */
export const TOKEN_VARIABLE = "RAVE_MCP_TOKEN";

/**
 * Setup snippets for the clients people use most, with the token when there
 * is one. Claude Code's reads the token at a hidden prompt into a shell
 * variable instead: a token typed into the command would stay in the
 * shell's history.
 */
export function setupSnippets(endpoint: string, token: string): { claudeCode: string; claudeDesktop: string; generic: string } {
  return {
    claudeCode: [
      `read -rs ${TOKEN_VARIABLE}`,
      `claude mcp add --transport http rave ${endpoint} --header "Authorization: Bearer $${TOKEN_VARIABLE}"`,
    ].join("\n"),
    claudeDesktop: JSON.stringify(
      {
        mcpServers: {
          rave: {
            command: "npx",
            args: ["-y", "mcp-remote", endpoint, "--header", "Authorization:${AUTH_HEADER}"],
            env: { AUTH_HEADER: `Bearer ${token}` },
          },
        },
      },
      null,
      2,
    ),
    generic: `URL: ${endpoint}\nTransport: Streamable HTTP\nHeader: Authorization: Bearer ${token}`,
  };
}

export function CopyButton({ text, label }: { text: string; label: string }) {
  const tc = useTranslations("common");
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    // On failure the text stays selectable to copy by hand.
    if (!(await copyText(text))) return;
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };
  return (
    <Button variant="outline" size="sm" onClick={copy} aria-label={`${tc("copy")}: ${label}`}>
      {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
      {copied ? tc("copied") : tc("copy")}
    </Button>
  );
}

export function CodeBlock({ code, label }: { code: string; label: string }) {
  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-muted-foreground">{label}</span>
        <CopyButton text={code} label={label} />
      </div>
      <pre className="overflow-x-auto whitespace-pre-wrap break-all rounded-md border border-border bg-muted px-3 py-2 font-mono text-xs">
        {code}
      </pre>
    </div>
  );
}

/** The permission checkboxes, with the warnings for the scopes that send. */
export function ScopeFields({ offered, scopes, toggle }: { offered: McpScope[]; scopes: McpScope[]; toggle: (s: McpScope) => void }) {
  const t = useTranslations("settings.agents");
  const ts = useTranslations("settings.agents.scopes");
  return (
    <>
      <fieldset>
        <legend className="text-sm font-medium">{t("scopesLabel")}</legend>
        <div className="mt-1">
          {offered.map((s) => (
            <CheckRow key={s} checked={scopes.includes(s)} onChange={() => toggle(s)}>
              <span className="block">{ts(SCOPE_KEYS[s])}</span>
              <span className="block text-xs text-muted-foreground">{ts(`${SCOPE_KEYS[s]}Hint`)}</span>
            </CheckRow>
          ))}
        </div>
      </fieldset>
      {scopes.includes("mail.send") && (
        <p role="alert" className="flex items-start gap-2 rounded-md bg-amber-500/10 px-3 py-2 text-xs text-amber-700 dark:text-amber-400">
          <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
          {t("sendWarning")}
        </p>
      )}
      {scopes.includes("chat.send") && (
        <p role="alert" className="flex items-start gap-2 rounded-md bg-amber-500/10 px-3 py-2 text-xs text-amber-700 dark:text-amber-400">
          <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
          {t("chatSendWarning")}
        </p>
      )}
      {scopes.length === 0 && <p className="text-xs text-destructive">{t("noScope")}</p>}
    </>
  );
}

/**
 * Shared mailboxes for an agent token: off by default. Ticked, the agent
 * reaches the mailbox's mail only as far as the user's own role there, and
 * only where an administrator allows agents (the others are shown, not
 * tickable). Hidden when the user is in no shared mailbox.
 */
export function SharedMailboxFields({
  mailboxes,
  ticked,
  onChange,
}: {
  mailboxes: TokenSharedMailbox[];
  ticked: number[];
  onChange: (next: number[]) => void;
}) {
  const t = useTranslations("settings.agents");
  // Shown open when some are ticked (on a token that has them).
  const [open, setOpen] = useState(ticked.length > 0);
  if (mailboxes.length === 0 && ticked.length === 0) return null;
  const toggle = (id: number) => onChange(ticked.includes(id) ? ticked.filter((x) => x !== id) : [...ticked, id]);
  return (
    <fieldset data-testid="agent-shared-mailboxes">
      <CheckRow
        checked={open}
        onChange={() => {
          // Turned off: none ticked.
          if (open) onChange([]);
          setOpen(!open);
        }}
      >
        <span className="block">{t("sharedLabel")}</span>
        <span className="block text-xs text-muted-foreground">{t("sharedHint")}</span>
      </CheckRow>
      {open && (
        <div className="ml-7">
          {mailboxes.map((m) => (
            <CheckRow key={m.id} checked={ticked.includes(m.id)} disabled={!m.agents_allowed && !ticked.includes(m.id)} onChange={() => toggle(m.id)}>
              <span className="block">
                {m.name} <span className="text-xs text-muted-foreground">{m.address}</span>
              </span>
              <span className="block text-xs text-muted-foreground">
                {!m.agents_allowed ? t("sharedNotAllowed") : m.role === "read" ? t("sharedReadOnly") : t("sharedMaySend")}
              </span>
            </CheckRow>
          ))}
          {ticked.length > 0 && <p className="text-xs text-muted-foreground">{t("sharedNote")}</p>}
        </div>
      )}
    </fieldset>
  );
}

/** The shared mailboxes a token reaches, as chips (names where known). */
export function SharedChips({ ids, mailboxes }: { ids: number[]; mailboxes: TokenSharedMailbox[] }) {
  const t = useTranslations("settings.agents");
  if (ids.length === 0) return null;
  return (
    <div className="mt-1 flex flex-wrap gap-1" data-testid="agent-shared-chips">
      {ids.map((id) => {
        const m = mailboxes.find((x) => x.id === id);
        return (
          <span key={id} className="rounded border border-sky-500/40 px-1.5 py-0.5 text-[11px] text-sky-700 dark:text-sky-400">
            {t("sharedChip", { name: m?.name ?? `#${id}` })}
          </span>
        );
      })}
    </div>
  );
}

/** A token's permissions as small chips; the ones that send in amber. */
export function ScopeChips({ scope }: { scope: string }) {
  const ts = useTranslations("settings.agents.scopes");
  return (
    <div className="mt-1 flex flex-wrap gap-1">
      {scopesOf(scope).map((s) => (
        <span
          key={s}
          className={cn(
            "rounded border px-1.5 py-0.5 text-[11px]",
            SENDING.includes(s) ? "border-amber-500/40 text-amber-700 dark:text-amber-400" : "border-border text-muted-foreground",
          )}
        >
          {ts(SCOPE_KEYS[s])}
        </span>
      ))}
    </div>
  );
}

/** How to set up a client: connecting by signing in (claude.ai), and snippets with the new token if there is one. */
export function AgentSetupSection({ token }: { token: string | null }) {
  const t = useTranslations("settings.agents");
  // Apps may connect by signing in (OAuth, claude.ai connectors).
  const oauth = useServerCapability("mcp_oauth", false);
  const endpoint = mcpEndpoint();
  const snippets = setupSnippets(endpoint, token ?? "YOUR_TOKEN");
  return (
    <SettingsSection id="setting-mcp" title={t("setupTitle")} description={token ? t("setupWithToken") : t("setupHint")}>
      <SettingsBlock>
        {oauth && (
          <div className="space-y-1.5" data-testid="mcp-connector">
            <CodeBlock code={endpoint} label={t("connectorTitle")} />
            <p className="text-xs text-muted-foreground">{t("connectorHint")}</p>
          </div>
        )}
        <CodeBlock code={snippets.claudeCode} label={t("setupClaudeCode")} />
        <p className="text-xs text-muted-foreground">{t("setupClaudeCodeNote")}</p>
        <CodeBlock code={snippets.claudeDesktop} label={t("setupClaudeDesktop")} />
        <CodeBlock code={snippets.generic} label={t("setupGeneric")} />
      </SettingsBlock>
    </SettingsSection>
  );
}

/** What agents did in the last 30 days (their audit log, without message contents). */
export function AgentAuditSection({ enabled }: { enabled: boolean }) {
  const t = useTranslations("settings.agents");
  const audit = useMcpAudit(enabled);
  return (
    <SettingsSection id="setting-mcp-audit" title={t("auditTitle")} description={t("auditDescription")}>
      {audit.isError && <p className="p-4 text-sm text-destructive">{t("auditFailed")}</p>}
      {(!enabled || audit.data?.length === 0) && <p className="p-4 text-sm text-muted-foreground">{t("auditNone")}</p>}
      {audit.data?.map((e) => (
        <div key={e.id} className="space-y-0.5 px-4 py-2.5" data-testid="mcp-audit-row">
          <div className="flex flex-wrap items-baseline gap-x-2 text-sm">
            <span className="font-mono text-xs">{e.tool}</span>
            <span className={cn("text-xs", e.outcome === "ok" ? "text-muted-foreground" : "text-destructive")}>
              {e.outcome === "ok"
                ? e.result_count !== null
                  ? t("auditCount", { count: e.result_count })
                  : t("auditOk")
                : e.outcome === "limited"
                  ? t("auditLimited")
                  : t("auditError")}
            </span>
            <span className="ml-auto text-xs text-muted-foreground">
              {e.token_name} · {formatAgo(e.at)}
            </span>
          </div>
          <p className="truncate font-mono text-[11px] text-muted-foreground" title={e.args_summary}>
            {e.args_summary}
          </p>
          {e.detail && (
            <p className="truncate font-mono text-[11px]" title={e.detail} data-testid="mcp-audit-detail">
              {e.detail}
            </p>
          )}
          {e.error && <p className="text-xs text-destructive">{e.error}</p>}
        </div>
      ))}
    </SettingsSection>
  );
}
