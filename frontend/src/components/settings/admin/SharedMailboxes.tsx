"use client";

import { useState } from "react";
import { Inbox, Loader2, MoreHorizontal, Pencil, Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { confirmDialog } from "@/components/shared/ConfirmDialog";
import { PointMenu, type PointMenuItem } from "@/components/shared/PointMenu";
import {
  useDeleteSharedMailbox,
  useRemoveSharedMember,
  useRenameSharedMailbox,
  useSetSharedAgents,
  useSetSharedMember,
  useSharedMailboxActivity,
  useSharedMailboxes,
  type SharedMailbox,
  type SharedRole,
} from "@/hooks/useSharedMailboxes";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import type { AdminUser } from "@/types/admin";
import { formatDate, formatDateTime } from "../format";
import { SettingsCard, SettingsSection, StatusBadge } from "../SettingsUi";
import { AddPerson, MemberList } from "@/components/sharing/ShareDialog";
import { commonLevel, levelsFor, rawLevel } from "@/lib/sharing";
import { DeleteUserDialog } from "./AdminDialogs";
import { NewSharedMailboxDialog, RenameSharedMailboxDialog } from "./SharedMailboxDialogs";
import { SharedMailboxAccounts } from "./SharedMailboxAccounts";

/**
 * Administration → Users → Shared mailboxes: one mailbox several users read
 * (info@, the family's), its members with their role, the accounts its mail
 * comes from and its activity. Only with Rave's own mail server.
 */
export function SharedMailboxes({ users, graceDays }: { users: AdminUser[]; graceDays: number }) {
  const t = useTranslations("settings.admin.shared");
  const list = useSharedMailboxes();
  const [creating, setCreating] = useState(false);
  const data = list.data;
  if (!data) {
    return list.error ? (
      <SettingsSection id="setting-admin-shared" title={t("title")} description={t("description")}>
        <p className="p-4 text-sm text-destructive">{errorMessage(list.error)}</p>
      </SettingsSection>
    ) : null;
  }
  // Not offered: not Rave's own mail server (or it lacks the shared namespace).
  if (!data.available && data.mailboxes.length === 0) {
    return (
      <SettingsSection id="setting-admin-shared" title={t("title")} description={t("description")}>
        <p className="p-4 text-sm text-muted-foreground">{t("unavailable")}</p>
      </SettingsSection>
    );
  }
  const mailboxes = data.mailboxes;
  return (
    <SettingsSection
      id="setting-admin-shared"
      title={t("title")}
      description={t("description")}
      card={false}
      actions={
        data.available && (
          <Button size="sm" onClick={() => setCreating(true)}>
            <Plus className="size-3.5" />
            {t("new")}
          </Button>
        )
      }
    >
      {mailboxes.length === 0 ? (
        <SettingsCard className="p-4">
          <p className="text-sm text-muted-foreground">{t("empty")}</p>
        </SettingsCard>
      ) : (
        <div className="space-y-3">
          {mailboxes.map((m) => (
            <MailboxCard key={m.id} mailbox={m} users={users} maxMembers={data.maxMembers} graceDays={graceDays} />
          ))}
        </div>
      )}
      {creating && <NewSharedMailboxDialog onClose={() => setCreating(false)} />}
    </SettingsSection>
  );
}

function MailboxCard({ mailbox, users, maxMembers, graceDays }: { mailbox: SharedMailbox; users: AdminUser[]; maxMembers: number; graceDays: number }) {
  const t = useTranslations("settings.admin.shared");
  const ta = useTranslations("settings.admin");
  const setMember = useSetSharedMember();
  const setAgents = useSetSharedAgents();
  const removeMember = useRemoveSharedMember();
  const rename = useRenameSharedMailbox();
  const remove = useDeleteSharedMailbox();
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; from: HTMLElement } | null>(null);
  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [showActivity, setShowActivity] = useState(false);
  const activity = useSharedMailboxActivity(mailbox.id, showActivity);
  const deleted = mailbox.deletedAt != null;
  const memberLogins = new Set(mailbox.members.map((m) => m.login));
  const candidates = users.filter((u) => u.deletionPendingAt == null && !u.disabled && !memberLogins.has(u.login));

  /** Run a change, saying how it went; rejects when it failed (an added login stays to correct). */
  async function run(key: string, fn: () => Promise<unknown>, done?: string) {
    setBusy(key);
    try {
      await fn();
      if (done) toast.success(done);
    } catch (e) {
      toast.error(errorMessage(e));
      if (key === "add") throw e;
    } finally {
      setBusy(null);
    }
  }

  const items: PointMenuItem[] = [
    { key: "rename", label: t("rename"), icon: <Pencil className="size-4" />, onSelect: () => setRenaming(true) },
    { key: "delete", label: t("delete"), icon: <Trash2 className="size-4" />, onSelect: () => setDeleting(true), destructive: true },
  ];

  return (
    <SettingsCard className="divide-y divide-border">
      <div className="flex flex-wrap items-center gap-3 px-4 py-3" data-testid="shared-mailbox">
        <Inbox className="size-4 shrink-0 text-muted-foreground" />
        <div className="min-w-0 flex-1 basis-48">
          <div className="text-sm font-medium">{mailbox.name}</div>
          <div className="break-all text-xs text-muted-foreground">{mailbox.login}</div>
        </div>
        {deleted ? (
          <StatusBadge tone="error">
            {t("deleted")}
            {mailbox.purgeAt != null && ` · ${ta("keptUntil", { date: formatDate(mailbox.purgeAt) })}`}
          </StatusBadge>
        ) : (
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t("actionsFor", { name: mailbox.name })}
            aria-haspopup="menu"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({ at: { x: r.right - 220, y: r.bottom + 4 }, from: e.currentTarget });
            }}
          >
            <MoreHorizontal className="size-4" />
          </Button>
        )}
      </div>

      {!deleted && (
        <>
          <div className="space-y-2 px-4 py-3">
            <div className="flex items-baseline justify-between gap-2">
              <h4 className="text-sm font-medium">{t("members")}</h4>
              <span className="text-xs text-muted-foreground">{t("membersCount", { count: mailbox.members.length, max: maxMembers })}</span>
            </div>
            <MemberList
              kind="mailbox"
              members={mailbox.members.map((m) => ({ key: m.login, who: m.login, level: commonLevel("mailbox", m.role), state: m.pendingRemoval ? "revoking" : "active" }))}
              empty={<p className="text-xs">{t("noMembers")}</p>}
              busy={busy !== null}
              levelsOf={() => levelsFor("mailbox")}
              onChange={(m, level) => void run(m.who, () => setMember.mutateAsync({ id: mailbox.id, login: m.who, role: rawLevel("mailbox", level) as SharedRole }))}
              removeLabel={(m) => t("removeMember", { login: m.who })}
              onRemove={async (m) => {
                const ok = await confirmDialog({
                  message: t("confirmRemove", { login: m.who, name: mailbox.name }),
                  confirmLabel: t("remove"),
                  destructive: true,
                });
                if (ok) await run(m.who, () => removeMember.mutateAsync({ id: mailbox.id, login: m.who }), t("removedToast", { login: m.who }));
              }}
            />
            {mailbox.members.length < maxMembers && candidates.length > 0 && (
              <div className="pt-1">
                <AddPerson
                  kind="mailbox"
                  source={{ type: "list", people: candidates.map((u) => u.login) }}
                  levels={levelsFor("mailbox")}
                  defaultLevel="view"
                  exclude={[...memberLogins]}
                  submitLabel={t("addMember")}
                  onAdd={(login, level) => run("add", () => setMember.mutateAsync({ id: mailbox.id, login, role: (rawLevel("mailbox", level ?? "view") ?? "read") as SharedRole }), t("addedToast", { login }))}
                />
              </div>
            )}
            <p className="text-xs text-muted-foreground">{t("roleHint")}</p>
          </div>

          <div className="space-y-1 px-4 py-3" data-testid="shared-agents">
            <div className="flex items-center justify-between gap-3">
              <h4 className="text-sm font-medium" aria-hidden>
                {t("agentsAllowed")}
              </h4>
              <Switch
                aria-label={t("agentsAllowedFor", { name: mailbox.name })}
                checked={!!mailbox.agentsAllowed}
                disabled={busy !== null}
                onChange={(allowed) =>
                  void run("agents", () => setAgents.mutateAsync({ id: mailbox.id, allowed }), allowed ? t("agentsOnToast", { name: mailbox.name }) : t("agentsOffToast", { name: mailbox.name }))
                }
              />
            </div>
            <p className="text-xs text-muted-foreground">{t("agentsAllowedHint")}</p>
          </div>

          <SharedMailboxAccounts mailbox={mailbox} />

          <div className="px-4 py-3">
            <button type="button" className="text-sm font-medium hover:underline" aria-expanded={showActivity} onClick={() => setShowActivity((v) => !v)}>
              {t("activity")}
            </button>
            {showActivity &&
              (activity.isLoading ? (
                <Loader2 className="mt-2 size-4 animate-spin text-muted-foreground" />
              ) : (activity.data ?? []).length === 0 ? (
                <p className="mt-2 text-xs text-muted-foreground">{activity.error ? errorMessage(activity.error) : t("activityEmpty")}</p>
              ) : (
                <ul className="mt-2 space-y-1">
                  {(activity.data ?? []).map((e) => (
                    <li key={e.id} className="flex flex-wrap gap-x-3 text-xs" data-testid="shared-activity">
                      <span className="w-36 shrink-0 text-muted-foreground">{formatDateTime(e.at)}</span>
                      <span className="min-w-0 flex-1 break-words">
                        {e.source === "member" && e.kind === "send"
                          ? e.details?.agent
                            ? t("sentByAgent", { login: e.source_name, agent: e.details.agent, subject: e.summary })
                            : t("sentBy", { login: e.source_name, subject: e.summary })
                          : e.summary}
                      </span>
                    </li>
                  ))}
                </ul>
              ))}
          </div>
        </>
      )}

      {menu && <PointMenu at={menu.at} items={items} label={t("actionsFor", { name: mailbox.name })} onClose={() => setMenu(null)} returnFocus={menu.from} />}
      {renaming && (
        <RenameSharedMailboxDialog
          name={mailbox.name}
          onSave={async (name) => {
            await rename.mutateAsync({ id: mailbox.id, name });
            setRenaming(false);
          }}
          onClose={() => setRenaming(false)}
        />
      )}
      {deleting && (
        <DeleteUserDialog
          login={mailbox.login}
          title={t("deleteTitle", { name: mailbox.name })}
          description={t("deleteDescription", { days: graceDays })}
          onDelete={async () => {
            const r = await remove.mutateAsync({ id: mailbox.id, confirm: mailbox.login });
            toast.success(t("deletedToast", { name: mailbox.name, date: formatDate(r.purgeAt) }));
            setDeleting(false);
          }}
          onClose={() => setDeleting(false)}
        />
      )}
    </SettingsCard>
  );
}
