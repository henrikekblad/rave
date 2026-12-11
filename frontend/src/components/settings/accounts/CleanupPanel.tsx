"use client";

import { useState } from "react";
import { Loader2 } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { useCleanup, type CleanupPlan, type FetchAccount } from "@/hooks/useFetchAccounts";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { confirmDialog } from "@/components/shared/ConfirmDialog";

export const SUGGESTED_DAYS = 7;

/** Preview / run of a cleanup at the source. */
export function CleanupPanel({ account }: { account: FetchAccount }) {
  const t = useTranslations("settings.otherAccounts");
  const cleanup = useCleanup();
  const [plan, setPlan] = useState<CleanupPlan | null>(null);
  const keep = account.cleanup_days ?? SUGGESTED_DAYS;

  const run = async (execute: boolean) => {
    if (execute && !(await confirmDialog({ message: t("confirmCleanup", { days: keep, name: account.name }), confirmLabel: t("cleanupNow"), destructive: true }))) return;
    cleanup.mutate(
      { id: account.id, days: keep, execute },
      {
        onSuccess: (p) => {
          setPlan(p);
          if (execute) toast.success(t("cleanedUp", { count: p.moved }));
        },
        onError: (e) => toast.error(errorMessage(e)),
      },
    );
  };

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap gap-2">
        <Button type="button" size="sm" variant="outline" onClick={() => void run(false)} disabled={cleanup.isPending}>
          {cleanup.isPending && <Loader2 className="size-4 animate-spin" />}
          {t("preview")}
        </Button>
        <Button type="button" size="sm" variant="outline" onClick={() => void run(true)} disabled={cleanup.isPending}>
          {t("cleanupNow")}
        </Button>
      </div>
      {plan && (
        <div className="space-y-1 text-xs text-muted-foreground" data-testid="cleanup-plan">
          <p>
            {plan.moved > 0
              ? t("planMoved", { count: plan.moved, trash: plan.trash ?? "" })
              : t(plan.trash ? "planToTrash" : "planToDelete", {
                  count: plan.by_ledger + plan.by_local + (plan.by_deleted ?? 0),
                  trash: plan.trash ?? "",
                  days: keep,
                })}{" "}
            {t("planWhy", { fetched: plan.by_ledger, here: plan.by_local })}
            {(plan.by_deleted ?? 0) > 0 && <> {t("planDeleted", { count: plan.by_deleted ?? 0 })}</>}
          </p>
          <p>{t("planKept", { count: plan.kept })}</p>
          {plan.not_delivered > 0 && <p>{t("planNotDelivered", { count: plan.not_delivered })}</p>}
          {(plan.missing_here ?? 0) > 0 && <p>{t("planMissingHere", { count: plan.missing_here ?? 0 })}</p>}
          {plan.capped && <p>{t("planCapped")}</p>}
          {plan.kept_examples.length > 0 && (
            <ul className="max-h-40 list-disc overflow-y-auto pl-5">
              {plan.kept_examples.map((m, i) => (
                <li key={i}>
                  {m.subject || t("noSubject")} — {m.from} ({m.folder}):{" "}
                  {m.reason === "not_delivered"
                    ? t("keptNotDelivered", { reason: m.detail ?? "" })
                    : m.reason === "different"
                      ? t("keptDifferent")
                      : m.reason === "missing_here"
                        ? t("keptMissingHere")
                        : m.reason === "deleted_elsewhere"
                          ? t("keptDeletedElsewhere")
                          : m.reason === "imported"
                            ? t("keptImported")
                            : t("keptNotHere")}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
