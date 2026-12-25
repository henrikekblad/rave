"use client";

import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { BedDouble, Bus, CalendarCheck, CalendarPlus, Car, Plane, Ticket, TrainFront, UtensilsCrossed, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { errorMessage } from "@/lib/apiErrors";
import {
  addBookingToCalendar,
  bookingDetails,
  bookingKeys,
  bookingsChanged,
  bookingTitle,
  fetchMessageBookings,
  formatBookingWhen,
  removeBookingFromCalendar,
  type Booking,
  type FoundBooking,
} from "@/lib/bookings";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { CalendarChoice, calendarChoiceBody } from "@/components/calendar/CalendarChoice";

export const BOOKING_ICONS: Record<Booking["kind"], LucideIcon> = {
  flight: Plane,
  train: TrainFront,
  bus: Bus,
  lodging: BedDouble,
  restaurant: UtensilsCrossed,
  event: Ticket,
  rental_car: Car,
};

/** Add to calendar (or update the event made before); a cancelled booking's event taken out. */
export function useBookingActions(folderId: string, uid: number) {
  const queryClient = useQueryClient();
  const t = useTranslations("bookings");
  const [busy, setBusy] = useState<number | null>(null);
  const add = async (found: FoundBooking, calendar?: number) => {
    setBusy(found.idx);
    try {
      const res = await addBookingToCalendar(folderId, uid, found, t, calendar);
      toast.success(res.updated ? t("updated") : t("added"));
      bookingsChanged(queryClient);
    } catch (e) {
      toast.error(t("addFailed", { error: errorMessage(e) }));
    } finally {
      setBusy(null);
    }
  };
  const remove = async (found: FoundBooking) => {
    setBusy(found.idx);
    try {
      await removeBookingFromCalendar(folderId, uid, found.idx);
      toast.success(t("removed"));
      bookingsChanged(queryClient);
    } catch (e) {
      toast.error(t("removeFailed", { error: errorMessage(e) }));
    } finally {
      setBusy(null);
    }
  };
  return { add, remove, busy };
}

function BookingRow({
  found,
  busy,
  onAdd,
  onRemove,
}: {
  found: FoundBooking;
  busy: boolean;
  onAdd: (calendar?: number) => void;
  onRemove: () => void;
}) {
  const t = useTranslations("bookings");
  const [calendar, setCalendar] = useState("");
  const b = found.booking;
  const Icon = BOOKING_ICONS[b.kind];
  const cancelled = b.status === "cancelled";
  const inCalendar = found.event_id !== null;
  return (
    <li className="flex items-start gap-3" data-testid="booking-row">
      <Icon className="mt-0.5 size-5 shrink-0 text-primary" aria-hidden />
      <div className="min-w-0 flex-1 space-y-0.5">
        <div className="flex flex-wrap items-baseline gap-x-2">
          <span className={cn("text-sm font-semibold", cancelled && "line-through")}>{bookingTitle(b, t)}</span>
          {cancelled && <span className="text-xs font-medium text-destructive">{t("cancelled")}</span>}
          {b.status === "pending" && <span className="text-xs text-muted-foreground">{t("pending")}</span>}
        </div>
        <div className="text-sm">{formatBookingWhen(b)}</div>
        {bookingDetails(b, t).map((line) => (
          <div key={line} className="truncate text-xs text-muted-foreground">
            {line}
          </div>
        ))}
        {b.reference && <div className="text-xs text-muted-foreground">{t("reference", { reference: b.reference })}</div>}
        <div className="flex flex-wrap items-center gap-2 pt-1.5">
          {inCalendar && (
            <span className="inline-flex items-center gap-1 text-xs text-muted-foreground" data-testid="booking-in-calendar">
              <CalendarCheck className="size-3.5" />
              {t("inCalendar")}
            </span>
          )}
          {cancelled ? (
            inCalendar && (
              <button
                type="button"
                disabled={busy}
                onClick={onRemove}
                className="inline-flex items-center gap-1.5 rounded-md border border-border bg-background px-3 py-1.5 text-xs font-medium hover:bg-accent disabled:opacity-60"
              >
                {t("remove")}
              </button>
            )
          ) : (
            <>
              <button
                type="button"
                disabled={busy}
                onClick={() => onAdd(calendarChoiceBody(calendar).calendar)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-md border px-3 py-1.5 text-xs font-medium transition-colors disabled:opacity-60",
                  inCalendar ? "border-border bg-background hover:bg-accent" : "border-primary bg-primary text-primary-foreground hover:bg-primary/90",
                )}
                data-testid="booking-add"
              >
                <CalendarPlus className="size-3.5" />
                {busy ? t("adding") : inCalendar ? t("update") : t("add")}
              </button>
              {!inCalendar && <CalendarChoice value={calendar} onChange={setCalendar} testId="booking-calendar-choice" />}
            </>
          )}
        </div>
      </div>
    </li>
  );
}

/**
 * Bookings the server found in the open message (flight, hotel, table,
 * ticket...), each with *Add to calendar*; added again it updates the event.
 */
export function BookingCard({ folderId, folderName, uid }: { folderId: string; folderName: string; uid: number }) {
  const { data } = useQuery({
    queryKey: bookingKeys.message(folderName, uid),
    queryFn: () => fetchMessageBookings(folderId, uid),
    retry: false,
    staleTime: 60_000,
  });
  const { add, remove, busy } = useBookingActions(folderId, uid);
  const t = useTranslations("bookings");
  if (!data || data.bookings.length === 0) return null;
  return (
    <section aria-label={t("label")} className="mx-4 mt-3 shrink-0 rounded-lg border border-border bg-muted/30 p-3" data-testid="booking-card">
      <ul className="space-y-3">
        {data.bookings.map((found) => (
          <BookingRow
            key={found.idx}
            found={found}
            busy={busy === found.idx}
            onAdd={(calendar) => void add(found, calendar)}
            onRemove={() => void remove(found)}
          />
        ))}
      </ul>
    </section>
  );
}
