import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ConfirmDialogHost } from "@/components/shared/ConfirmDialog";
import { NewEventButton } from "@/components/calendar/NewEventButton";
import { defaultRules } from "@/lib/booking";
import { useCalendarStore } from "@/stores/useCalendarStore";
import type { CalendarLink, ListedBookingPage } from "@/types/booking";
import type { OwnerPoll, PollSummary } from "@/types/poll";
import { BookingsHubEntry, BookingsHubHost, useBookingsHub } from "../BookingsHub";

/*
 * Bookings and polls (board card #342): every booking page, share link and
 * poll of the user's calendars in one overview, what waits for them marked,
 * and + Meeting poll / + Booking page with a choice of their own calendars.
 */

const clip = vi.hoisted(() => ({ copyText: vi.fn(async () => true) }));
vi.mock("@/lib/clipboard", () => clip);

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

type Handler = (method: string, url: string, body: unknown) => Response | undefined;

function stub(handler: Handler) {
  const calls: { method: string; url: string; body?: unknown }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input).replace(/^.*?\/api/, "");
      const method = init?.method ?? "GET";
      const body = init?.body ? JSON.parse(String(init.body)) : undefined;
      calls.push({ method, url, body });
      return handler(method, url, body) ?? json(404, { error: { code: "NOT_FOUND" } });
    }),
  );
  return calls;
}

function wrap(ui: ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      {ui}
      <BookingsHubHost />
      <ConfirmDialogHost />
    </QueryClientProvider>,
  );
}

const SLUG = (c: string) => c.repeat(22);

function poll(id: number, p: Partial<PollSummary>): PollSummary {
  return {
    id,
    slug: SLUG(String.fromCharCode(64 + id)),
    calendar_id: 1,
    title: `Poll ${id}`,
    description: "",
    location: "",
    time_zone: "UTC",
    audience: "link",
    show_votes: true,
    deadline: null,
    auto_pick: false,
    status: "open",
    chosen_option: null,
    created_at: 1,
    updated_at: 1,
    path: `/p/${SLUG(String.fromCharCode(64 + id))}`,
    options: 2,
    participants: 3,
    answered: 1,
    picked: null,
    waiting: false,
    ...p,
  };
}

const page: ListedBookingPage = {
  id: 7,
  slug: SLUG("b"),
  calendar_id: 4,
  mode: "free",
  title: "Interview",
  description: "",
  enabled: true,
  audience: "server",
  allowed: [],
  rules: { ...defaultRules("free", "UTC"), team: "round_robin" },
  created_at: 1,
  updated_at: 1,
  path: `/b/${SLUG("b")}`,
  coming: 3,
  pending: 1,
};

const link: CalendarLink = { id: 9, token: "t".repeat(32), calendar_id: 1, level: "titles", created_at: 1, last_used_at: null, path: `/c/${"t".repeat(32)}`, feed: `/api/public/calendar/${"t".repeat(32)}/calendar.ics` };

const ownerPoll = { ...poll(5, {}), options: [], participants: [], comments: [], event_id: null } as unknown as OwnerPoll;

function server({ booking = true, polls = [poll(2, { title: "Lunch", status: "decided", picked: { start: "2027-03-01T11:00:00Z", end: "2027-03-01T12:00:00Z" } }), poll(5, { title: "Planning", status: "closed", waiting: true, calendar_id: 4 })] } = {}) {
  return stub((method, url, body) => {
    if (url === "/health") return json(200, { status: "ok", capabilities: booking ? ["calendar_booking"] : [] });
    if (url === "/calendar/calendars")
      return json(200, {
        own: [
          { id: 4, uid: "u4", name: "Work", color: "green", default: false, position: 0, events: 0, members: 0 },
          { id: 1, uid: "u1", name: "", color: "blue", default: true, position: 1, events: 0, members: 0 },
        ],
        // Shared with the user: no pages or polls of theirs can go there.
        shared_with_me: [{ share: 3, calendar_id: 8, name: "Family", owner_login: "bob@example.com", owner_name: "Bob", role: "write", available: true }],
      });
    if (url === "/calendar/booking-pages" && method === "GET") return json(200, { pages: [page], links: [link], public: true, links_on: true, base: "https://mail.example.com" });
    if (url === "/calendar/polls" && method === "GET") return json(200, { polls, public: true, base: "https://mail.example.com" });
    if (url === "/calendar/polls/5" && method === "GET") return json(200, ownerPoll);
    if (url === "/calendar/polls" && method === "POST") return json(201, { ...ownerPoll, id: 11, ...(body as object) });
  });
}

beforeEach(() => {
  useBookingsHub.setState({ view: null, direct: false });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("the overview of bookings and polls", () => {
  it("lists polls (waiting first), pages and links with their calendar and status", async () => {
    server();
    wrap(null);
    act(() => useBookingsHub.getState().open());
    const polls = await screen.findAllByTestId("hub-poll");
    expect(polls.map((p) => p.querySelector("p")?.textContent)).toEqual(["Planning", "Lunch"]);
    expect(polls[0].dataset.waiting).toBe("true");
    expect(polls[0].textContent).toContain("Work · Waiting for you to pick a time");
    expect(polls[1].textContent).toMatch(/Picked: /);
    const p = (await screen.findByTestId("hub-page")).textContent ?? "";
    expect(p).toContain("Work · Team, in turn · 3 bookings coming · 1 to approve");
    const l = screen.getByTestId("hub-link");
    // The default calendar without a name of its own.
    expect(l.textContent).toContain("Times and titles");
  });

  it("copies a link, opens the public page, and opens a poll's details and back", async () => {
    server();
    wrap(null);
    act(() => useBookingsHub.getState().open());
    const planning = (await screen.findAllByTestId("hub-poll"))[0];
    fireEvent.click(within(planning).getByRole("button", { name: "Copy link" }));
    await waitFor(() => expect(clip.copyText).toHaveBeenCalledWith(`https://mail.example.com/p/${SLUG("E")}`));
    expect(within(screen.getByTestId("hub-page")).getByRole("link", { name: "Open the page" }).getAttribute("href")).toBe(`https://mail.example.com/b/${SLUG("b")}`);

    fireEvent.click(within(planning).getByRole("button", { name: "Open" }));
    expect(await screen.findByTestId("poll-details")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Bookings and polls" }));
    expect(await screen.findByTestId("hub-list")).toBeTruthy();

    // A page opens its own form (the one the calendar's dialog has).
    fireEvent.click(within(screen.getByTestId("hub-page")).getByRole("button", { name: "Edit" }));
    expect(await screen.findByTestId("booking-page-form")).toBeTruthy();
  });

  it("marks what waits in the side panel's entry, and has none without booking pages", async () => {
    server();
    const { unmount } = wrap(<BookingsHubEntry />);
    // One poll to pick a time for, one booking to approve.
    expect((await screen.findByTestId("bookings-hub-count")).textContent).toBe("2");
    fireEvent.click(screen.getByTestId("bookings-hub-entry"));
    expect(await screen.findByTestId("hub-list")).toBeTruthy();
    unmount();
    act(() => useBookingsHub.getState().close());

    const calls = server({ booking: false });
    wrap(<BookingsHubEntry />);
    await waitFor(() => expect(calls.some((c) => c.url === "/health")).toBe(true));
    expect(screen.queryByTestId("bookings-hub-entry")).toBeNull();
    expect(calls.some((c) => c.url === "/calendar/polls")).toBe(false);
  });
});

describe("the new-event menu", () => {
  it("keeps the plain click for a new event", async () => {
    server();
    const openEventForm = vi.fn();
    useCalendarStore.setState({ openEventForm });
    wrap(<NewEventButton />);
    fireEvent.click(screen.getByRole("button", { name: "New event" }));
    expect(openEventForm).toHaveBeenCalled();
  });

  it("opens a meeting poll on the default calendar, offering only the user's own calendars", async () => {
    const calls = server();
    wrap(<NewEventButton />);
    fireEvent.click(await screen.findByTestId("new-event-menu"));
    fireEvent.click(screen.getByTestId("new-menu-poll"));
    const choice = (await screen.findByTestId("hub-calendar")) as HTMLSelectElement;
    expect(choice.value).toBe("1");
    // Work and the default calendar; not Bob's calendar shared with the user.
    expect([...choice.options].map((o) => o.value)).toEqual(["4", "1"]);
    expect(choice.textContent).not.toContain("Family");

    fireEvent.change(choice, { target: { value: "4" } });
    fireEvent.change(screen.getByTestId("poll-form-title"), { target: { value: "Planning" } });
    fireEvent.submit(screen.getByTestId("poll-form"));
    await waitFor(() => expect(calls.some((c) => c.method === "POST" && c.url === "/calendar/polls")).toBe(true));
    expect((calls.find((c) => c.method === "POST")!.body as { calendar_id: number }).calendar_id).toBe(4);
  });

  it("opens a booking page with the calendar and kind chosen, and cancelling closes it", async () => {
    server();
    wrap(<NewEventButton />);
    fireEvent.click(await screen.findByTestId("new-event-menu"));
    fireEvent.click(screen.getByTestId("new-menu-page"));
    expect(((await screen.findByTestId("hub-calendar")) as HTMLSelectElement).value).toBe("1");
    expect(screen.getByTestId("booking-hours")).toBeTruthy();
    fireEvent.click(screen.getByTestId("hub-mode-slots"));
    expect(screen.getByTestId("booking-slots-editor")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByTestId("bookings-hub")).toBeNull());
  });

  it("is a plain button where the server has no booking pages", async () => {
    const calls = server({ booking: false });
    wrap(<NewEventButton />);
    await waitFor(() => expect(calls.some((c) => c.url === "/health")).toBe(true));
    expect(screen.queryByTestId("new-event-menu")).toBeNull();
  });
});
