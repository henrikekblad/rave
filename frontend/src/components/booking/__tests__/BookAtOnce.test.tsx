import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { addDays } from "@/lib/booking";
import type { PublicPageView } from "@/types/booking";
import { BookingPageForm } from "../BookingPageForm";
import { PublicBookingPage } from "../PublicBookingPage";

/*
 * A page where people with the link book at once, without confirming their
 * address by mail: the owner chooses it (guests then need approval), and
 * the public page says the time is booked rather than "check your mail".
 */

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const SLUG = "AbCdEfGhIjKlMnOpQrStUv";

function stub(handler: (method: string, url: string) => Response | undefined) {
  const calls: { method: string; url: string; body?: unknown }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input).replace(/^.*?\/api/, "");
      const method = init?.method ?? "GET";
      calls.push({ method, url, body: init?.body ? JSON.parse(String(init.body)) : undefined });
      return handler(method, url) ?? json(404, { error: { code: "NOT_FOUND" } });
    }),
  );
  return calls;
}

function wrap(ui: ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("the owner's choice", () => {
  function form() {
    const calls = stub((method, url) => (method === "POST" && url === "/calendar/booking-pages" ? json(201, {}) : undefined));
    wrap(<BookingPageForm calendarId={1} page={null} mode="free" onDone={vi.fn()} />);
    fireEvent.change(screen.getByPlaceholderText("Meeting with me"), { target: { value: "Consultation" } });
    return calls;
  }

  const saved = async (calls: ReturnType<typeof stub>) => {
    fireEvent.click(screen.getByTestId("booking-page-save"));
    await waitFor(() => expect(calls.some((c) => c.method === "POST")).toBe(true));
    return (calls.find((c) => c.method === "POST")!.body as { rules: Record<string, unknown> }).rules;
  };

  it("confirms by mail unless the owner picks booking at once", async () => {
    const calls = form();
    expect(screen.getByTestId("booking-confirm-mail")).toHaveProperty("checked", true);
    expect(screen.getByText(/anyone can book in someone else's name/)).toBeTruthy();
    expect((await saved(calls)).book_at_once).toBe(false);
  });

  it("locks the guests when booking at once without approval, and saves none", async () => {
    const calls = form();
    fireEvent.change(screen.getByTestId("booking-max-guests"), { target: { value: "2" } });
    fireEvent.click(screen.getByTestId("booking-confirm-at-once"));
    const guests = screen.getByTestId("booking-max-guests") as HTMLInputElement;
    expect(guests.disabled).toBe(true);
    expect(guests.value).toBe("0");
    expect(screen.getByText(/No guests when people book at once/)).toBeTruthy();
    const rules = await saved(calls);
    expect(rules).toMatchObject({ book_at_once: true, max_guests: 0 });
  });

  it("allows guests again with approval", async () => {
    const calls = form();
    fireEvent.click(screen.getByTestId("booking-confirm-at-once"));
    fireEvent.click(screen.getByRole("switch", { name: "I approve each booking" }));
    const guests = screen.getByTestId("booking-max-guests") as HTMLInputElement;
    expect(guests.disabled).toBe(false);
    fireEvent.change(guests, { target: { value: "2" } });
    expect(await saved(calls)).toMatchObject({ book_at_once: true, approval: true, max_guests: 2 });
  });

  it("is no choice where only users of this Rave book", () => {
    form();
    fireEvent.click(screen.getByLabelText("Only signed-in users of this Rave"));
    expect(screen.queryByTestId("booking-confirm-choice")).toBeNull();
  });
});

function view(p: Partial<PublicPageView> = {}): PublicPageView {
  const start = addDays(new Date(), 2);
  start.setHours(9, 0, 0, 0);
  const end = new Date(start.getTime() + 3_600_000);
  return {
    title: "Consultation",
    description: "",
    mode: "free",
    owner_name: "Alice",
    time_zone: "UTC",
    durations: [60],
    duration: 60,
    approval: false,
    book_at_once: true,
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

describe("the public page", () => {
  it("says the time is booked and the invitation is on its way", async () => {
    window.history.replaceState(null, "", `/b/${SLUG}`);
    const v = view();
    const booking = { ...v.slots[0], id: "a".repeat(32), status: "confirmed", name: "Dana", email: "dana@example.org", note: "", cancelled_by: null, page_title: "Consultation", page_slug: SLUG, mode: "free", durations: [60], open: true, answers: [], guests: [], consent_at: null };
    stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET" && url.startsWith(`/public/booking/${SLUG}?`)) return json(200, v);
      if (method === "POST" && url === `/public/booking/${SLUG}/book`) return json(201, { status: "confirmed", booking });
      return undefined;
    });
    wrap(<PublicBookingPage />);
    await screen.findByTestId("booking-title");
    fireEvent.click(screen.getAllByTestId("booking-slot")[0]);
    const form = screen.getByTestId("booking-form");
    expect(within(form).getByText("The invitation goes to this address.")).toBeTruthy();
    expect(within(form).queryByText(/link to confirm/)).toBeNull();
    const [name, email] = form.querySelectorAll("input");
    fireEvent.change(name, { target: { value: "Dana" } });
    fireEvent.change(email, { target: { value: "dana@example.org" } });
    fireEvent.submit(form);
    const done = await screen.findByTestId("booking-done");
    expect(within(done).getByText("Booked")).toBeTruthy();
    expect(within(done).getByText("The invitation is on its way to dana@example.org.")).toBeTruthy();
    expect(within(done).queryByText(/Check your mail/)).toBeNull();
  });
});
