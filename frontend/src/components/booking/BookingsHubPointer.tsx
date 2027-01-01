"use client";

import { CalendarClock } from "lucide-react";
import { Button } from "@/components/ui/button";
import { SettingsRow, SettingsSection } from "@/components/settings/SettingsUi";
import { useServerCapability } from "@/hooks/usePgp";
import { useTranslations } from "@/lib/i18n";
import { useUiStore } from "@/stores/useUiStore";
import { useBookingsHub } from "./BookingsHub";

/**
 * Settings → Calendars: where the user's booking pages, share links and
 * meeting polls are (the calendar's overview of them), with a way there.
 */
export function BookingsHubPointer() {
  const t = useTranslations("booking.hub");
  const on = useServerCapability("calendar_booking", false);
  if (!on) return null;
  return (
    <SettingsSection title={t("title")}>
      <SettingsRow id="setting-calendar-bookings" label={t("pointerLabel")} description={t("pointerDescription")}>
        <Button
          variant="outline"
          size="sm"
          onClick={() => {
            useUiStore.getState().setViewMode("calendar");
            useBookingsHub.getState().open();
          }}
          data-testid="setting-calendar-bookings-open"
        >
          <CalendarClock className="size-4" />
          {t("open")}
        </Button>
      </SettingsRow>
    </SettingsSection>
  );
}
