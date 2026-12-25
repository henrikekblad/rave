"use client";

import { toast } from "sonner";
import { useConfirm } from "@/components/ui/AlertDialog";
import { Button } from "@/components/ui/button";
import { SettingsSection } from "@/components/settings/SettingsUi";
import { useCancelMyBooking, useMyBookings } from "@/hooks/useBooking";
import { useServerCapability } from "@/hooks/usePgp";
import { errorMessage } from "@/lib/apiErrors";
import { capitalizeFirst, formatCalendarDate, formatClock } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";

/**
 * My bookings (#263, Settings → Calendars): what the user booked on pages
 * of this server, with Cancel, and Move (which opens the page to choose
 * another time). Owners see their pages' bookings as events and under ⋯ →
 * Booking pages and links at the calendar.
 */
export function MyBookings() {
  const t = useTranslations("booking.mine");
  const ts = useTranslations("booking.status");
  const on = useServerCapability("calendar_booking", false);
  const { data } = useMyBookings();
  const cancel = useCancelMyBooking();
  const confirm = useConfirm();
  if (!on) return null;
  const list = data?.bookings ?? [];
  return (
    <SettingsSection id="setting-my-bookings" title={t("title")} description={t("description")} card={false}>
      {list.length === 0 ? (
        <p className="text-sm text-muted-foreground" data-testid="my-bookings-empty">
          {t("none")}
        </p>
      ) : (
        <ul className="divide-y divide-border rounded-md border border-border" data-testid="my-bookings">
          {list.map((b) => {
            const a = new Date(b.start);
            return (
              <li key={b.id} className="flex flex-wrap items-center gap-2 p-3 text-sm">
                <div className="min-w-0 flex-1">
                  <p className="truncate font-medium">{b.page_title}</p>
                  <p className="truncate text-xs text-muted-foreground">
                    {capitalizeFirst(formatCalendarDate(a, "weekdayDayMonth"))} {formatClock(a)}–{formatClock(new Date(b.end))} · {ts(b.status)}
                  </p>
                </div>
                {b.open && (
                  <>
                    <Button size="sm" variant="outline" asChild>
                      <a href={`${BASE}/b/${b.page_slug}#move=${b.id}`}>{t("move")}</a>
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      className="text-destructive"
                      onClick={async () => {
                        if (await confirm({ title: t("cancelTitle"), message: t("cancelMessage", { title: b.page_title }), confirmLabel: t("cancelConfirm"), destructive: true })) {
                          cancel.mutate(b.id, { onError: (e: Error) => toast.error(t("failed", { error: errorMessage(e) })) });
                        }
                      }}
                    >
                      {t("cancel")}
                    </Button>
                  </>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </SettingsSection>
  );
}
