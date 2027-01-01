import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { addDays, questionsValid } from "@/lib/booking";
import type { BookingQuestion, PublicPageView } from "@/types/booking";
import { BookingPageForm } from "../BookingPageForm";
import { PublicBookingPage } from "../PublicBookingPage";

/*
 * A booking page's own questions, guests and consent (#330), and its
 * service with a length per option: the owner's form edits them, the
 * public form asks them, checks what is required, and asks for the
 * service before the times.
 */

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const SLUG = "AbCdEfGhIjKlMnOpQrStUv";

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
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

const q = (p: Partial<BookingQuestion>): BookingQuestion => ({ id: "q1", label: "Company", kind: "short", required: false, options: [], lengths: [], ...p });

describe("questions as the server checks them", () => {
  it("refuses what the server refuses", () => {
    expect(questionsValid([q({})], true, 0, null)).toBe(true);
    expect(questionsValid([q({ label: " " })], true, 0, null)).toBe(false);
    expect(questionsValid([q({ kind: "choice", options: ["A", "A"] })], true, 0, null)).toBe(false);
    const service = q({ kind: "choice", required: true, options: ["Cut", "Colouring"], lengths: [30, 90] });
    expect(questionsValid([service], true, 0, null)).toBe(true);
    expect(questionsValid([service], false, 0, null)).toBe(false);
    expect(questionsValid([{ ...service, lengths: [30] }], true, 0, null)).toBe(false);
    expect(questionsValid([], true, 6, null)).toBe(false);
    expect(questionsValid([], true, 0, { text: "Policy", url: "http://example.com" })).toBe(false);
    expect(questionsValid([], true, 0, { text: "Policy", url: "https://example.com/privacy" })).toBe(true);
  });
});

describe("the owner's form", () => {
  function form(mode: "free" | "slots") {
    const calls = stub((method, url) => (method === "POST" && url === "/calendar/booking-pages" ? json(201, {}) : undefined));
    const done = vi.fn();
    wrap(<BookingPageForm calendarId={1} page={null} mode={mode} onDone={done} />);
    fireEvent.change(screen.getByPlaceholderText(mode === "free" ? "Meeting with me" : "Sauna"), { target: { value: "Salon" } });
    return { calls, done };
  }

  it("edits questions, a service with its lengths, guests and a policy, and saves them", async () => {
    const { calls } = form("free");
    fireEvent.click(screen.getByTestId("booking-add-question"));
    fireEvent.click(screen.getByTestId("booking-add-question"));
    const [first, second] = screen.getAllByTestId("booking-question");
    fireEvent.change(within(first).getByTestId("booking-question-label"), { target: { value: "Service" } });
    fireEvent.change(within(first).getByTestId("booking-question-kind"), { target: { value: "choice" } });
    fireEvent.change(within(first).getByTestId("booking-question-option"), { target: { value: "Cut" } });
    fireEvent.click(within(first).getByTestId("booking-question-add-option"));
    fireEvent.change(within(first).getAllByTestId("booking-question-option")[1], { target: { value: "Colouring" } });
    fireEvent.click(within(first).getByTestId("booking-question-service"));
    fireEvent.change(within(first).getAllByTestId("booking-question-length")[1], { target: { value: "90" } });
    // The service's options set the lengths: the page's own field goes.
    expect(screen.queryByTestId("booking-durations")).toBeNull();
    expect(screen.getByTestId("booking-durations-service")).toBeTruthy();
    // Only one service: the other question cannot be one too.
    fireEvent.change(within(second).getByTestId("booking-question-label"), { target: { value: "Anything else?" } });
    fireEvent.change(within(second).getByTestId("booking-question-kind"), { target: { value: "long" } });
    fireEvent.click(within(second).getByTestId("booking-question-required"));
    fireEvent.change(screen.getByTestId("booking-max-guests"), { target: { value: "2" } });
    fireEvent.click(screen.getByTestId("booking-consent-on"));
    fireEvent.change(screen.getByTestId("booking-consent-text"), { target: { value: "I accept the privacy policy" } });
    fireEvent.change(screen.getByTestId("booking-consent-url"), { target: { value: "http://example.com/privacy" } });
    expect(screen.getByTestId("booking-page-save")).toHaveProperty("disabled", true);
    fireEvent.change(screen.getByTestId("booking-consent-url"), { target: { value: "https://example.com/privacy" } });
    fireEvent.click(screen.getByTestId("booking-page-save"));
    await waitFor(() => expect(calls.some((c) => c.method === "POST")).toBe(true));
    const rules = (calls.find((c) => c.method === "POST")!.body as { rules: Record<string, unknown> }).rules;
    expect(rules.questions).toEqual([
      { id: "q1", label: "Service", kind: "choice", required: true, options: ["Cut", "Colouring"], lengths: [30, 90] },
      { id: "q2", label: "Anything else?", kind: "long", required: true, options: [], lengths: [] },
    ]);
    expect(rules.max_guests).toBe(2);
    expect(rules.consent).toEqual({ text: "I accept the privacy policy", url: "https://example.com/privacy" });
  });

  it("reorders and removes questions", async () => {
    const { calls } = form("free");
    for (const label of ["First", "Second"]) {
      fireEvent.click(screen.getByTestId("booking-add-question"));
      const rows = screen.getAllByTestId("booking-question");
      fireEvent.change(within(rows[rows.length - 1]).getByTestId("booking-question-label"), { target: { value: label } });
    }
    fireEvent.click(within(screen.getAllByTestId("booking-question")[1]).getByRole("button", { name: "Move up" }));
    expect(screen.getAllByTestId("booking-question-label").map((i) => (i as HTMLInputElement).value)).toEqual(["Second", "First"]);
    fireEvent.click(within(screen.getAllByTestId("booking-question")[1]).getByTestId("booking-question-remove"));
    fireEvent.click(screen.getByTestId("booking-page-save"));
    await waitFor(() => expect(calls.some((c) => c.method === "POST")).toBe(true));
    const rules = (calls.find((c) => c.method === "POST")!.body as { rules: { questions: BookingQuestion[] } }).rules;
    expect(rules.questions.map((x) => x.label)).toEqual(["Second"]);
  });

  it("says a page with fixed slots has no service", () => {
    form("slots");
    fireEvent.click(screen.getByTestId("booking-add-question"));
    fireEvent.change(screen.getByTestId("booking-question-kind"), { target: { value: "choice" } });
    expect(screen.queryByTestId("booking-question-service")).toBeNull();
    expect(screen.getByText(/fixed slots have no service/)).toBeTruthy();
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

const booked = (status: string) => ({ status, booking: { ...view().slots[0], id: "a".repeat(32), status, name: "Dana", email: "dana@example.org", note: "", cancelled_by: null, page_title: "Consultation", page_slug: SLUG, mode: "free", durations: [60], open: true, answers: [], guests: [], consent_at: null } });

describe("the public booking form", () => {
  function page(p: Partial<PublicPageView>, onGet?: (url: string) => PublicPageView) {
    window.history.replaceState(null, "", `/b/${SLUG}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET" && url.startsWith(`/public/booking/${SLUG}?`)) return json(200, onGet ? onGet(url) : view(p));
      if (method === "POST" && url === `/public/booking/${SLUG}/book`) return json(201, booked("unverified"));
      return undefined;
    });
    wrap(<PublicBookingPage />);
    return calls;
  }

  const questions: BookingQuestion[] = [
    q({ id: "company", label: "Company", required: true }),
    q({ id: "details", label: "Anything else?", kind: "long" }),
    q({ id: "topic", label: "Topic", kind: "choice", options: ["Sales", "Support"], required: true }),
  ];

  async function openForm() {
    await screen.findByTestId("booking-title");
    fireEvent.click(screen.getAllByTestId("booking-slot")[0]);
    const form = screen.getByTestId("booking-form");
    const [name, email] = form.querySelectorAll("input");
    fireEvent.change(name, { target: { value: "Dana" } });
    fireEvent.change(email, { target: { value: "dana@example.org" } });
    return form;
  }

  it("asks each kind of question, and sends nothing until the required ones are answered", async () => {
    const calls = page({ questions });
    const form = await openForm();
    const asked = within(form).getAllByTestId("booking-answer");
    expect(asked.map((a) => a.getAttribute("data-kind"))).toEqual(["short", "long", "choice"]);
    expect(within(asked[1]).getByRole("textbox").tagName).toBe("TEXTAREA");
    expect(within(asked[2]).getAllByRole("radio")).toHaveLength(2);
    fireEvent.submit(form);
    expect((await within(form).findByRole("alert")).textContent).toMatch(/marked with \*/);
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    fireEvent.change(within(asked[0]).getByRole("textbox"), { target: { value: "Example Ltd" } });
    fireEvent.click(within(asked[2]).getByLabelText("Support"));
    fireEvent.submit(form);
    await screen.findByTestId("booking-done");
    const post = calls.find((c) => c.method === "POST")!;
    expect(post.body).toMatchObject({ answers: { company: "Example Ltd", topic: "Support" }, guests: [], consent: false });
    expect((post.body as { answers: Record<string, string> }).answers).not.toHaveProperty("details");
  });

  it("adds and removes guests within the page's limit", async () => {
    const calls = page({ max_guests: 2 });
    const form = await openForm();
    const add = within(form).getByTestId("booking-add-guest");
    fireEvent.click(add);
    fireEvent.click(add);
    expect(add).toHaveProperty("disabled", true);
    const [a, b] = within(form).getAllByTestId("booking-guest");
    fireEvent.change(a, { target: { value: "finn@example.net" } });
    fireEvent.change(b, { target: { value: "gus@example.net" } });
    fireEvent.click(within(form).getAllByRole("button", { name: "Remove guest" })[0]);
    expect(add).toHaveProperty("disabled", false);
    fireEvent.submit(form);
    await screen.findByTestId("booking-done");
    expect(calls.find((c) => c.method === "POST")!.body).toMatchObject({ guests: ["gus@example.net"] });
  });

  it("has no guests on a page without them", async () => {
    page({});
    const form = await openForm();
    expect(within(form).queryByTestId("booking-guests")).toBeNull();
    expect(within(form).queryByTestId("booking-consent")).toBeNull();
  });

  it("books only with the policy's box ticked", async () => {
    const calls = page({ consent: { text: "I accept the privacy policy", url: "https://example.com/privacy" } });
    const form = await openForm();
    const link = within(form).getByRole("link", { name: "I accept the privacy policy" });
    expect(link.getAttribute("href")).toBe("https://example.com/privacy");
    expect(link.getAttribute("rel")).toContain("noopener");
    fireEvent.submit(form);
    expect((await within(form).findByRole("alert")).textContent).toMatch(/Tick the box/);
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    fireEvent.click(within(within(form).getByTestId("booking-consent")).getByRole("checkbox"));
    fireEvent.submit(form);
    await screen.findByTestId("booking-done");
    expect(calls.find((c) => c.method === "POST")!.body).toMatchObject({ consent: true });
  });

  it("asks for the service before the times, and shows the times for its length", async () => {
    const service = q({ id: "service", label: "Service", kind: "choice", required: true, options: ["Cut", "Colouring"], lengths: [30, 90] });
    const calls = page({}, (url) => {
      const d = Number(new URLSearchParams(url.split("?")[1]).get("duration") ?? 30);
      const start = addDays(new Date(), 2);
      start.setHours(9, 0, 0, 0);
      return view({ questions: [service], durations: [30, 90], duration: d, slots: [{ start: start.toISOString(), end: new Date(start.getTime() + d * 60_000).toISOString(), left: 1 }] });
    });
    expect(await screen.findByTestId("booking-service-first")).toBeTruthy();
    expect(screen.queryByTestId("booking-slot")).toBeNull();
    expect(screen.queryByRole("radiogroup", { name: "Length" })).toBeNull();
    expect(screen.queryByTestId("booking-length")).toBeNull();
    fireEvent.click(screen.getByRole("radio", { name: /Colouring/ }));
    await waitFor(() => expect(calls.some((c) => c.method === "GET" && c.url.includes("duration=90"))).toBe(true));
    expect((await screen.findByTestId("booking-length")).textContent).toMatch(/90 min/);
    fireEvent.click((await screen.findAllByTestId("booking-slot"))[0]);
    const form = screen.getByTestId("booking-form");
    expect(within(form).queryByText("Service")).toBeNull();
    const [name, email] = form.querySelectorAll("input");
    fireEvent.change(name, { target: { value: "Dana" } });
    fireEvent.change(email, { target: { value: "dana@example.org" } });
    fireEvent.submit(form);
    await screen.findByTestId("booking-done");
    expect(calls.find((c) => c.method === "POST")!.body).toMatchObject({ duration: 90, answers: { service: "Colouring" } });
  });
});
