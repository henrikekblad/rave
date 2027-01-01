import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ConfirmDialogHost } from "@/components/shared/ConfirmDialog";
import { defaultRules } from "@/lib/booking";
import type { BookingPage, HostTeam, PublicPageView, TeamMember } from "@/types/booking";
import { MyTeams } from "../MyTeams";
import { PublicBookingPage } from "../PublicBookingPage";
import { TeamHosts } from "../TeamHosts";

/*
 * Team booking pages (#331): the owner invites and removes hosts; an invited
 * user accepts with one of their own calendars, changes it, or leaves.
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
  return render(
    <QueryClientProvider client={client}>
      {ui}
      <ConfirmDialogHost />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

const page: BookingPage = {
  id: 7,
  slug: SLUG,
  calendar_id: 1,
  mode: "free",
  title: "Interview",
  description: "",
  enabled: true,
  audience: "server",
  allowed: [],
  rules: { ...defaultRules("free", "UTC"), team: "collective" },
  created_at: 1,
  updated_at: 1,
  path: `/b/${SLUG}`,
};

describe("a team page's hosts (owner)", () => {
  it("lists who accepted, invites by login and removes after asking", async () => {
    let members: TeamMember[] = [{ login: "bob@example.com", status: "accepted", invited_at: 1, accepted_at: 2 }];
    const calls = stub((method, url, body) => {
      if (url === "/calendar/booking-pages/7/team" && method === "GET") return json(200, { members });
      if (url === "/calendar/booking-pages/7/team" && method === "POST") {
        const m: TeamMember = { login: (body as { login: string }).login, status: "invited", invited_at: 3, accepted_at: null };
        members = [...members, m];
        return json(201, m);
      }
      if (url.startsWith("/calendar/booking-pages/7/team/") && method === "DELETE") {
        members = members.filter((m) => `/calendar/booking-pages/7/team/${encodeURIComponent(m.login)}` !== url);
        return json(200, { status: "deleted" });
      }
    });
    wrap(<TeamHosts page={page} />);
    expect(await screen.findByText("bob@example.com")).toBeTruthy();
    expect(screen.getByText("Host")).toBeTruthy();

    fireEvent.change(screen.getByTestId("booking-team-invite"), { target: { value: " carol@example.com " } });
    fireEvent.keyDown(screen.getByTestId("booking-team-invite"), { key: "Enter" });
    expect(await screen.findByText("carol@example.com")).toBeTruthy();
    expect(screen.getByText("Invited")).toBeTruthy();
    expect(calls.find((c) => c.method === "POST")?.body).toEqual({ login: "carol@example.com" });

    fireEvent.click(screen.getByRole("button", { name: "Remove carol@example.com" }));
    fireEvent.click(await screen.findByRole("button", { name: "Remove" }));
    await waitFor(() => expect(screen.queryByText("carol@example.com")).toBeNull());
    expect(calls.some((c) => c.method === "DELETE" && c.url === `/calendar/booking-pages/7/team/${encodeURIComponent("carol@example.com")}`)).toBe(true);
  });

  it("says why an invitation failed", async () => {
    stub((method, url) => {
      if (url === "/calendar/booking-pages/7/team" && method === "GET") return json(200, { members: [] });
      if (method === "POST") return json(404, { error: { code: "BOOKING_HOST_NOT_FOUND", message: "x" } });
    });
    wrap(<TeamHosts page={page} />);
    expect(await screen.findByText("No hosts invited yet.")).toBeTruthy();
    fireEvent.change(screen.getByTestId("booking-team-invite"), { target: { value: "nobody@example.com" } });
    fireEvent.click(screen.getByRole("button", { name: "Invite" }));
    await waitFor(() => expect((screen.getByTestId("booking-team-invite") as HTMLInputElement).value).toBe("nobody@example.com"));
  });
});

const invitation: HostTeam = {
  page_slug: SLUG,
  owner_login: "alice@example.com",
  page_title: "Interview",
  member_login: "bob@example.com",
  status: "invited",
  calendar_id: null,
  busy_all: true,
  invited_at: 1,
  accepted_at: null,
};

function hostServer(teams: HostTeam[]) {
  let list = teams;
  return stub((method, url, body) => {
    if (url === "/health") return json(200, { status: "ok", capabilities: ["calendar_booking"] });
    if (url === "/calendar/calendars")
      return json(200, {
        own: [
          { id: 1, uid: "u1", name: "", color: "blue", default: true, position: 0, events: 0, members: 0 },
          { id: 4, uid: "u4", name: "Work", color: "green", default: false, position: 1, events: 0, members: 0 },
        ],
        shared_with_me: [],
      });
    if (url === "/booking-teams" && method === "GET") return json(200, { teams: list });
    if (url === `/booking-teams/${SLUG}` && method === "PUT") {
      const b = body as { calendar_id: number; busy_all: boolean };
      list = list.map((t) => ({ ...t, status: "accepted", calendar_id: b.calendar_id, busy_all: b.busy_all }));
      return json(200, list[0]);
    }
    if (url === `/booking-teams/${SLUG}` && method === "DELETE") {
      list = [];
      return json(200, { status: "deleted" });
    }
  });
}

describe("team booking pages (invited host)", () => {
  it("shows nothing without invitations", async () => {
    const calls = hostServer([]);
    const { container } = wrap(<MyTeams />);
    await waitFor(() => expect(calls.some((c) => c.url === "/booking-teams")).toBe(true));
    expect(container.querySelector("[data-testid=booking-teams]")).toBeNull();
  });

  it("accepts with the calendar chosen and whether other calendars count", async () => {
    const calls = hostServer([invitation]);
    wrap(<MyTeams />);
    expect(await screen.findByText("Interview")).toBeTruthy();
    expect(screen.getByText("Page of alice@example.com")).toBeTruthy();
    expect(screen.getByText("Invitation")).toBeTruthy();
    fireEvent.change(await screen.findByTestId("booking-team-calendar"), { target: { value: "rave:4" } });
    fireEvent.click(screen.getByRole("checkbox", { name: /My other calendars count as busy too/ }));
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(calls.find((c) => c.method === "PUT")?.body).toEqual({ calendar_id: 4, busy_all: false }));
    expect(await screen.findByText("You host")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save" })).toBeTruthy();
  });

  it("declines an invitation at once, and asks before stopping to host", async () => {
    let calls = hostServer([invitation]);
    const first = wrap(<MyTeams />);
    fireEvent.click(await screen.findByRole("button", { name: "Decline" }));
    await waitFor(() => expect(calls.some((c) => c.method === "DELETE" && c.url === `/booking-teams/${SLUG}`)).toBe(true));
    first.unmount();

    calls = hostServer([{ ...invitation, status: "accepted", calendar_id: 1 }]);
    wrap(<MyTeams />);
    fireEvent.click(await screen.findByRole("button", { name: "Stop hosting" }));
    expect(await screen.findByText("Stop hosting Interview?")).toBeTruthy();
    expect(calls.some((c) => c.method === "DELETE")).toBe(false);
  });
});

describe("a team page as visitors see it", () => {
  it("says whether they meet everyone or one of the team", async () => {
    window.history.replaceState(null, "", `/b/${SLUG}`);
    const view: PublicPageView = {
      title: "Interview",
      description: "",
      mode: "free",
      owner_name: "Alice",
      time_zone: "UTC",
      durations: [60],
      duration: 60,
      approval: false,
      book_at_once: false,
      team: "round_robin",
      anonymous: true,
      sign_in_required: false,
      may_book: true,
      signed_in: false,
      from: new Date().toISOString(),
      to: new Date(Date.now() + 7 * 86_400_000).toISOString(),
      until: new Date(Date.now() + 60 * 86_400_000).toISOString(),
      slots: [],
      mine: [],
      questions: [],
      max_guests: 0,
      consent: null,
    };
    stub((method, url) => {
      if (url === "/auth/accounts") return json(200, { accounts: [] });
      if (method === "GET" && url.startsWith(`/public/booking/${SLUG}?`)) return json(200, view);
    });
    wrap(<PublicBookingPage />);
    expect(await screen.findByText(/You meet one person from the team/)).toBeTruthy();
    expect(screen.queryByText(/You meet the whole team/)).toBeNull();
  });
});
