"use client";

import { useMemo } from "react";
import { Mail } from "lucide-react";
import { useFetchAccounts, type FetchAccount } from "@/hooks/useFetchAccounts";
import { useDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { useTranslations } from "@/lib/i18n";
import { fetchedFromValue } from "@/lib/replyIdentity";
import { ProviderIcon } from "@/components/settings/accounts/ProviderIcon";
import { accountLabels, providerOf, withAddress } from "@/components/settings/accounts/model";

const ICON = "size-3.5 border-0 bg-transparent [&_svg]:size-3.5";

/**
 * The connected account a message came through (`fetched_from`: its name as
 * `X-Rave-Fetched-From` carries it), with the label the inbox's per-account
 * entries use. `null` while the accounts load or when none has that name
 * (removed or renamed since).
 */
function useSourceAccount(fetchedFrom: string): { account: FetchAccount; label: string } | null {
  const { data } = useFetchAccounts({ poll: false });
  return useMemo(() => {
    const accounts = data?.accounts ?? [];
    const account = accounts.find((a) => fetchedFromValue(a.name) === fetchedFrom);
    return account ? { account, label: accountLabels(accounts)(account) } : null;
  }, [data, fetchedFrom]);
}

/**
 * Shown only with *Show the inbox by account* switched off: then it stands in
 * for the inbox's per-account entries. Off while the settings load.
 */
function useShown(): boolean {
  const { data: prefs } = useDisplayPreferences();
  return prefs?.inbox_by_account === false;
}

/** In a message list row: the account's icon, its name in the tooltip. Nothing for direct mail. */
export function MailSourceIcon({ fetchedFrom }: { fetchedFrom?: string | null }) {
  if (!fetchedFrom) return null;
  return <ShownIcon fetchedFrom={fetchedFrom} />;
}

function ShownIcon({ fetchedFrom }: { fetchedFrom: string }) {
  return useShown() ? <SourceIcon fetchedFrom={fetchedFrom} /> : null;
}

function SourceIcon({ fetchedFrom }: { fetchedFrom: string }) {
  const t = useTranslations("mailList");
  const source = useSourceAccount(fetchedFrom);
  if (!source) return null;
  const title = t("cameThrough", { account: withAddress(source.label, source.account.username) });
  return (
    <span role="img" aria-label={title} title={title} data-testid="mail-source" className="flex shrink-0">
      <ProviderIcon provider={providerOf(source.account, null)} className={ICON} />
    </span>
  );
}

/**
 * In the reading pane, at the right end of the From line: "via [icon] Gmail"
 * (on phones without "via", as there is no hover to show a tooltip; the name
 * shortened when the line is full). Nothing for direct mail.
 */
export function MailSourceLine({ fetchedFrom }: { fetchedFrom?: string | null }) {
  if (!fetchedFrom) return null;
  return <ShownLine fetchedFrom={fetchedFrom} />;
}

function ShownLine({ fetchedFrom }: { fetchedFrom: string }) {
  return useShown() ? <SourceLine fetchedFrom={fetchedFrom} /> : null;
}

function SourceLine({ fetchedFrom }: { fetchedFrom: string }) {
  const t = useTranslations("reader");
  const tl = useTranslations("mailList");
  const source = useSourceAccount(fetchedFrom);
  // An account removed or renamed since: the name it had.
  const label = source?.label ?? fetchedFrom;
  const title = tl("cameThrough", { account: source ? withAddress(source.label, source.account.username) : fetchedFrom });
  return (
    <span className="flex min-w-0 shrink items-center gap-1 text-xs text-muted-foreground" title={title} data-testid="mail-source-line">
      <span className="hidden md:inline">{t("headers.via")}</span>
      {source ? (
        <ProviderIcon provider={providerOf(source.account, null)} className={ICON} />
      ) : (
        <Mail className="size-3.5 shrink-0" aria-hidden />
      )}
      <span className="truncate">{label}</span>
    </span>
  );
}
