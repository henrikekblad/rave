import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { absoluteUrl, addDays, daysWithSlots, defaultRules, meetingLength, intentFromHash, linkTokenFromPath, publicBookingApi, slotGrid, slotsByDay, slugFromPath, spansValid } from "@/lib/booking";
import { formatDateRange } from "@/lib/i18n/format";
import type { PublicPageView, Slot } from "@/types/booking";
import { PublicBookingPage } from "../PublicBookingPage";
import { PublicCalendarPage, eventsByDay } from "../PublicCalendarPage";

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const SLUG = "AbCdEfGhIjKlMnOpQrStUv";
const LINK = "x".repeat(32);
const REF = `${"a".repeat(32)}.${"B".repeat(43)}`;

type Handler = (method: string, url: string, body: unknown) => Response | undefined;

function stub(handler: Handler) {
  const calls: { method: string; url: string; body?: unknown; headers?: HeadersInit }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input).replace(/^.*?\/api/, "");
      const method = init?.method ?? "GET";
      const body = init?.body ? JSON.parse(String(init.body)) : undefined;
      calls.push({ method, url, body, headers: init?.headers });
      return handler(method, url, body) ?? json(404, { error: { code: "BOOKING_NOT_FOUND" } });
    }),
  );
  return calls;
}

function wrap(ui: ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

function at(path: string) {
  window.history.replaceState(null, "", path);
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

/** A slot `days` days from today at `hour` local, `minutes` long. */
function slot(days: number, hour: number, minutes = 60, left = 1): Slot {
  const start = addDays(new Date(), days);
  start.setHours(hour, 0, 0, 0);
  return { start: start.toISOString(), end: new Date(start.getTime() + minutes * 60_000).toISOString(), left };
}

function view(p: Partial<PublicPageView> = {}): PublicPageView {
  const start = new Date(Date.now() + 2 * 86_400_000);
  start.setHours(9, 0, 0, 0);
  const end = new Date(start.getTime() + 3_600_000);
  return {
    title: "Consultation",
    description: "",
    mode: "free",
    owner_name: "Alice",
    time_zone: "UTC",
    durations: [30, 60],
    duration: 60,
    approval: false,
    book_at_once: false,
    team: "none",
    anonymous: true,
    sign_in_required: false,
    may_book: true,
    signed_in: false,
    from: new Date().toISOString(),
    to: new Date(Date.now() + 7 * 86_400_000).toISOString(),
    until: new Date(Date.now() + 60 * 86_400_000).toISOString(),
    slots: [{ start: start.toISOString(), end: end.toISOString(), left: 1 }],
    mine: [],
    questions: [],
    max_guests: 0,
    consent: null,
    ...p,
  };
}

describe("booking helpers", () => {
  it("reads addresses and the mailed links' fragments", () => {
    expect(slugFromPath(`/b/${SLUG}`)).toBe(SLUG);
    expect(slugFromPath(`/webmail/b/${SLUG}/`)).toBe(SLUG);
    expect(slugFromPath("/b/short")).toBeNull();
    expect(linkTokenFromPath(`/c/${LINK}`)).toBe(LINK);
    expect(linkTokenFromPath(`/c/${LINK}x`)).toBeNull();
    expect(intentFromHash(`#v=${REF}`)).toEqual({ kind: "verify", ref: REF });
    expect(intentFromHash(`#m=${REF}`)).toEqual({ kind: "manage", ref: REF });
    expect(intentFromHash(`#move=${"c".repeat(32)}`)).toEqual({ kind: "move", id: "c".repeat(32) });
    expect(intentFromHash("#v=junk")).toBeNull();
    expect(intentFromHash("")).toBeNull();
    expect(publicBookingApi(SLUG, "book")).toBe(`/api/public/booking/${SLUG}/book`);
    expect(publicBookingApi(SLUG, "", { from: "2027-03-01T00:00:00Z", duration: null })).toBe(`/api/public/booking/${SLUG}?from=2027-03-01T00%3A00%3A00Z`);
    expect(absoluteUrl(`/b/${SLUG}`, "https://rave.example.com/")).toBe(`https://rave.example.com/b/${SLUG}`);
    expect(absoluteUrl(`/b/${SLUG}`, null, "https://mail.example.com")).toBe(`https://mail.example.com/b/${SLUG}`);
  });

  it("makes slot grids and checks spans as the server does", () => {
    expect(slotGrid([0], "16:00", "22:00", 60).map((s) => s.start)).toEqual(["16:00", "17:00", "18:00", "19:00", "20:00", "21:00"]);
    expect(slotGrid([5, 6], "07:00", "00:00", 180).filter((s) => s.day === 5).map((s) => `${s.start}-${s.end}`)).toEqual([
      "07:00-10:00",
      "10:00-13:00",
      "13:00-16:00",
      "16:00-19:00",
      "19:00-22:00",
    ]);
    expect(slotGrid([0], "10:00", "09:00", 60)).toEqual([]);
    expect(spansValid(defaultRules("slots", "UTC").weekly, "slots")).toBe(true);
    expect(spansValid([{ day: 0, start: "09:00", end: "11:00" }, { day: 0, start: "10:00", end: "12:00" }], "slots")).toBe(false);
    expect(spansValid([{ day: 0, start: "09:00", end: "11:00" }, { day: 0, start: "10:00", end: "12:00" }], "free")).toBe(true);
    expect(spansValid([{ day: 7, start: "09:00", end: "11:00" }], "free")).toBe(false);
    expect(spansValid([], "free")).toBe(false);
  });

  it("lays out a week's days with their slots, and a page's length", () => {
    const first = addDays(new Date(2027, 2, 1), 0);
    const week = daysWithSlots(first, 7, [
      { start: new Date(2027, 2, 3, 9).toISOString(), end: new Date(2027, 2, 3, 10).toISOString(), left: 1 },
      { start: new Date(2027, 2, 3, 10).toISOString(), end: new Date(2027, 2, 3, 11).toISOString(), left: 0 },
    ]);
    expect(week.map((d) => d.slots.length)).toEqual([0, 0, 2, 0, 0, 0, 0]);
    expect(week[0].day).toBe("2027-03-01");
    expect(week[6].day).toBe("2027-03-07");
    expect(meetingLength("free", 45, [])).toBe(45);
    expect(meetingLength("slots", 30, [slot(1, 7, 180), slot(1, 10, 180)])).toBe(180);
    expect(meetingLength("slots", 30, [slot(1, 7, 180), slot(1, 10, 60)])).toBeNull();
  });

  it("groups slots and shared events by the viewer's day", () => {
    const d = (h: number, day = 1) => new Date(2027, 2, day, h).toISOString();
    const days = slotsByDay([
      { start: d(15), end: d(16), left: 1 },
      { start: d(9), end: d(10), left: 1 },
      { start: d(9, 2), end: d(10, 2), left: 0 },
    ]);
    expect(days.map((x) => x.slots.length)).toEqual([2, 1]);
    expect(days[0].slots[0].start).toBe(d(9));
    const ev = eventsByDay([
      { start: "2027-03-01", end: "2027-03-03", all_day: true, status: "busy" },
      { start: d(9, 2), end: d(10, 2), all_day: false, status: "confirmed", title: "Dentist" },
    ]);
    expect(ev.map((x) => [x.day, x.events.length])).toEqual([
      ["2027-03-01", 1],
      ["2027-03-02", 2],
    ]);
  });
});

describe("public booking page", () => {
  it("books as someone with the link and asks them to check their mail", async () => {
    at(`/b/${SLUG}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET" && url.startsWith(`/public/booking/${SLUG}?`)) return json(200, view());
      if (method === "POST" && url === `/public/booking/${SLUG}/book`)
        return json(201, { status: "unverified", booking: { ...view().slots[0], id: "a".repeat(32), status: "unverified", name: "Dana", email: "dana@example.org", note: "", cancelled_by: null, page_title: "Consultation", page_slug: SLUG, mode: "free", durations: [60], open: true } });
      return undefined;
    });
    wrap(<PublicBookingPage />);
    expect(await screen.findByTestId("booking-title")).toHaveProperty("textContent", "Consultation");
    fireEvent.click(screen.getAllByTestId("booking-slot")[0]);
    const form = screen.getByTestId("booking-form");
    const [name, email] = form.querySelectorAll("input");
    fireEvent.change(name, { target: { value: "Dana" } });
    fireEvent.change(email, { target: { value: "dana@example.org" } });
    fireEvent.submit(form);
    expect((await screen.findByTestId("booking-done")).textContent).toMatch(/check your mail/i);
    const post = calls.find((c) => c.method === "POST")!;
    // The page's language goes along: the booker's mails are in it.
    expect(post.body).toMatchObject({ start: view().slots[0].start, duration: 60, name: "Dana", email: "dana@example.org", language: "en" });
    expect((post.headers as Record<string, string>)["X-Requested-With"]).toBe("XMLHttpRequest");
  });

  it("confirms the address from the mailed link", async () => {
    at(`/b/${SLUG}#v=${REF}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET") return json(200, view());
      if (url === `/public/booking/${SLUG}/verify`)
        return json(200, { status: "confirmed", booking: { ...view().slots[0], id: "a".repeat(32), status: "confirmed", name: "Dana", email: "dana@example.org", note: "", cancelled_by: null, page_title: "Consultation", page_slug: SLUG, mode: "free", durations: [60], open: true } });
      return undefined;
    });
    wrap(<PublicBookingPage />);
    expect((await screen.findByTestId("booking-done")).textContent).toMatch(/booked/i);
    expect(calls.find((c) => c.url.endsWith("/verify"))!.body).toEqual({ ref: REF });
  });

  it("asks to sign in on a page for users of this server, without times", async () => {
    at(`/b/${SLUG}`);
    stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET") return json(200, view({ anonymous: false, may_book: false, sign_in_required: true, slots: [] }));
      return undefined;
    });
    wrap(<PublicBookingPage />);
    expect(await screen.findByTestId("booking-sign-in")).toBeTruthy();
    expect(screen.queryByTestId("booking-slot")).toBeNull();
  });

  it("says when a page is not available", async () => {
    at(`/b/${SLUG}`);
    stub((_m, url) => (url === "/auth/accounts" ? json(200, { accounts: [] }) : undefined));
    wrap(<PublicBookingPage />);
    expect((await screen.findByTestId("booking-not-available")).textContent).toMatch(/not available/i);
  });

  it("books as the signed-in user without the mail step", async () => {
    at(`/b/${SLUG}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [{ id: "acc1" }] });
      if (method === "GET" && url.startsWith(`/my-bookings/pages/${SLUG}?`)) return json(200, view({ signed_in: true }));
      if (method === "POST" && url === `/my-bookings/pages/${SLUG}`)
        return json(201, { status: "confirmed", booking: { ...view().slots[0], id: "a".repeat(32), status: "confirmed", name: "Bob", email: "bob@example.com", note: "", cancelled_by: null, page_title: "Consultation", page_slug: SLUG, mode: "free", durations: [60], open: true } });
      return undefined;
    });
    wrap(<PublicBookingPage />);
    await screen.findByTestId("booking-title");
    fireEvent.click(screen.getAllByTestId("booking-slot")[0]);
    const form = screen.getByTestId("booking-form");
    expect(form.querySelector("input[type=email]")).toBeNull();
    fireEvent.submit(form);
    await waitFor(() => expect(calls.some((c) => c.method === "POST" && c.url === `/my-bookings/pages/${SLUG}`)).toBe(true));
    const post = calls.find((c) => c.method === "POST")!;
    expect((post.headers as Record<string, string>)["X-Active-Account"]).toBe("acc1");
    expect((await screen.findByTestId("booking-done")).textContent).toMatch(/booked/i);
  });
});

describe("public booking page, choosing a time", () => {
  function page(p: Partial<PublicPageView> = {}, show = true) {
    at(`/b/${SLUG}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET" && url.startsWith(`/public/booking/${SLUG}?`)) return json(200, view(p));
      return undefined;
    });
    if (show) wrap(<PublicBookingPage />);
    return calls;
  }

  it("shows the length under the title before a time is chosen", async () => {
    page();
    await screen.findByTestId("booking-title");
    const length = screen.getByTestId("booking-length");
    expect(length.textContent).toBe("1 hour");
    expect(length.closest("header")).toBeTruthy();
    expect(screen.queryByTestId("booking-form")).toBeNull();
  });

  it("gives a fixed-slot page's slot length, the same for all", async () => {
    page({ mode: "slots", durations: [], duration: 0, slots: [slot(1, 7, 30), slot(1, 8, 30)] });
    expect((await screen.findByTestId("booking-length")).textContent).toBe("30 min");
  });

  it("marks the days with free times and shows one day's times at a time", async () => {
    page({ slots: [slot(1, 9), slot(1, 10), slot(3, 14), slot(3, 15), slot(3, 16)] });
    await screen.findByTestId("booking-title");
    const days = screen.getAllByTestId("booking-day") as HTMLButtonElement[];
    expect(days).toHaveLength(7);
    // Today and the days without times cannot be picked.
    expect(days.map((d) => d.disabled)).toEqual([true, false, true, false, true, true, true]);
    expect(days[1].getAttribute("aria-label")).toMatch(/2 free times/);
    expect(days[0].getAttribute("aria-label")).toMatch(/no free times/);
    // The first day with times is shown at once.
    expect(days[1].getAttribute("aria-pressed")).toBe("true");
    expect(screen.getAllByTestId("booking-slot")).toHaveLength(2);
    fireEvent.click(days[3]);
    expect(days[3].getAttribute("aria-pressed")).toBe("true");
    expect(days[1].getAttribute("aria-pressed")).toBe("false");
    expect(screen.getAllByTestId("booking-slot")).toHaveLength(3);
    expect(screen.getByTestId("booking-day-title").textContent).toBeTruthy();
  });

  it("names the week shown between the arrows, the time zone below it", async () => {
    const calls = page({ slots: [slot(1, 9)] });
    await screen.findByTestId("booking-title");
    const today = addDays(new Date(), 0);
    expect(screen.getByTestId("booking-week").textContent).toBe(formatDateRange(today, addDays(today, 6), "dayMonthLong"));
    const zone = screen.getByTestId("booking-zone");
    expect(screen.getByTestId("booking-week").compareDocumentPosition(zone) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /later/i }));
    expect(screen.getByTestId("booking-week").textContent).toBe(formatDateRange(addDays(today, 7), addDays(today, 13), "dayMonthLong"));
    await waitFor(() => expect(calls.filter((c) => c.url.startsWith(`/public/booking/${SLUG}?`))).toHaveLength(2));
  });

  it("opens the form right after the day's times, and Choose another time closes it", async () => {
    page({ slots: [slot(1, 9), slot(1, 10)], mine: [] });
    await screen.findByTestId("booking-title");
    fireEvent.click(screen.getAllByTestId("booking-slot")[1]);
    const panel = screen.getByTestId("booking-day-panel");
    const times = screen.getByTestId("booking-times");
    const form = screen.getByTestId("booking-form");
    // In the day's panel, after its times: below them on a phone, beside them (two columns) when wide.
    expect(form.parentElement).toBe(panel);
    expect(times.compareDocumentPosition(form) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(panel.className).toMatch(/sm:grid-cols-/);
    expect(screen.getAllByTestId("booking-slot")[1].getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Choose another time" }));
    expect(screen.queryByTestId("booking-form")).toBeNull();
    expect(screen.queryByRole("button", { name: "Back" })).toBeNull();
  });

  it("gives times equal widths in a grid", async () => {
    page({ slots: [slot(1, 9), slot(1, 10)] });
    await screen.findByTestId("booking-title");
    expect(screen.getByTestId("booking-times").className).toMatch(/grid-cols-\[repeat\(auto-fill/);
    for (const b of screen.getAllByTestId("booking-slot")) expect(b.className).toMatch(/\bw-full\b/);
  });

  it("follows the visitor's browser language, with no account", async () => {
    page({}, false);
    vi.spyOn(navigator, "languages", "get").mockReturnValue(["sv-SE"]);
    vi.resetModules();
    try {
      const runtime = await import("@/lib/i18n/runtime");
      await vi.waitFor(() => expect(runtime.getI18nState().ready).toBe(true));
      const { I18nProvider } = await import("@/components/I18nProvider");
      const { PublicBookingPage: Page } = await import("../PublicBookingPage");
      render(
        <I18nProvider>
          <Page />
        </I18nProvider>,
      );
      expect(await screen.findByText("Välj en tid")).toBeTruthy();
      expect(screen.getByTestId("booking-length").textContent).toBe("1 timme");
    } finally {
      vi.restoreAllMocks();
      vi.resetModules();
    }
  });
});

describe("share link page", () => {
  it("shows busy blocks and the feed address", async () => {
    at(`/c/${LINK}`);
    const start = new Date(Date.now() + 86_400_000);
    start.setHours(9, 0, 0, 0);
    stub((_m, url) =>
      url.startsWith(`/public/calendar/${LINK}?`)
        ? json(200, { name: "Family", level: "busy", time_zone: "UTC", from: "", to: "", events: [{ start: start.toISOString(), end: new Date(start.getTime() + 3_600_000).toISOString(), all_day: false, status: "busy" }] })
        : undefined,
    );
    wrap(<PublicCalendarPage />);
    expect(await screen.findByText("Family")).toBeTruthy();
    expect(screen.getByText("Busy")).toBeTruthy();
    expect(screen.getByTestId("calendar-link-feed").textContent).toContain(`/api/public/calendar/${LINK}/calendar.ics`);
  });

  it("says when a link is gone", async () => {
    at(`/c/${LINK}`);
    stub(() => json(404, { error: { code: "BOOKING_NOT_FOUND" } }));
    wrap(<PublicCalendarPage />);
    expect((await screen.findByTestId("calendar-link-not-available")).textContent).toMatch(/not available/i);
  });
});
