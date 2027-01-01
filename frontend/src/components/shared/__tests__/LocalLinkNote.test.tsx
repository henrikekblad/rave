import { act, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BookingPageForm } from "@/components/booking/BookingPageForm";
import { ExternalShareSection } from "@/components/files/ExternalShareSection";
import { ShareDialog } from "@/components/files/ShareDialog";
import { PollForm } from "@/components/polls/PollForm";
import { PublicLinksStatusSection } from "@/components/settings/PublicLinksStatusSection";
import { LOCAL_LINK_DOCS_URL, LocalLinkNote } from "../LocalLinkNote";

/*
 * Links for people outside on an address only the local network reaches
 * (board card #344): the server says so (`public_links_local`,
 * `files_external_links_local` in /api/health) and the web notes it where
 * such a link is made or shown.
 */

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

function stub(capabilities: string[], extra: (url: string) => Response | undefined = () => undefined) {
  const calls: string[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input).replace(/^.*?\/api/, "");
      calls.push(url);
      if (url === "/health") return json(200, { status: "ok", capabilities });
      return extra(url) ?? json(404, { error: { code: "NOT_FOUND" } });
    }),
  );
  return calls;
}

function wrap(ui: ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

/** Wait until the capabilities are in, then whether the note shows. */
async function noteShown(calls: string[]): Promise<boolean> {
  await waitFor(() => expect(calls).toContain("/health"));
  await act(async () => {
    await new Promise((r) => setTimeout(r, 20));
  });
  return screen.queryByTestId("local-link-note") !== null;
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

const CALENDAR = ["calendar_booking", "calendar_public_pages"];
const FILES = ["files", "files_sharing", "files_public_links", "files_external"];

describe("LocalLinkNote", () => {
  it("says people outside cannot open the link, with the docs", async () => {
    stub([...CALENDAR, "public_links_local"]);
    wrap(<LocalLinkNote kind="calendar" />);
    const note = await screen.findByTestId("local-link-note");
    expect(note.textContent).toContain("People outside your network can't open this link");
    expect(screen.getByRole("link", { name: "Reaching Rave from outside" }).getAttribute("href")).toBe(LOCAL_LINK_DOCS_URL);
  });

  it("stays away on a public address", async () => {
    const calls = stub([...CALENDAR, ...FILES]);
    wrap(
      <>
        <LocalLinkNote kind="calendar" />
        <LocalLinkNote kind="files" />
        <LocalLinkNote kind="external" />
      </>,
    );
    expect(await noteShown(calls)).toBe(false);
  });

  it("calendar links: not while CALENDAR_PUBLIC_PAGES=false already hides them", async () => {
    const calls = stub(["calendar_booking", "public_links_local"]);
    wrap(<LocalLinkNote kind="calendar" />);
    expect(await noteShown(calls)).toBe(false);
  });

  it("invitations to people outside Rave go by their own address", async () => {
    const calls = stub([...FILES, "public_links_local"]);
    wrap(<LocalLinkNote kind="external" />);
    expect(await noteShown(calls)).toBe(false);
  });

  it("invitations on a local address say so", async () => {
    stub([...FILES, "files_external_links_local"]);
    wrap(<LocalLinkNote kind="external" />);
    expect((await screen.findByTestId("local-link-note")).textContent).toContain("invitation link");
  });
});

describe("where links for people outside are made", () => {
  it("the meeting poll form", async () => {
    stub([...CALENDAR, "public_links_local"]);
    wrap(<PollForm calendarId={3} poll={null} onDone={() => {}} />);
    expect(await screen.findByTestId("local-link-note")).toBeTruthy();
  });

  it("the meeting poll form on a public address", async () => {
    const calls = stub(CALENDAR);
    wrap(<PollForm calendarId={3} poll={null} onDone={() => {}} />);
    await screen.findByTestId("poll-form");
    expect(await noteShown(calls)).toBe(false);
  });

  it("the booking page form", async () => {
    stub([...CALENDAR, "public_links_local"]);
    wrap(<BookingPageForm calendarId={3} page={null} mode="free" onDone={() => {}} />);
    expect(await screen.findByTestId("local-link-note")).toBeTruthy();
  });

  it("the booking page form with the public pages off", async () => {
    const calls = stub(["calendar_booking", "public_links_local"]);
    wrap(<BookingPageForm calendarId={3} page={null} mode="free" onDone={() => {}} />);
    await screen.findByTestId("booking-page-form");
    expect(await noteShown(calls)).toBe(false);
  });

  const sharing = (url: string) =>
    url === "/files/5/sharing" ? json(200, { settings: { public_links: true, sharing: true, max_days: 0, default_days: 7 }, links: [], shares: [] }) : undefined;

  it("Files' public links", async () => {
    stub([...FILES, "public_links_local"], sharing);
    wrap(<ShareDialog item={{ id: 5, name: "plan.pdf" }} onClose={() => {}} />);
    await screen.findByTestId("share-new-link");
    const notes = await screen.findAllByTestId("local-link-note");
    expect(notes).toHaveLength(1);
  });

  it("Files' public links on a public address", async () => {
    const calls = stub(FILES, sharing);
    wrap(<ShareDialog item={{ id: 5, name: "plan.pdf" }} onClose={() => {}} />);
    await screen.findByTestId("share-new-link");
    expect(await noteShown(calls)).toBe(false);
  });

  it("sharing with people outside Rave", async () => {
    stub([...FILES, "files_external_links_local"]);
    wrap(<ExternalShareSection item={{ id: 9, name: "Receipts" }} shares={[]} />);
    expect((await screen.findByTestId("local-link-note")).textContent).toContain("invitation link");
  });
});

describe("Settings → Status", () => {
  it("names the local address for administrators", () => {
    render(<PublicLinksStatusSection links={{ url: "http://192.168.1.10:3011", local: true, external_url: "https://files.example.com", external_local: false }} />);
    expect(screen.getByText(/192\.168\.1\.10:3011/)).toBeTruthy();
    expect(screen.queryByText(/files\.example\.com/)).toBeNull();
    expect(screen.getByRole("link", { name: "Reaching Rave from outside" }).getAttribute("href")).toBe(LOCAL_LINK_DOCS_URL);
  });

  it("shows nothing when the addresses look public", () => {
    const { container } = render(<PublicLinksStatusSection links={{ url: "https://mail.example.com", local: false, external_url: null, external_local: false }} />);
    expect(container.textContent).toBe("");
  });
});
