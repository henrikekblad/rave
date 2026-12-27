"use client";

import { useState } from "react";
import { Download, Loader2 } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { useFetchNow, useSaveFetchAccount, needsTrash, type FetchAccount, type FetchAccountInput, type MoveBlocked } from "@/hooks/useFetchAccounts";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { formatNumber } from "@/lib/i18n/format";
import { CheckRow } from "../SettingsUi";
import { formatAgo } from "../format";
import { CleanupPanel, SUGGESTED_DAYS } from "./CleanupPanel";
import { DeliverFolderPicker } from "./DeliverFolder";
import { TrashFolderPicker } from "./TrashFolder";
import { AccountColourRow } from "./AccountColour";
import { ImportPanel } from "./ImportPanel";
import { accountInput, type AccountsContext } from "./model";

/** The note on why deletions are not passed on at the source. */
function mirrorBlockedKey(blocked: MoveBlocked) {
  return blocked === "no_move" ? "mirrorBlockedNoMove" : blocked === "trash_missing" ? "mirrorBlockedTrashMissing" : "mirrorBlockedNoTrash";
}

/**
 * The trash folder at the source can be picked: one is picked already, or
 * a run found none (the server marks none). Hidden otherwise: a server that
 * marks one uses it.
 */
function showTrashPicker(mail: FetchAccount) {
  return !!mail.trash_folder || needsTrash(mail.mirror_blocked);
}

/**
 * Fetch the account's mail of the last N days once more, skipping what this
 * mailbox already has (by Message-ID): for an account connected later than the
 * old fetching stopped, or after a pause.
 */
function BackfillRow({ mail }: { mail: FetchAccount }) {
  const t = useTranslations("settings.accounts");
  const to = useTranslations("settings.otherAccounts");
  const save = useSaveFetchAccount();
  const fetchNow = useFetchNow();
  const [daysText, setDaysText] = useState("2");
  const days = Math.max(1, Math.min(365, parseInt(daysText, 10) || 2));
  const busy = save.isPending || fetchNow.isPending || mail.backfill_pending;
  const run = () =>
    save.mutate(
      { id: mail.id, input: accountInput(mail, { backfill_days: days }) },
      {
        onSuccess: () =>
          fetchNow.mutate(mail.id, {
            onSuccess: (r) => toast.success(to("fetchedNow", { count: r.fetched })),
            onError: (e) => toast.error(errorMessage(e)),
          }),
        onError: (e) => toast.error(errorMessage(e)),
      },
    );
  return (
    <div className="flex flex-wrap items-center gap-2 text-sm">
      <span>{t("backfillLabel")}</span>
      <input
        aria-label={to("backfillDays")}
        inputMode="numeric"
        value={daysText}
        onChange={(e) => setDaysText(e.target.value.replace(/\D/g, ""))}
        className="w-14 rounded-md border border-border bg-background px-2 py-1 text-sm"
      />
      <span>{to("days")}</span>
      <Button type="button" size="sm" variant="outline" onClick={run} disabled={busy}>
        {busy ? <Loader2 className="size-4 animate-spin" /> : <Download className="size-4" />}
        {t("backfillRun")}
      </Button>
    </div>
  );
}

/**
 * Mail that was at the source before Rave fetched from it: the inbox's last N
 * days (skipping what is here already) or the whole account (the import:
 * Gmail's All Mail, or every folder of another IMAP server). One choice and
 * one button instead of three.
 */
function OlderMail({ mail }: { mail: FetchAccount }) {
  const t = useTranslations("settings.accounts");
  // An import chosen when the account was added, running or finished: show it.
  const [mode, setMode] = useState<"days" | "all">(mail.import != null ? "all" : "days");
  return (
    <div className="space-y-2 rounded-md border border-border bg-background p-3" data-testid="older-mail">
      <div className="text-sm font-medium">{t("olderMail")}</div>
      <p className="text-xs text-muted-foreground">{t("olderMailHint")}</p>
      <div role="radiogroup" aria-label={t("olderMail")} className="flex flex-wrap gap-x-4 gap-y-1 text-sm">
        <label className="flex items-center gap-2">
          <input type="radio" name={`older-${mail.id}`} checked={mode === "days"} onChange={() => setMode("days")} />
          {t("olderMailDays")}
        </label>
        <label className="flex items-center gap-2">
          <input type="radio" name={`older-${mail.id}`} checked={mode === "all"} onChange={() => setMode("all")} />
          {t("olderMailAll")}
        </label>
      </div>
      {mode === "days" ? <BackfillRow mail={mail} /> : <ImportPanel mail={mail} embedded />}
    </div>
  );
}

/** Receiving: what is fetched, where it goes, cleanup at the source. */
export function ReceiveSettings({ mail, ctx }: { mail: FetchAccount; ctx: AccountsContext }) {
  const t = useTranslations("settings.accounts");
  const to = useTranslations("settings.otherAccounts");
  const save = useSaveFetchAccount();
  const [cleanupDays, setCleanupDays] = useState(String(mail.cleanup_days ?? SUGGESTED_DAYS));
  const mirror = mail.mirror_deletes ?? "off";
  const flagsBack = mail.flags_to_source === true;
  const flagsIn = mail.flags_from_source === true;
  const sieveDecides = ctx.lmtp && mail.apply_filters;
  const scanned = mail.spam_scan !== false;

  const patch = (p: Partial<FetchAccountInput>) =>
    save.mutate({ id: mail.id, input: accountInput(mail, p) }, { onError: (e) => toast.error(errorMessage(e)) });
  const days = Math.max(1, Math.min(3650, parseInt(cleanupDays, 10) || SUGGESTED_DAYS));

  return (
    <>
      <div className="divide-y divide-border rounded-md border border-border bg-background px-3">
        <CheckRow checked={mail.fetch_spam} disabled={save.isPending} onChange={() => patch({ fetch_spam: !mail.fetch_spam })}>
          {to("fetchSpam")}
        </CheckRow>
        <CheckRow checked={ctx.lmtp && mail.apply_filters} disabled={!ctx.lmtp || save.isPending} onChange={() => patch({ apply_filters: !mail.apply_filters })}>
          {to("applyFilters")}
        </CheckRow>
        {ctx.spamScan && (
          <CheckRow checked={scanned} disabled={save.isPending} onChange={() => patch({ spam_scan: !scanned })}>
            {to("spamScan")}
          </CheckRow>
        )}
        <div className="flex flex-wrap items-center justify-between gap-2 py-2">
          <label htmlFor={`deliver-${mail.id}`} className="text-sm">
            {t("deliverTo")}
          </label>
          <DeliverFolderPicker
            id={`deliver-${mail.id}`}
            value={mail.deliver_folder ?? null}
            disabled={save.isPending}
            onChange={(folder) => patch({ deliver_folder: folder })}
          />
        </div>
        <AccountColourRow id={mail.id} colour={mail.colour} />
        <div className="flex flex-wrap items-center gap-2 py-1">
          <div className="min-w-0 flex-1">
            <CheckRow
              checked={mail.cleanup_days != null}
              disabled={save.isPending}
              onChange={() => patch({ cleanup_days: mail.cleanup_days != null ? null : days })}
            >
              {to("cleanup")}
            </CheckRow>
          </div>
          {mail.cleanup_days != null && (
            <label className="flex items-center gap-2 text-sm">
              {to("keepFor")}
              <input
                aria-label={to("keepDays")}
                inputMode="numeric"
                value={cleanupDays}
                onChange={(e) => setCleanupDays(e.target.value.replace(/\D/g, ""))}
                onBlur={() => days !== mail.cleanup_days && patch({ cleanup_days: days })}
                className="w-16 rounded-md border border-border bg-background px-2 py-1 text-sm"
              />
              {to("days")}
            </label>
          )}
        </div>
        <div className="py-1" data-testid="mirror-deletes">
          <CheckRow
            checked={mirror !== "off"}
            disabled={save.isPending}
            onChange={() => patch({ mirror_deletes: mirror !== "off" ? "off" : "deleted" })}
          >
            {to("mirror")}
          </CheckRow>
          {mirror !== "off" && (
            <div className="pl-6">
              <CheckRow
                checked={mirror === "trash"}
                disabled={save.isPending}
                onChange={() => patch({ mirror_deletes: mirror === "trash" ? "deleted" : "trash" })}
              >
                {to("mirrorTrash")}
              </CheckRow>
            </div>
          )}
        </div>
        <div className="py-1" data-testid="flags-to-source">
          <CheckRow
            checked={flagsBack}
            disabled={save.isPending}
            onChange={() => patch({ flags_to_source: !flagsBack })}
            hint={to("flagsToSourceHint")}
          >
            {to("flagsToSource", { account: mail.name })}
          </CheckRow>
        </div>
        <div className="py-1" data-testid="flags-from-source">
          <CheckRow
            checked={flagsIn}
            disabled={save.isPending}
            onChange={() => patch({ flags_from_source: !flagsIn })}
            hint={to("flagsFromSourceHint")}
          >
            {to("flagsFromSource", { account: mail.name })}
          </CheckRow>
        </div>
      </div>
      <p className="text-xs text-muted-foreground" data-testid="delivery-hint">
        {sieveDecides
          ? t("deliverySieve")
          : mail.deliver_folder
            ? t("deliveryFolder")
            : ctx.lmtp
              ? to("deliveryLmtp")
              : to("deliveryAppend")}
        {ctx.spamScan && scanned && ` ${to("spamScanExplained")}`}
        {mail.cleanup_days != null && ` ${to("cleanupExplained")}`}
        {mirror !== "off" && ` ${to("mirrorExplained")}`}
        {mirror === "trash" && ` ${to("mirrorTrashExplained")}`}
        {mirror !== "off" && ` ${to("mirrorTrashBefore")}`}
      </p>
      {mirror !== "off" && mail.mirror_blocked && (
        <p className="text-xs text-amber-700 dark:text-amber-400" data-testid="mirror-blocked" role="status">
          {to(mirrorBlockedKey(mail.mirror_blocked))}
        </p>
      )}
      {flagsBack && !!mail.flags_refused?.length && (
        <p className="text-xs text-amber-700 dark:text-amber-400" data-testid="flags-refused" role="status">
          {to("flagsRefused", { folders: mail.flags_refused.join(", ") })}
        </p>
      )}
      {showTrashPicker(mail) && <TrashFolderPicker account={mail} />}
      <OlderMail mail={mail} />
      {(mail.cleanup_days != null || mirror !== "off") && <CleanupPanel account={mail} />}
      {mail.cleanup_days != null && mail.last_cleanup_at != null && (
        <p className="text-xs text-muted-foreground">
          {to("lastCleanup", { ago: formatAgo(mail.last_cleanup_at).toLocaleLowerCase(), count: formatNumber(mail.last_cleanup_moved ?? 0) })}
        </p>
      )}
    </>
  );
}
