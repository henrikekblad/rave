import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { bestOptions, bestSoFar, instantToLocal, localToInstant, pollIntentFromHash, pollSlugFromPath, publicPollApi, storeRef, storedRef } from "@/lib/poll";
import type { OwnerPoll, PollAnswers, PollView } from "@/types/poll";
import { PublicPollPage } from "../PublicPollPage";
import { PollForm } from "../PollForm";
import { SAVE_DEBOUNCE_MS, SAVE_MIN_GAP_MS, SAVE_RETRY_MS } from "../useAutosave";

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const SLUG = "AbCdEfGhIjKlMnOpQrStUv";
const REF = `12.${"B".repeat(43)}`;

type Handler = (method: string, url: string, body: unknown) => Response | undefined;

function stub(handler: Handler) {
  const calls: { method: string; url: string; body?: unknown; headers?: HeadersInit; keepalive?: boolean }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input).replace(/^.*?\/api/, "");
      const method = init?.method ?? "GET";
      const body = init?.body ? JSON.parse(String(init.body)) : undefined;
      calls.push({ method, url, body, headers: init?.headers, keepalive: init?.keepalive });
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
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  window.localStorage.clear();
});

function option(id: number, day: number, yes = 0, maybe = 0, no = 0) {
  const start = new Date(Date.now() + day * 86_400_000);
  start.setHours(9, 0, 0, 0);
  return { id, start: start.toISOString(), end: new Date(start.getTime() + 3_600_000).toISOString(), yes, maybe, no };
}

/** Timers under the test's control from here (after the page has loaded with real ones). */
function fakeTimers() {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
}

async function wait(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

const votes = <C extends { method: string; url: string }>(calls: C[]) => calls.filter((c) => c.method === "POST" && c.url.endsWith("/vote"));

// Taken before any test fakes timers: a real pause lets fetch's replies arrive.
const realSetTimeout = globalThis.setTimeout;

/**
 * waitFor while timers are faked: Testing Library's waitFor waits on a
 * setTimeout of its own, which fake timers would never run.
 */
async function until(check: () => void) {
  for (let i = 0; i < 200; i++) {
    try {
      check();
      return;
    } catch {
      await act(async () => {
        await new Promise((r) => realSetTimeout(r, 2));
      });
    }
  }
  check();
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

  it("marks Best so far only once two have answered and not on every time", () => {
    const opts = [option(1, 1, 2, 0), option(2, 2, 1, 1)];
    expect(bestSoFar(opts, 1)).toEqual([]);
    expect(bestSoFar(opts, 2)).toEqual([1]);
    expect(bestSoFar([option(1, 1, 1), option(2, 2, 1)], 2)).toEqual([]);
    expect(bestSoFar([option(1, 1, 2), option(2, 2, 2), option(3, 3, 0, 1)], 3)).toEqual([1, 2]);
  });

  it("turns local times into instants and back", () => {
    const iso = localToInstant("2027-03-01T09:30")!;
    expect(instantToLocal(iso)).toBe("2027-03-01T09:30");
    expect(localToInstant("2027-03-01")).toBeNull();
  });
});

describe("public poll page", () => {
  it("asks someone new with the link for a name first, then saves each click with the reference", async () => {
    at(`/p/${SLUG}`);
    const calls = stub((method, url, body) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET" && url === `/public/poll/${SLUG}`) return json(200, view());
      if (method === "POST" && url === `/public/poll/${SLUG}/vote`) {
        const b = body as { name: string; answers: { option: number; answer: string }[] };
        const answers = Object.fromEntries(b.answers.map((x) => [String(x.option), x.answer])) as PollAnswers;
        return json(200, { ref: votes(calls).length === 1 ? REF : null, poll: view({ me: { id: 12, name: b.name, answers, answered: true, invited: false, email: null, email_pending: false, hold: false, user: false } }) });
      }
      return undefined;
    });
    wrap(<PublicPollPage />);
    expect((await screen.findByTestId("poll-title")).textContent).toBe("Planning");
    // The name comes first: the answers wait for it, and there is no save button.
    expect(screen.getByTestId("poll-details")).toBeTruthy();
    expect((screen.getAllByTestId("poll-answer-yes")[0] as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByText(/send my answers/i)).toBeNull();
    fireEvent.change(screen.getByTestId("poll-name"), { target: { value: "Dana" } });
    fireEvent.change(screen.getByTestId("poll-email"), { target: { value: "dana@example.com" } });
    fireEvent.submit(screen.getByTestId("poll-details"));
    expect(screen.getByTestId("poll-answering-as").textContent).toContain("Dana");
    expect(votes(calls)).toHaveLength(0);

    fakeTimers();
    fireEvent.click(screen.getAllByTestId("poll-answer-yes")[0]);
    expect(screen.getByTestId("poll-save-state").dataset.state).toBe("pending");
    await wait(SAVE_DEBOUNCE_MS);
    await until(() => expect(screen.getByTestId("poll-save-state").dataset.state).toBe("saved"));
    expect(screen.getByTestId("poll-save-state").textContent).toMatch(/saved/i);
    const first = votes(calls)[0];
    expect(first.body).toEqual({ name: "Dana", email: "dana@example.com", answers: [{ option: 1, answer: "yes" }], language: "en" });
    expect((first.headers as Record<string, string>)["X-Requested-With"]).toBe("XMLHttpRequest");
    expect(storedRef(SLUG)).toBe(REF);

    // The next click goes with the reference, the address not again.
    fireEvent.click(screen.getAllByTestId("poll-answer-no")[1]);
    await wait(SAVE_MIN_GAP_MS);
    await until(() => expect(votes(calls)).toHaveLength(2));
    expect(votes(calls)[1].body).toMatchObject({ ref: REF, email: "", answers: [{ option: 1, answer: "yes" }, { option: 2, answer: "no" }], language: "en" });
  });

  it("coalesces quick clicks into one save and keeps to the server's rate", async () => {
    at(`/p/${SLUG}`);
    const calls = stub((method, url, body) => {
      if (url === "/auth/accounts") return json(200, { accounts: [{ id: "acc1" }] });
      if (method === "GET" && url === `/my-polls/${SLUG}`) return json(200, view({ signed_in: true }));
      if (method === "POST" && url === `/my-polls/${SLUG}/vote`) {
        const b = body as { answers: { option: number; answer: string }[] };
        const answers = Object.fromEntries(b.answers.map((x) => [String(x.option), x.answer])) as PollAnswers;
        return json(200, { ref: null, poll: view({ signed_in: true, me: { id: 3, name: "Bob", answers, answered: true, invited: false, email: "bob", email_pending: false, hold: false, user: true } }) });
      }
      return undefined;
    });
    wrap(<PublicPollPage />);
    await screen.findByTestId("poll-title");
    expect(screen.queryByTestId("poll-details")).toBeNull();
    fakeTimers();
    fireEvent.click(screen.getAllByTestId("poll-answer-yes")[0]);
    await wait(SAVE_DEBOUNCE_MS / 2);
    fireEvent.click(screen.getAllByTestId("poll-answer-maybe")[1]);
    await wait(SAVE_DEBOUNCE_MS - 100);
    expect(votes(calls)).toHaveLength(0);
    await wait(200);
    await until(() => expect(votes(calls)).toHaveLength(1));
    expect(votes(calls)[0].body).toMatchObject({ answers: [{ option: 1, answer: "yes" }, { option: 2, answer: "maybe" }], language: "en" });
    expect(votes(calls)[0].keepalive).toBeUndefined();
    // Another click soon after waits for the gap the server's limit needs.
    fireEvent.click(screen.getAllByTestId("poll-answer-no")[0]);
    await wait(SAVE_DEBOUNCE_MS + 100);
    expect(votes(calls)).toHaveLength(1);
    await wait(SAVE_MIN_GAP_MS);
    await until(() => expect(votes(calls)).toHaveLength(2));
    expect(votes(calls)[1].body).toMatchObject({ answers: [{ option: 1, answer: "no" }, { option: 2, answer: "maybe" }] });
    await until(() => expect(screen.getByTestId("poll-save-state").dataset.state).toBe("saved"));
  });

  it("sends at once, as a keepalive request, when the page is hidden or left", async () => {
    at(`/p/${SLUG}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET" && url === `/public/poll/${SLUG}`) return json(200, view());
      if (method === "POST" && url === `/public/poll/${SLUG}/vote`) return json(200, { ref: REF, poll: view() });
      return undefined;
    });
    wrap(<PublicPollPage />);
    await screen.findByTestId("poll-title");
    fireEvent.change(screen.getByTestId("poll-name"), { target: { value: "Dana" } });
    fireEvent.submit(screen.getByTestId("poll-details"));
    fakeTimers();
    fireEvent.click(screen.getAllByTestId("poll-answer-yes")[0]);
    const hidden = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    fireEvent(document, new Event("visibilitychange"));
    await until(() => expect(votes(calls)).toHaveLength(1));
    expect(votes(calls)[0].keepalive).toBe(true);
    hidden.mockRestore();
    // Left while still shown (a link followed): pagehide sends it the same way.
    await until(() => expect(screen.getByTestId("poll-save-state").dataset.state).toBe("saved"));
    fireEvent.click(screen.getAllByTestId("poll-answer-no")[1]);
    fireEvent(window, new Event("pagehide"));
    await until(() => expect(votes(calls)).toHaveLength(2));
    expect(votes(calls)[1].keepalive).toBe(true);
  });

  it("sends again by itself when the server is busy", async () => {
    at(`/p/${SLUG}`);
    let busy = true;
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [{ id: "acc1" }] });
      if (method === "GET" && url === `/my-polls/${SLUG}`) return json(200, view({ signed_in: true }));
      if (method === "POST" && url === `/my-polls/${SLUG}/vote`) {
        if (busy) {
          busy = false;
          return json(429, { error: { code: "POLL_BUSY" } });
        }
        return json(200, { ref: null, poll: view({ signed_in: true }) });
      }
      return undefined;
    });
    wrap(<PublicPollPage />);
    await screen.findByTestId("poll-title");
    fakeTimers();
    fireEvent.click(screen.getAllByTestId("poll-answer-yes")[0]);
    await wait(SAVE_DEBOUNCE_MS);
    await until(() => expect(screen.getByTestId("poll-save-state").dataset.state).toBe("retrying"));
    expect(votes(calls)).toHaveLength(1);
    await wait(SAVE_RETRY_MS[0]);
    await until(() => expect(screen.getByTestId("poll-save-state").dataset.state).toBe("saved"));
    expect(votes(calls)).toHaveLength(2);
  });

  it("opens a personal link as that participant", async () => {
    at(`/p/${SLUG}?x=1#k=${REF}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "POST" && url.endsWith("/vote")) return json(200, { ref: null, poll: view({ audience: "invited" }) });
      if (method === "POST" && url === `/public/poll/${SLUG}/me`)
        return json(200, view({ audience: "invited", me: { id: 12, name: "Dana", answers: { "2": "maybe" }, answered: true, invited: true, email: "dana@example.org", email_pending: false, hold: false, user: false } }));
      return undefined;
    });
    wrap(<PublicPollPage />);
    await screen.findByTestId("poll-title");
    expect(calls.find((c) => c.url.endsWith("/me"))!.body).toEqual({ ref: REF });
    // Kept in the browser, the link's token leaves the address bar (path and query stay).
    expect(storedRef(SLUG)).toBe(REF);
    expect(window.location.hash).toBe("");
    expect(`${window.location.pathname}${window.location.search}`).toBe(`/p/${SLUG}?x=1`);
    const maybe = screen.getAllByTestId("poll-answer-maybe")[1];
    expect(maybe.getAttribute("aria-checked")).toBe("true");
    expect(screen.queryByText(/email address/i)).toBeNull();
    // No name step: a click saves at once, with the personal link.
    expect(screen.queryByTestId("poll-details")).toBeNull();
    expect(screen.getByTestId("poll-answering-as").textContent).toContain("Dana");
    fakeTimers();
    fireEvent.click(screen.getAllByTestId("poll-answer-yes")[0]);
    await wait(SAVE_DEBOUNCE_MS);
    await until(() => expect(votes(calls)).toHaveLength(1));
    expect(votes(calls)[0].body).toMatchObject({ ref: REF, answers: [{ option: 1, answer: "yes" }, { option: 2, answer: "maybe" }] });
  });

  it("confirms an address and takes the confirmation link off the address bar", async () => {
    at(`/p/${SLUG}#c=${REF}`);
    const calls = stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "POST" && url === `/public/poll/${SLUG}/verify`) return json(200, {});
      if (method === "GET" && url === `/public/poll/${SLUG}`) return json(200, view());
      return undefined;
    });
    wrap(<PublicPollPage />);
    expect((await screen.findByTestId("poll-confirmed")).textContent).toMatch(/confirmed/i);
    expect(calls.find((c) => c.url.endsWith("/verify"))!.body).toEqual({ ref: REF });
    await until(() => expect(window.location.hash).toBe(""));
    expect(window.location.pathname).toBe(`/p/${SLUG}`);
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
    fakeTimers();
    fireEvent.click(screen.getAllByTestId("poll-answer-yes")[0]);
    fireEvent.click(screen.getByTestId("poll-hold"));
    await wait(SAVE_DEBOUNCE_MS);
    await until(() => expect(calls.some((c) => c.method === "POST" && c.url === `/my-polls/${SLUG}/vote`)).toBe(true));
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

  it("marks the leading time Best so far once two have answered, with a totals row", async () => {
    at(`/p/${SLUG}`);
    let answered = 1;
    stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET")
        return json(
          200,
          view({
            answered,
            options: answered === 1 ? [option(1, 2, 1), option(2, 3)] : [option(1, 2, 2, 0, 0), option(2, 3, 1, 1, 0)],
            participants:
              answered === 1
                ? [{ id: 3, name: "Alice", answers: { "1": "yes", "2": "no" } }]
                : [
                    { id: 3, name: "Alice", answers: { "1": "yes", "2": "yes" } },
                    { id: 4, name: "Bob", answers: { "1": "yes", "2": "maybe" } },
                  ],
          }),
        );
      return undefined;
    });
    const first = wrap(<PublicPollPage />);
    await screen.findByTestId("poll-grid");
    expect(screen.queryByTestId("poll-best")).toBeNull();
    first.unmount();

    answered = 2;
    wrap(<PublicPollPage />);
    await screen.findByTestId("poll-grid");
    const rows = screen.getAllByTestId("poll-option");
    expect(rows[0].querySelector("[data-testid=poll-best]")?.textContent).toMatch(/best so far/i);
    expect(rows[1].querySelector("[data-testid=poll-best]")).toBeNull();
    expect(screen.queryByText(/most can make it/i)).toBeNull();
    // A short counts line per time, with the full words for screen readers.
    expect(rows[1].querySelector("[data-testid=poll-counts]")?.textContent).toContain("1 yes · 1 if need be · 0 no");
    const totals = screen.getByTestId("poll-totals");
    expect(totals.closest("tfoot")).toBeTruthy();
    const cells = totals.querySelectorAll("td");
    expect(cells[0].textContent).toBe("2");
    expect(cells[1].textContent).toBe("1+1");
  });

  it("says when only the people invited take part", async () => {
    at(`/p/${SLUG}`);
    stub((_m, url) => (url === "/auth/accounts" ? json(200, { accounts: [] }) : json(403, { error: { code: "POLL_NOT_INVITED" } })));
    wrap(<PublicPollPage />);
    expect((await screen.findByTestId("poll-not-available")).textContent).toMatch(/invited/i);
  });
});

describe("public poll page language", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.resetModules();
  });

  it("follows the visitor's browser language, with no account", async () => {
    at(`/p/${SLUG}`);
    stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET") return json(200, view());
      return undefined;
    });
    // A fresh start of the language store, as the page's first load is.
    vi.spyOn(navigator, "languages", "get").mockReturnValue(["sv-SE", "en-US"]);
    vi.resetModules();
    const runtime = await import("@/lib/i18n/runtime");
    await vi.waitFor(() => expect(runtime.getI18nState().ready).toBe(true));
    expect(runtime.getI18nState().locale).toBe("sv");
    const { I18nProvider } = await import("@/components/I18nProvider");
    const { PublicPollPage: Page } = await import("../PublicPollPage");
    render(
      <I18nProvider>
        <Page />
      </I18nProvider>,
    );
    expect(await screen.findByText("Vilka tider passar dig?")).toBeTruthy();
    expect(screen.getByText("Först ditt namn")).toBeTruthy();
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
