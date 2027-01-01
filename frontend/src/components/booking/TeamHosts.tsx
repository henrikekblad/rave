"use client";

import { useState } from "react";
import { toast } from "sonner";
import { X } from "lucide-react";
import { useConfirm } from "@/components/ui/AlertDialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { StatusBadge } from "@/components/settings/SettingsUi";
import { useInviteHost, usePageTeam, useRemoveHost } from "@/hooks/useBooking";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import type { BookingPage } from "@/types/booking";

/**
 * The hosts of a team page (#331), as its owner manages them: invite a user
 * of this Rave by login, see who accepted, remove someone. An invited user
 * is a host only once they accept in their own settings; the owner never
 * sees which calendar they chose.
 */
export function TeamHosts({ page }: { page: BookingPage }) {
  const t = useTranslations("booking.team");
  const { data: members = [] } = usePageTeam(page.id);
  const invite = useInviteHost(page.id);
  const remove = useRemoveHost(page.id);
  const confirm = useConfirm();
  const [login, setLogin] = useState("");
  const failed = (e: Error) => toast.error(t("failed", { error: errorMessage(e) }));
  const send = () => {
    const l = login.trim();
    if (!l) return;
    invite.mutate(l, { onSuccess: () => setLogin(""), onError: failed });
  };
  return (
    <div className="space-y-2" data-testid="booking-team-hosts">
      <p className="text-xs text-muted-foreground">{t("hint")}</p>
      {members.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("none")}</p>
      ) : (
        <ul className="divide-y divide-border rounded-md border border-border">
          {members.map((m) => (
            <li key={m.login} className="flex items-center gap-2 px-2 py-1.5 text-sm">
              <span className="min-w-0 flex-1 truncate">{m.login}</span>
              <StatusBadge tone={m.status === "accepted" ? "ok" : "muted"}>{m.status === "accepted" ? t("accepted") : t("invited")}</StatusBadge>
              <Button
                type="button"
                size="icon-sm"
                variant="ghost"
                aria-label={t("remove", { login: m.login })}
                title={t("remove", { login: m.login })}
                onClick={async () => {
                  if (await confirm({ title: t("removeTitle", { login: m.login }), message: t("removeMessage"), confirmLabel: t("removeConfirm"), destructive: true })) {
                    remove.mutate(m.login, { onError: failed });
                  }
                }}
              >
                <X className="size-4" />
              </Button>
            </li>
          ))}
        </ul>
      )}
      {/* Not a form: this sits inside the page's form. */}
      <div className="flex gap-2">
        <Input
          value={login}
          onChange={(e) => setLogin(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              send();
            }
          }}
          placeholder={t("invitePlaceholder")}
          aria-label={t("inviteLabel")}
          data-testid="booking-team-invite"
        />
        <Button type="button" variant="outline" disabled={!login.trim() || invite.isPending} onClick={send}>
          {t("invite")}
        </Button>
      </div>
    </div>
  );
}
