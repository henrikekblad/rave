/**
 * Bookings found in mail (flights, trains, buses, hotel stays, tables,
 * tickets, rental cars; the server reads them from the mail's schema.org
 * data): their API, query keys, and the texts the reading pane, "Happening
 * soon" and the calendar event show, in the user's language.
 */
import type { QueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost } from "@/lib/api";
import { appLocale } from "@/lib/dateLocale";
import type { useTranslations } from "@/lib/i18n";
import type { Booking } from "@/types/generated/Booking";
import type { FoundBooking } from "@/types/generated/FoundBooking";
import type { MessageDetail } from "@/types/message";
import type { MessageBookingsResponse } from "@/types/generated/MessageBookingsResponse";
import type { UpcomingBookingsResponse } from "@/types/generated/UpcomingBookingsResponse";

export type { Booking, FoundBooking };
export type { UpcomingBooking } from "@/types/generated/UpcomingBooking";

type T = ReturnType<typeof useTranslations<"bookings">>;

/** Days "Happening soon" looks ahead. */
export const SOON_DAYS = 14;

export const bookingKeys = {
  all: ["bookings"] as const,
  message: (folderName: string, uid: number) => ["bookings", "message", folderName, uid] as const,
  upcoming: (days: number) => ["bookings", "upcoming", days] as const,
};

const base = (folderId: string, uid: number) => `/messages/${encodeURIComponent(folderId)}/${uid}/bookings`;

export function fetchMessageBookings(folderId: string, uid: number): Promise<MessageBookingsResponse> {
  return apiGet<MessageBookingsResponse>(base(folderId, uid));
}

export function fetchUpcomingBookings(days: number): Promise<UpcomingBookingsResponse> {
  return apiGet<UpcomingBookingsResponse>(`/bookings/upcoming?days=${days}`);
}

/** Adds booking `idx` of the message to the calendar (or updates the event made from it). */
export function addBookingToCalendar(
  folderId: string,
  uid: number,
  found: FoundBooking,
  t: T,
  calendar?: number,
): Promise<{ event_id: string; updated: boolean }> {
  return apiPost(`${base(folderId, uid)}/${found.idx}/calendar`, {
    calendar,
    time_zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    title: bookingTitle(found.booking, t),
    description: bookingDescription(found.booking, t),
  });
}

export function removeBookingFromCalendar(folderId: string, uid: number, idx: number): Promise<{ removed: boolean }> {
  return apiDelete(`${base(folderId, uid)}/${idx}/calendar`);
}

export function dismissBooking(key: string, dismissed = true): Promise<unknown> {
  return apiPost(`/bookings/${encodeURIComponent(key)}/dismiss`, { dismissed });
}

/** After a change: the reading pane's card, "Happening soon" and the calendar load again. */
export function bookingsChanged(queryClient: QueryClient): void {
  void queryClient.invalidateQueries({ queryKey: bookingKeys.all });
  void queryClient.invalidateQueries({ queryKey: ["calendar-events"] });
}

/**
 * `BookingsFound`: reading a message's attachments (Wallet passes, barcodes)
 * after it was opened, or by the deep indexing, changed its bookings; `count`
 * how many it has now.
 */
export interface BookingsFoundEvent {
  type: "BookingsFound";
  data?: { folder?: string; uid?: number; count?: number };
}

/**
 * The open reading pane shows the card at once (the message's count, its
 * bookings), and "Happening soon" loads again.
 */
export function applyBookingsFound(queryClient: QueryClient, event: BookingsFoundEvent): void {
  const { folder, uid, count } = event.data ?? {};
  if (folder !== undefined && uid !== undefined) {
    const messageKey = ["message", folder, uid];
    const detail = queryClient.getQueryData<MessageDetail>(messageKey);
    if (detail && count !== undefined) {
      queryClient.setQueryData<MessageDetail>(messageKey, { ...detail, bookings: count });
    } else {
      // Not answered yet (the attachments were read first): ask again.
      void queryClient.invalidateQueries({ queryKey: messageKey });
    }
    void queryClient.invalidateQueries({ queryKey: bookingKeys.message(folder, uid) });
  }
  void queryClient.invalidateQueries({ queryKey: ["bookings", "upcoming"] });
}

// ---------------------------------------------------------------------------
// Texts
// ---------------------------------------------------------------------------

/** "ARN → CPH" (codes when known, else names). */
export function bookingRoute(b: Booking, long = false): string | null {
  const name = (p: Booking["from"]) => (long ? p?.name ?? p?.code : p?.code ?? p?.name) ?? null;
  const from = name(b.from);
  const to = name(b.to);
  return from && to ? `${from} → ${to}` : null;
}

/** "Flight EX 1415 ARN → CPH", "Hotel Example Harbour", ... */
export function bookingTitle(b: Booking, t: T): string {
  const route = bookingRoute(b);
  const what = [b.number ?? b.name, route].filter(Boolean).join(" ");
  switch (b.kind) {
    case "flight":
      return t("title.flight", { what });
    case "train":
      return t("title.train", { what });
    case "bus":
      return t("title.bus", { what });
    case "rental_car":
      return b.name ? t("title.rentalCar", { what: b.name }) : t("kind.rentalCar");
    default:
      return b.name ?? t(`kind.${b.kind}`);
  }
}

/** The lines under the title: the full route or place, gate and seat, people. */
export function bookingDetails(b: Booking, t: T): string[] {
  const lines: string[] = [];
  const route = bookingRoute(b, true);
  const travel = b.kind === "flight" || b.kind === "train" || b.kind === "bus";
  if (travel) {
    const carrier = b.number && b.name ? b.name : null;
    const line = [carrier, route].filter(Boolean).join(" · ");
    if (line) lines.push(line);
  } else if (b.kind === "rental_car") {
    const pick = b.from?.name ?? b.from?.address;
    const drop = b.to?.name ?? b.to?.address;
    if (pick) lines.push(t("pickup", { place: pick }));
    if (drop && drop !== pick) lines.push(t("dropoff", { place: drop }));
  } else {
    const where = b.place?.address ?? (b.place?.name !== b.name ? b.place?.name : null);
    if (where) lines.push(where);
  }
  const extra = [
    b.gate,
    b.seat ? t("seat", { seat: b.seat }) : null,
    b.party_size ? t("party", { count: b.party_size }) : null,
  ].filter(Boolean);
  if (extra.length) lines.push(extra.join(" · "));
  if (b.people.length) lines.push(b.people.join(", "));
  return lines;
}

/** The calendar event's description. */
export function bookingDescription(b: Booking, t: T): string {
  const lines = [b.reference ? t("reference", { reference: b.reference }) : null, ...bookingDetails(b, t)];
  if (b.kind === "lodging" || b.kind === "restaurant" || b.kind === "event") {
    const where = b.place?.address;
    if (where && !lines.includes(where)) lines.push(where);
  }
  if (b.url) lines.push(b.url);
  return lines.filter(Boolean).join("\n");
}

function wall(v: string): Date | null {
  const m = v.match(/^(\d{4})-(\d{2})-(\d{2})(?:T(\d{2}):(\d{2}))?$/);
  if (!m) return null;
  return new Date(+m[1], +m[2] - 1, +m[3], m[4] ? +m[4] : 0, m[5] ? +m[5] : 0);
}

/**
 * When, on the clock where it happens (a flight's departure in the
 * departure's time, its arrival in the arrival's): "Tue 12 Jan 2027,
 * 07:05–08:15"; days for a stay by dates.
 */
export function formatBookingWhen(b: Booking): string {
  const s = wall(b.start);
  if (!s) return b.start;
  const e = b.end ? wall(b.end) : null;
  const dateFmt: Intl.DateTimeFormatOptions = { weekday: "short", day: "numeric", month: "short", year: "numeric" };
  const timeFmt: Intl.DateTimeFormatOptions = { hour: "2-digit", minute: "2-digit" };
  const date = (d: Date) => d.toLocaleDateString(appLocale(), dateFmt);
  const time = (d: Date) => d.toLocaleTimeString(appLocale(), timeFmt);
  const dateOnly = b.start.length === 10;
  if (dateOnly) {
    return e && e.toDateString() !== s.toDateString() ? `${date(s)} – ${date(e)}` : date(s);
  }
  let out = `${date(s)}, ${time(s)}`;
  if (e) out += e.toDateString() === s.toDateString() ? `–${time(e)}` : ` – ${date(e)}, ${time(e)}`;
  return out;
}
