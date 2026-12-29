"use client";

import { useState } from "react";
import { Popover } from "radix-ui";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { CalendarCheck, CalendarPlus, Luggage, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { BOOKING_ICONS, useBookingActions } from "@/components/mail/BookingCard";
import {
  SOON_DAYS,
  bookingKeys,
  bookingsChanged,
  bookingTitle,
  dismissBooking,
  fetchUpcomingBookings,
  formatBookingWhen,
  bookingRoute,
  type UpcomingBooking,
} from "@/lib/bookings";
import { errorMessage } from "@/lib/apiErrors";
import { showMessage } from "@/lib/openMail";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";

/** Coming bookings found in mail ("Happening soon"). */
export function useUpcomingBookings() {
  return useQuery({
    queryKey: bookingKeys.upcoming(SOON_DAYS),
    queryFn: () => fetchUpcomingBookings(SOON_DAYS),
    staleTime: 5 * 60_000,
    retry: false,
  });
}

function SoonRow({ item, onOpen }: { item: UpcomingBooking; onOpen?: () => void }) {
  const t = useTranslations("bookings");
  const queryClient = useQueryClient();
  const { add, busy } = useBookingActions(item.folder_id, item.uid);
  const b = item.booking;
  const Icon = BOOKING_ICONS[b.kind];
  const cancelled = b.status === "cancelled";
  const inCalendar = item.event_id !== null;
  const where = b.kind === "flight" || b.kind === "train" || b.kind === "bus" ? bookingRoute(b, true) : b.place?.name ?? b.from?.name;

  const dismiss = async () => {
    try {
      await dismissBooking(item.key);
      bookingsChanged(queryClient);
      toast(t("soon.dismissed"), {
        action: {
          label: t("soon.undo"),
          onClick: () => void dismissBooking(item.key, false).then(() => bookingsChanged(queryClient)),
        },
      });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };

  return (
    <li className="group flex items-start gap-2 rounded-md px-2 py-1.5 hover:bg-accent/60" data-testid="soon-row">
      <Icon className="mt-0.5 size-4 shrink-0 text-primary" aria-hidden />
      <button
        type="button"
        className="min-w-0 flex-1 text-left"
        onClick={() => {
          onOpen?.();
          showMessage(item.folder_name, item.uid);
        }}
        title={t("soon.openMail", { subject: item.subject })}
      >
        <div className={cn("truncate text-sm font-medium", cancelled && "line-through")}>{bookingTitle(b, t)}</div>
        <div className="truncate text-xs text-muted-foreground">{formatBookingWhen(b)}</div>
        {where && <div className="truncate text-xs text-muted-foreground">{where}</div>}
        {cancelled && <div className="text-xs font-medium text-destructive">{t("cancelled")}</div>}
      </button>
      {inCalendar ? (
        <span className="p-1 text-muted-foreground" title={t("inCalendar")} aria-label={t("inCalendar")}>
          <CalendarCheck className="size-4" />
        </span>
      ) : (
        !cancelled && (
          <button
            type="button"
            disabled={busy !== null}
            onClick={() => void add(item)}
            className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-60"
            title={t("add")}
            aria-label={t("addNamed", { title: bookingTitle(b, t) })}
            data-testid="soon-add"
          >
            <CalendarPlus className="size-4" />
          </button>
        )
      )}
      <button
        type="button"
        onClick={() => void dismiss()}
        className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
        title={t("soon.dismiss")}
        aria-label={t("soon.dismissNamed", { title: bookingTitle(b, t) })}
        data-testid="soon-dismiss"
      >
        <X className="size-4" />
      </button>
    </li>
  );
}

/**
 * "Happening soon": flights, stays, tables and tickets found in mail for the
 * next two weeks (and those under way), soonest first. A row opens its mail;
 * + adds it to the calendar, × dismisses it.
 */
/** `titled={false}`: without its heading, under one of its own (the calendar's side panel). */
export function HappeningSoon({ className, onOpen, titled = true }: { className?: string; onOpen?: () => void; titled?: boolean }) {
  const t = useTranslations("bookings");
  const { data, isLoading } = useUpcomingBookings();
  const list = data?.bookings ?? [];
  return (
    <section aria-labelledby={titled ? "happening-soon-title" : undefined} className={cn("flex flex-col", className)} data-testid="happening-soon">
      {titled && (
        <h3 id="happening-soon-title" className="px-2 pb-0.5 text-xs font-medium text-muted-foreground">
          {t("soon.title")}
        </h3>
      )}
      {list.length === 0 ? (
        !isLoading && <p className="px-2 py-1.5 text-sm text-muted-foreground">{t("soon.empty", { days: SOON_DAYS })}</p>
      ) : (
        <ul>
          {list.map((item) => (
            <SoonRow key={`${item.key}-${item.uid}`} item={item} onOpen={onOpen} />
          ))}
        </ul>
      )}
      <p className="px-2 pt-1 text-[11px] text-muted-foreground">{t("soon.hint")}</p>
    </section>
  );
}

/** "Happening soon" in the calendar's toolbar (wide screens): the list in a popover, a dot when it has any. */
export function HappeningSoonButton({ className }: { className?: string }) {
  const t = useTranslations("bookings");
  const { data } = useUpcomingBookings();
  const count = data?.bookings.length ?? 0;
  const [open, setOpen] = useState(false);
  const label = count > 0 ? t("soon.buttonCount", { count }) : t("soon.title");
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <Button variant="outline" size="sm" className={cn("relative gap-1.5", className)} aria-label={label} title={label} data-testid="happening-soon-button">
          <Luggage className="size-4" />
          <span>{t("soon.button")}</span>
          {count > 0 && <span aria-hidden className="size-1.5 rounded-full bg-primary" />}
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          align="end"
          sideOffset={6}
          aria-label={t("soon.title")}
          className="z-[60] max-h-[min(70vh,32rem)] w-80 overflow-y-auto rounded-lg border border-border bg-background p-2 shadow-lg"
        >
          <HappeningSoon onOpen={() => setOpen(false)} />
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
