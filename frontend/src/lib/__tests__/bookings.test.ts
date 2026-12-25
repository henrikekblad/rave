import { describe, expect, it } from "vitest";
import { translate } from "@/lib/i18n";
import { appLocale } from "@/lib/dateLocale";
import { bookingDescription, bookingTitle, formatBookingWhen, type Booking } from "../bookings";

const t = translate("bookings");

function booking(over: Partial<Booking>): Booking {
  return {
    kind: "lodging",
    status: "confirmed",
    name: "Hotel Example Harbour",
    number: null,
    from: null,
    to: null,
    place: { name: "Hotel Example Harbour", code: null, address: "1 Harbour Street, 12345 Exampleville" },
    start: "2027-02-10T15:00",
    start_offset: 60,
    end: "2027-02-12T11:00",
    end_offset: 60,
    reference: "H-778201",
    seat: null,
    gate: null,
    party_size: null,
    people: [],
    url: null,
    ...over,
  };
}

describe("bookings", () => {
  it("titles each kind", () => {
    expect(bookingTitle(booking({}), t)).toBe("Hotel Example Harbour");
    expect(bookingTitle(booking({ kind: "train", number: "421", from: { name: "Example Central", code: null, address: null }, to: { name: "Sample Junction", code: null, address: null } }), t)).toBe(
      "Train 421 Example Central → Sample Junction",
    );
    expect(bookingTitle(booking({ kind: "rental_car", name: "Example Cars" }), t)).toBe("Rental car: Example Cars");
    expect(bookingTitle(booking({ kind: "restaurant", name: null }), t)).toBe("Table booking");
  });

  it("writes the calendar description", () => {
    const d = bookingDescription(booking({ party_size: 2, url: "https://hotel.example.com/b/1" }), t);
    expect(d.split("\n")).toEqual(["Booking reference: H-778201", "1 Harbour Street, 12345 Exampleville", "2 guests", "https://hotel.example.com/b/1"]);
  });

  it("formats times on the wall clock, and stays by dates", () => {
    const time = (h: number, m: number) => new Date(2027, 0, 1, h, m).toLocaleTimeString(appLocale(), { hour: "2-digit", minute: "2-digit" });
    expect(formatBookingWhen(booking({}))).toContain(`${time(15, 0)} – `);
    expect(formatBookingWhen(booking({}))).toMatch(new RegExp(`${time(11, 0)}$`));
    expect(formatBookingWhen(booking({ kind: "flight", start: "2027-01-12T07:05", end: "2027-01-12T08:15" }))).toMatch(new RegExp(`, ${time(7, 5)}–${time(8, 15)}$`));
    expect(formatBookingWhen(booking({ start: "2027-02-10", end: "2027-02-12" }))).toMatch(/ – /);
    expect(formatBookingWhen(booking({ start: "soon", end: null }))).toBe("soon");
  });
});
