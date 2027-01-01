"use client";

import { useState } from "react";
import { toast } from "sonner";
import { CalendarChoice } from "@/components/calendar/CalendarChoice";
import { CheckRow, SettingsSection, StatusBadge } from "@/components/settings/SettingsUi";
import { useConfirm } from "@/components/ui/AlertDialog";
import { Button } from "@/components/ui/button";
import { useAcceptTeam, useLeaveTeam, useMyTeams } from "@/hooks/useBooking";
import { useOwnCalendarList } from "@/hooks/useOwnCalendars";
import { useServerCapability } from "@/hooks/usePgp";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import type { HostTeam } from "@/types/booking";

/** One page the user was invited to host: accept with a calendar, change it, or leave. */
function TeamRow({ team }: { team: HostTeam }) {
  const t = useTranslations("booking.teams");
  const own = useOwnCalendarList();
  const accept = useAcceptTeam();
  const leave = useLeaveTeam();
  const confirm = useConfirm();
  const defaultId = own.find((c) => c.default)?.id ?? own[0]?.id ?? null;
  // The calendar as CalendarChoice names it: "" the default, "rave:<id>" another
  // (the one chosen before until the user picks, as the calendars may still load).
  const [picked, setPicked] = useState<string | null>(null);
  const stored = own.find((x) => x.id === team.calendar_id);
  const choice = picked ?? (stored && !stored.default ? `rave:${stored.id}` : "");
  const [busyAll, setBusyAll] = useState(team.busy_all);
  const calendarId = choice.startsWith("rave:") ? Number(choice.slice(5)) : defaultId;
  const accepted = team.status === "accepted";
  const failed = (e: Error) => toast.error(t("failed", { error: errorMessage(e) }));
  return (
    <li className="space-y-2 p-3 text-sm" data-testid="booking-team">
      <div className="flex flex-wrap items-center gap-2">
        <div className="min-w-0 flex-1">
          <p className="truncate font-medium">{team.page_title}</p>
          <p className="truncate text-xs text-muted-foreground">{t("by", { owner: team.owner_login })}</p>
        </div>
        <StatusBadge tone={accepted ? "ok" : "warn"}>{accepted ? t("statusAccepted") : t("statusInvited")}</StatusBadge>
      </div>
      <label className="flex flex-wrap items-center gap-2">
        <span>{t("calendar")}</span>
        <CalendarChoice value={choice} onChange={setPicked} testId="booking-team-calendar" />
      </label>
      <CheckRow checked={busyAll} onChange={() => setBusyAll(!busyAll)} hint={t("busyAllHint")}>
        {t("busyAll")}
      </CheckRow>
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          disabled={calendarId === null || accept.isPending}
          onClick={() => calendarId !== null && accept.mutate({ slug: team.page_slug, calendar_id: calendarId, busy_all: busyAll }, { onError: failed })}
        >
          {accepted ? t("save") : t("accept")}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="text-destructive"
          onClick={async () => {
            if (!accepted || (await confirm({ title: t("leaveTitle", { title: team.page_title }), message: t("leaveMessage"), confirmLabel: t("leave"), destructive: true }))) {
              leave.mutate(team.page_slug, { onError: failed });
            }
          }}
        >
          {accepted ? t("leave") : t("decline")}
        </Button>
      </div>
    </li>
  );
}

/**
 * Team booking pages (#331, Settings → Calendars): pages of other users of
 * this Rave the user was invited to host. Until they accept, nothing of
 * their calendars is used; once they do, the page reads only when they are
 * busy (never what for) and writes its bookings into the calendar chosen.
 */
export function MyTeams() {
  const t = useTranslations("booking.teams");
  const on = useServerCapability("calendar_booking", false);
  const { data: teams = [] } = useMyTeams();
  if (!on || teams.length === 0) return null;
  return (
    <SettingsSection id="setting-booking-teams" title={t("title")} description={t("description")} card={false}>
      <ul className="divide-y divide-border rounded-md border border-border" data-testid="booking-teams">
        {teams.map((team) => (
          <TeamRow key={team.page_slug} team={team} />
        ))}
      </ul>
    </SettingsSection>
  );
}
