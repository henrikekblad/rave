import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { bestOptions, instantToLocal, localToInstant, pollIntentFromHash, pollSlugFromPath, publicPollApi, storeRef, storedRef } from "@/lib/poll";
import type { OwnerPoll, PollView } from "@/types/poll";
import { PublicPollPage } from "../PublicPollPage";
import { PollForm } from "../PollForm";

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const SLUG = "AbCdEfGhIjKlMnOpQrStUv";
const REF = `12.${"B".repeat(43)}`;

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
      return handler(method, url, body) ?? json(404, { error: { code: "POLL_NOT_FOUND" } });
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
  window.localStorage.clear();
});

function option(id: number, day: number, yes = 0, maybe = 0) {
  const start = new Date(Date.now() + day * 86_400_000);
  start.setHours(9, 0, 0, 0);
  return { id, start: start.toISOString(), end: new Date(start.getTime() + 3_600_000).toISOString(), yes, maybe, no: 0 };
}

function view(p: Partial<PollView> = {}): PollView {
  return {
    slug: SLUG,
    title: "Planning",
    description: "",
    location: "",
    organizer: "Alice",
    time_zone: "UTC",
    audience: "link",
    status: "open",
    deadline: null,
    show_votes: true,
    chosen: null,
    options: [option(1, 2), option(2, 3)],
    participants: [],
    answered: 0,
    comments: [],
    me: null,
    busy: [],
    signed_in: false,
    may_vote: true,
    public: true,
    ...p,
  };
}

describe("poll helpers", () => {
  it("reads the address and the fragment", () => {
    expect(pollSlugFromPath(`/p/${SLUG}`)).toBe(SLUG);
    expect(pollSlugFromPath(`/webmail/p/${SLUG}/`)).toBe(SLUG);
    expect(pollSlugFromPath("/p/short")).toBeNull();
    expect(pollIntentFromHash(`#k=${REF}`)).toEqual({ kind: "personal", ref: REF });
    expect(pollIntentFromHash(`#c=${REF}`)).toEqual({ kind: "confirm", ref: REF });
    expect(pollIntentFromHash("#k=12.short")).toBeNull();
    expect(publicPollApi(SLUG, "vote")).toBe(`/api/public/poll/${SLUG}/vote`);
  });

  it("keeps the reference per poll, and only one of the right shape", () => {
    expect(storedRef(SLUG)).toBeNull();
    storeRef(SLUG, REF);
    expect(storedRef(SLUG)).toBe(REF);
    window.localStorage.setItem(`rave.poll.${SLUG}`, "<script>");
    expect(storedRef(SLUG)).toBeNull();
    storeRef(SLUG, null);
    expect(window.localStorage.getItem(`rave.poll.${SLUG}`)).toBeNull();
  });

  it("marks the times most can make", () => {
    expect(bestOptions([option(1, 1, 2, 0), option(2, 2, 2, 1), option(3, 3, 1, 3)])).toEqual([2]);
    expect(bestOptions([option(1, 1, 1), option(2, 2, 1)])).toEqual([1, 2]);
    expect(bestOptions([option(1, 1)])).toEqual([]);
  });

  it("turns local times into instants and back", () => {
    const iso = localToInstant("2027-03-01T09:30")!;
    expect(instantToLocal(iso)).toBe("2027-03-01T09:30");
    expect(localToInstant("2027-03-01")).toBeNull();
  });
});

describe("public poll page", () => {
  it("answers as someone new with the link and keeps the reference", async () => {
    at(`/p/${SLUG}`);
    const calls = stub((method, url, body) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET" && url === `/public/poll/${SLUG}`) return json(200, view());
      if (method === "POST" && url === `/public/poll/${SLUG}/vote`) {
        const b = body as { name: string };
        return json(200, { ref: REF, poll: view({ me: { id: 12, name: b.name, answers: { "1": "yes" }, answered: true, invited: false, email: null, email_pending: false, hold: false, user: false } }) });
      }
      return undefined;
    });
    wrap(<PublicPollPage />);
    expect((await screen.findByTestId("poll-title")).textContent).toBe("Planning");
    fireEvent.click(screen.getAllByTestId("poll-answer-yes")[0]);
    fireEvent.change(screen.getByTestId("poll-name"), { target: { value: "Dana" } });
    fireEvent.click(screen.getByTestId("poll-submit"));
    expect(await screen.findByTestId("poll-saved")).toBeTruthy();
    const post = calls.find((c) => c.method === "POST")!;
    expect(post.body).toMatchObject({ name: "Dana", answers: [{ option: 1, answer: "yes" }] });
    expect((post.headers as Record<string, string>)["X-Requested-With"]).toBe("XMLHttpRequest");
    expect(storedRef(SLUG)).toBe(REF);
  });

  it("opens a personal link as that participant", async () => {
    at(`/p/${SLUG}#k=${REF}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "POST" && url === `/public/poll/${SLUG}/me`)
        return json(200, view({ audience: "invited", me: { id: 12, name: "Dana", answers: { "2": "maybe" }, answered: true, invited: true, email: "dana@example.org", email_pending: false, hold: false, user: false } }));
      return undefined;
    });
    wrap(<PublicPollPage />);
    await screen.findByTestId("poll-title");
    expect(calls.find((c) => c.url.endsWith("/me"))!.body).toEqual({ ref: REF });
    const maybe = screen.getAllByTestId("poll-answer-maybe")[1];
    expect(maybe.getAttribute("aria-checked")).toBe("true");
    expect(screen.queryByText(/email address/i)).toBeNull();
  });

  it("shows a signed-in user their busy times and lets them hold Yes", async () => {
    at(`/p/${SLUG}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [{ id: "acc1" }] });
      if (method === "GET" && url === `/my-polls/${SLUG}`) return json(200, view({ signed_in: true, busy: [2] }));
      if (method === "POST" && url === `/my-polls/${SLUG}/vote`) return json(200, { ref: null, poll: view({ signed_in: true }) });
      return undefined;
    });
    wrap(<PublicPollPage />);
    expect(await screen.findByText(/you are busy then/i)).toBeTruthy();
    fireEvent.click(screen.getAllByTestId("poll-answer-yes")[0]);
    fireEvent.click(screen.getByTestId("poll-hold"));
    fireEvent.click(screen.getByTestId("poll-submit"));
    await waitFor(() => expect(calls.some((c) => c.method === "POST" && c.url === `/my-polls/${SLUG}/vote`)).toBe(true));
    const post = calls.find((c) => c.method === "POST")!;
    expect(post.body).toMatchObject({ hold: true, answers: [{ option: 1, answer: "yes" }] });
    expect((post.headers as Record<string, string>)["X-Active-Account"]).toBe("acc1");
  });

  it("shows names and comments as text", async () => {
    at(`/p/${SLUG}`);
    stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET")
        return json(200, view({ participants: [{ id: 3, name: "<img src=x onerror=alert(1)>", answers: { "1": "yes" } }], comments: [{ id: 1, name: "Eve", organizer: false, body: "<b>Tuesday</b>", at: 1_800_000_000 }] }));
      return undefined;
    });
    const { container } = wrap(<PublicPollPage />);
    expect(await screen.findByText("<b>Tuesday</b>")).toBeTruthy();
    expect(screen.getByText("<img src=x onerror=alert(1)>")).toBeTruthy();
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("b")).toBeNull();
  });

  it("says when only the people invited take part", async () => {
    at(`/p/${SLUG}`);
    stub((_m, url) => (url === "/auth/accounts" ? json(200, { accounts: [] }) : json(403, { error: { code: "POLL_NOT_INVITED" } })));
    wrap(<PublicPollPage />);
    expect((await screen.findByTestId("poll-not-available")).textContent).toMatch(/invited/i);
  });
});

describe("poll form", () => {
  it("sends the times as instants with one length", async () => {
    const calls = stub((method, url, body) => (method === "POST" && url === "/calendar/polls" ? json(201, { id: 5, ...(body as object) }) : undefined));
    const done = vi.fn();
    wrap(<PollForm calendarId={3} poll={null} onDone={done} />);
    fireEvent.change(screen.getByTestId("poll-form-title"), { target: { value: "Planning" } });
    fireEvent.click(screen.getByTestId("poll-form-add-time"));
    fireEvent.submit(screen.getByTestId("poll-form"));
    await waitFor(() => expect(done).toHaveBeenCalled());
    const post = calls.find((c) => c.method === "POST")!.body as { calendar_id: number; options: { start: string; end: string }[]; audience: string };
    expect(post.calendar_id).toBe(3);
    expect(post.audience).toBe("link");
    expect(post.options).toHaveLength(2);
    expect(new Date(post.options[0].end).getTime() - new Date(post.options[0].start).getTime()).toBe(3_600_000);
    // The next day at the same local time.
    const [a, b] = post.options.map((o) => instantToLocal(o.start));
    expect(b.slice(11)).toBe(a.slice(11));
    expect(new Date(b.slice(0, 10)).getTime() - new Date(a.slice(0, 10)).getTime()).toBe(86_400_000);
  });

  it("keeps an existing poll's times and length", () => {
    const poll = { id: 5, calendar_id: 3, title: "Planning", options: [{ id: 1, start: "2027-03-01T09:00:00Z", end: "2027-03-01T09:30:00Z", yes: 0, maybe: 0, no: 0 }], audience: "invited", show_votes: false, deadline: null, auto_pick: true, time_zone: "UTC", description: "", location: "" } as unknown as OwnerPoll;
    wrap(<PollForm calendarId={3} poll={poll} onDone={() => {}} />);
    expect(screen.getByTestId("poll-form-times").querySelectorAll("li")).toHaveLength(1);
    expect((screen.getByDisplayValue("30 min") as HTMLSelectElement).value).toBe("30");
  });
});
