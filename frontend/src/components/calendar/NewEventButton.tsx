"use client";

import { useState } from "react";
import { CalendarClock, CalendarPlus, ChevronDown, ListChecks, Plus, Vote } from "lucide-react";
import { Button } from "@/components/ui/button";
import { PointMenu } from "@/components/shared/PointMenu";
import { useBookingsHub, useBookingsWaiting } from "@/components/booking/BookingsHub";
import { useServerCapability } from "@/hooks/usePgp";
import { useCalendarStore } from "@/stores/useCalendarStore";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/**
 * The header's + Event: a click makes an event at once, as always; where
 * the server has booking pages, the arrow beside it opens a menu with a
 * meeting poll, a booking page (each with a choice of calendar) and the
 * overview of bookings and polls (a dot on the arrow while something waits
 * there).
 */
export function NewEventButton({ className }: { className?: string }) {
  const t = useTranslations("calendar");
  const openEventForm = useCalendarStore((s) => s.openEventForm);
  const bookingOn = useServerCapability("calendar_booking", false);
  return (
    <div className={cn("items-center", className)}>
      <Button size="sm" onClick={() => openEventForm()} className={cn("gap-1.5", bookingOn && "rounded-r-none")} aria-label={t("newEvent")}>
        <Plus className="size-4" />
        <span>{t("eventButton")}</span>
      </Button>
      {bookingOn && <NewMenu />}
    </div>
  );
}

/** The arrow beside + Event and its menu. */
function NewMenu() {
  const th = useTranslations("booking.hub");
  const openEventForm = useCalendarStore((s) => s.openEventForm);
  const open = useBookingsHub((s) => s.open);
  const waiting = useBookingsWaiting();
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; from: HTMLElement } | null>(null);
  return (
    <>
      <Button
        size="icon-sm"
        className="relative w-7 rounded-l-none border-l border-primary-foreground/30"
        aria-label={th("newMenu")}
        title={th("newMenu")}
        aria-haspopup="menu"
        aria-expanded={menu !== null}
        data-testid="new-event-menu"
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          setMenu({ at: { x: r.right - 220, y: r.bottom + 4 }, from: e.currentTarget });
        }}
      >
        <ChevronDown className="size-4" />
        {/* Something waits in the overview (a poll's time to pick, a booking to approve). */}
        {waiting > 0 && <span aria-hidden className="absolute -right-0.5 -top-0.5 size-2 rounded-full bg-destructive ring-2 ring-background" data-testid="new-event-menu-dot" />}
      </Button>
      {menu && (
        <PointMenu
          at={menu.at}
          label={th("newMenu")}
          onClose={() => setMenu(null)}
          returnFocus={menu.from}
          testId="new-event-menu-items"
          items={[
            { key: "event", label: th("menuEvent"), icon: <CalendarPlus className="size-4" />, onSelect: () => openEventForm(), testId: "new-menu-event" },
            { key: "poll", label: th("menuPoll"), icon: <Vote className="size-4" />, onSelect: () => open({ kind: "newPoll" }), testId: "new-menu-poll" },
            { key: "page", label: th("menuPage"), icon: <CalendarClock className="size-4" />, onSelect: () => open({ kind: "newPage" }), testId: "new-menu-page" },
            { key: "hub", label: waiting > 0 ? th("menuHubWaiting", { count: waiting }) : th("menuHub"), icon: <ListChecks className="size-4" />, onSelect: () => open(), testId: "new-menu-hub" },
          ]}
        />
      )}
    </>
  );
}
