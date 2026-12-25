import { describe, it, expect, vi, beforeEach } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { FoundBooking } from "@/lib/bookings";
import { BookingCard } from "../BookingCard";

vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));
vi.mock("@/components/calendar/CalendarChoice", () => ({ CalendarChoice: () => null, calendarChoiceBody: () => ({}) }));

const api = vi.hoisted(() => ({
  bookings: [] as unknown[],
  post: vi.fn<(path: string, body?: unknown) => Promise<unknown>>(async () => ({ event_id: "ev-1", updated: false })),
  del: vi.fn<(path: string) => Promise<unknown>>(async () => ({ removed: true })),
}));
vi.mock("@/lib/api", async (orig) => ({
  ...(await orig<typeof import("@/lib/api")>()),
  apiGet: async () => ({ bookings: api.bookings }),
  apiPost: (path: string, body?: unknown) => api.post(path, body),
  apiDelete: (path: string) => api.del(path),
}));

function flight(over: Partial<FoundBooking> = {}): FoundBooking {
  return {
    idx: 0,
    key: "abc123",
    event_id: null,
    dismissed: false,
    booking: {
      kind: "flight",
      status: "confirmed",
      name: "Example Air",
      number: "EX 1415",
      from: { name: "Stockholm Arlanda", code: "ARN", address: null },
      to: { name: "Copenhagen Kastrup", code: "CPH", address: null },
      place: null,
      start: "2027-01-12T07:05",
      start_offset: 60,
      end: "2027-01-12T08:15",
      end_offset: 60,
      reference: "XK4P2Q",
      seat: "12A",
      gate: "T5",
      party_size: null,
      people: ["Alice Example", "Bob Example"],
      url: null,
    },
    ...over,
  };
}

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <BookingCard folderId="fid" folderName="INBOX" uid={7} />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  api.post.mockClear();
  api.del.mockClear();
});

describe("BookingCard", () => {
  it("shows a flight on the clock where it leaves and adds it to the calendar", async () => {
    api.bookings = [flight()];
    show();
    expect(await screen.findByText("Flight EX 1415 ARN → CPH")).toBeTruthy();
    expect(screen.getByText(/07:05.*–.*08:15/)).toBeTruthy();
    expect(screen.getByText("Example Air · Stockholm Arlanda → Copenhagen Kastrup")).toBeTruthy();
    expect(screen.getByText("T5 · Seat 12A")).toBeTruthy();
    expect(screen.getByText("Alice Example, Bob Example")).toBeTruthy();
    expect(screen.getByText("Booking reference: XK4P2Q")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Add to calendar" }));
    await waitFor(() => expect(api.post).toHaveBeenCalledTimes(1));
    const [path, body] = api.post.mock.calls[0];
    expect(path).toBe("/messages/fid/7/bookings/0/calendar");
    expect(body).toMatchObject({ title: "Flight EX 1415 ARN → CPH" });
    expect((body as { description: string }).description).toContain("Booking reference: XK4P2Q");
    expect((body as { time_zone: string }).time_zone).toBeTruthy();
  });

  it("offers an update once it is in the calendar, and removal when cancelled", async () => {
    api.bookings = [
      flight({ event_id: "ev-1" }),
      flight({ idx: 1, key: "def", event_id: "ev-2", booking: { ...flight().booking, status: "cancelled", number: "EX 1416" } }),
    ];
    show();
    expect(await screen.findByRole("button", { name: "Update in calendar" })).toBeTruthy();
    expect(screen.getAllByTestId("booking-in-calendar")).toHaveLength(2);
    expect(screen.getByText("Cancelled")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Remove from calendar" }));
    await waitFor(() => expect(api.del).toHaveBeenCalledWith("/messages/fid/7/bookings/1/calendar"));
  });

  it("shows nothing without bookings", async () => {
    api.bookings = [];
    const { container } = show();
    await waitFor(() => expect(container.textContent).toBe(""));
  });
});
