"use client";

import { useState } from "react";
import { Inbox, Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useAuthStore } from "@/stores/useAuthStore";
import { useUiStore } from "@/stores/useUiStore";
import { useTranslations } from "@/lib/i18n";
import type { SettingsTabId } from "@/lib/settingsRegistry";
import type { Identity } from "@/types/identity";
import { emptyIdentity, IdentityForm, IdentityRow, useSaveIdentity } from "../Identities";
import { StatusBadge } from "../SettingsUi";
import { AddressSummary } from "./AddressSummary";
import { CardShell, ServiceChip } from "./CardShell";
import { MAILBOX_KEY } from "./model";

function TabLink({ tab, children }: { tab: SettingsTabId; children: React.ReactNode }) {
  return (
    <button type="button" className="underline underline-offset-2 hover:text-foreground" onClick={() => useUiStore.getState().setSettingsTab(tab)}>
      {children}
    </button>
  );
}

/**
 * The mailbox you sign in to Rave with, as the first card: its server, where
 * signing in, security, filters, vacation and storage live (links, not
 * copies), and its addresses (those that belong to no connected account).
 */
export function MailboxCard({
  identities,
  open,
  onToggle,
  smtpDefault,
  canAdd = true,
  overviewId,
}: {
  identities: Identity[];
  open: boolean;
  onToggle: () => void;
  smtpDefault: boolean;
  /** Adding addresses here; off while the overview on top shows (it adds them, with where they arrive). */
  canAdd?: boolean;
  /** When the overview is not shown, its search target is this card's addresses. */
  overviewId?: string;
}) {
  const t = useTranslations("settings.mailbox");
  const ta = useTranslations("settings.accounts");
  const tabs = useTranslations("settings.tabs");
  const accounts = useAuthStore((s) => s.accounts);
  const activeId = useAuthStore((s) => s.activeAccountId);
  const me = accounts.find((a) => a.id === activeId) ?? accounts[0];
  const [adding, setAdding] = useState(false);
  const { save, saving } = useSaveIdentity();
  const title = ta("mailboxCard");

  return (
    <CardShell
      id="setting-mailbox"
      cardKey={MAILBOX_KEY}
      label={title}
      open={open}
      onToggle={onToggle}
      icon={
        <span aria-hidden className="flex size-10 shrink-0 items-center justify-center rounded-full bg-primary/10 text-primary">
          <Inbox className="size-5" />
        </span>
      }
      title={title}
      subtitle={me?.email ?? t("thisMailbox")}
      summary={
        <>
          <div className="flex flex-wrap items-center gap-1.5">
            <ServiceChip tone="ok">{ta("chipReceiving")}</ServiceChip>
            {smtpDefault && <ServiceChip tone="ok">{ta("chipSending")}</ServiceChip>}
          </div>
          <p className="text-xs text-muted-foreground">
            <AddressSummary identities={identities} ownRoute={(r) => r.kind === "default"} />
          </p>
        </>
      }
    >
      <div className="divide-y divide-border border-t border-border">
        <div className="flex flex-wrap items-center gap-3 p-4">
          <div className="min-w-0 flex-1 basis-40">
            <div className="truncate text-sm font-medium">{me?.email ?? t("thisMailbox")}</div>
            {me?.imapHost && <div className="truncate text-xs text-muted-foreground">{t("server", { host: me.imapHost })}</div>}
          </div>
          <StatusBadge tone="ok">{t("signedIn")}</StatusBadge>
        </div>
        <div className="space-y-1 px-4 py-3 text-xs text-muted-foreground">
          <p>{t.rich("signInHint", { link: (chunks) => <TabLink tab="signin">{chunks}</TabLink> })}</p>
          <p className="flex flex-wrap gap-x-2" data-testid="mailbox-links">
            <span>{ta("mailboxLinks")}</span>
            <TabLink tab="security">{tabs("security")}</TabLink>
            <TabLink tab="filters">{tabs("filters")}</TabLink>
            <TabLink tab="vacation">{tabs("vacation")}</TabLink>
          </p>
          <p>{ta.rich("storageLink", { link: (chunks) => <TabLink tab="status">{chunks}</TabLink> })}</p>
        </div>
        <section id={overviewId} className="scroll-mt-6" aria-label={t("addresses")}>
          <div className="flex flex-wrap items-center justify-between gap-2 px-4 pb-1 pt-3">
            <div className="min-w-0 flex-1">
              <h4 className="text-sm font-medium">{t("addresses")}</h4>
              <p className="text-xs text-muted-foreground">{t("addressesDescription")}</p>
            </div>
            {canAdd && !adding && (
              <Button variant="outline" size="sm" onClick={() => setAdding(true)}>
                <Plus className="size-4" />
                {t("addAddress")}
              </Button>
            )}
          </div>
          {canAdd && adding && (
            <div className="p-3">
              <IdentityForm initial={emptyIdentity} saving={saving} onCancel={() => setAdding(false)} onSave={(d) => save(null, d, null, () => setAdding(false))} />
            </div>
          )}
          {identities.length === 0 && !adding ? (
            <p className="p-4 text-sm text-muted-foreground">{t("noAddresses")}</p>
          ) : (
            <div className="divide-y divide-border">
              {identities.map((identity) => (
                <IdentityRow key={identity.id} identity={identity} />
              ))}
            </div>
          )}
        </section>
      </div>
    </CardShell>
  );
}
