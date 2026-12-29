import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { useCalendarStore } from "@/stores/useCalendarStore";
import { CalendarSidePanel, CalendarSidePanelButton, useCalendarSidePanel } from "../CalendarSidePanel";

const api = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn() }));
vi.mock("@/lib/api", () => ({ apiGet: api.get, apiPut: api.put, apiPost: vi.fn(), apiPatch: vi.fn(), apiDelete: vi.fn() }));
// The lists below the months have tests of their own.
const lists = vi.hoisted(() => ({ bookings: 0, hidden: new Set<string>() }));
vi.mock("../CalendarQuickList", () => ({ CalendarQuickList: () => <div data-testid="calendar-quick-list" /> }));
vi.mock("../HappeningSoon", () => ({
  HappeningSoon: () => <div data-testid="happening-soon" />,
  useUpcomingBookings: () => ({ data: { bookings: Array.from({ length: lists.bookings }, (_, i) => ({ key: `b${i}` })) } }),
}));
vi.mock("@/hooks/useCalendarQuickList", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useCalendarQuickList")>()),
  useQuickCalendarGroups: () => [{ id: "rave", calendars: [{ key: "rave:1" }, { key: "rave:2" }] }],
  useQuickHiddenCalendars: () => lists.hidden,
}));

const event = (start: string, end: string, all_day = false) => ({
  id: `ev-${start}`,
  title: "Planning",
  start_time: start,
  end_time: end,
  all_day,
  source: "rave",
  status: "confirmed",
  color: null,
});

/** The panel where its setting opens it, as CalendarPanel shows it. */
function Panel() {
  const [open] = useCalendarSidePanel();
  return (
    <>
      <CalendarSidePanelButton />
      {open && <CalendarSidePanel weekStartsOn={1} showWeekNumbers />}
    </>
  );
}

function setup(prefs: Record<string, unknown> = {}) {
  api.get.mockImplementation(async (path: string) => {
    if (path === "/health") return { status: "ok", capabilities: [] };
    if (path === "/settings/display") return { theme: "system", ...prefs };
    if (path.startsWith("/calendar/events"))
      return {
        events: [
          event("2027-03-10T09:00:00", "2027-03-10T10:00:00"),
          // All day on the 18th and 19th: ends at midnight, the 20th stays plain.
          event("2027-03-18T00:00:00", "2027-03-20T00:00:00", true),
        ],
      };
    throw new Error(`unexpected ${path}`);
  });
  api.put.mockImplementation(async (_path: string, body: Record<string, unknown>) => ({ theme: "system", ...prefs, ...body }));
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  renderWithIntl(
    <QueryClientProvider client={client}>
      <Panel />
    </QueryClientProvider>,
  );
}

const day = (name: RegExp) => screen.getByRole("button", { name });

describe("the calendar's side panel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    lists.bookings = 0;
    lists.hidden = new Set();
    useCalendarStore.setState({ selectedDate: new Date(2027, 2, 3), viewMode: "week" });
  });

  it("shows the month shown and the next, the week shown marked and days with events bold", async () => {
    setup();
    const months = screen.getAllByTestId("mini-month");
    expect(months.map((m) => within(m).getByRole("heading").textContent)).toEqual(["March 2027", "April 2027"]);
    // Week of Wednesday March 3rd, starting Monday: 1–7 March.
    const march = months[0];
    const marked = [...march.querySelectorAll("[data-shown]")].map((td) => td.textContent);
    expect(marked).toEqual(["1", "2", "3", "4", "5", "6", "7"]);
    await waitFor(() => expect(day(/March 10, 2027/).className).toContain("font-bold"));
    expect(day(/March 18, 2027/).className).toContain("font-bold");
    expect(day(/March 19, 2027/).className).toContain("font-bold");
    expect(day(/March 20, 2027/).className).not.toContain("font-bold");
    expect(screen.getByTestId("calendar-quick-list")).toBeTruthy();
  });

  it("goes to a day picked, and to a week by its number", () => {
    setup();
    fireEvent.click(day(/April 14, 2027/));
    expect(useCalendarStore.getState().selectedDate).toEqual(new Date(2027, 3, 14));
    useCalendarStore.setState({ viewMode: "month" });
    fireEvent.click(screen.getByRole("button", { name: "Show week 11" }));
    expect(useCalendarStore.getState().viewMode).toBe("week");
    expect(useCalendarStore.getState().selectedDate).toEqual(new Date(2027, 2, 15));
  });

  it("pages the months, and comes back when the calendar moves to a month not shown", () => {
    setup();
    const titles = () => screen.getAllByTestId("mini-month").map((m) => within(m).getByRole("heading").textContent);
    fireEvent.click(within(screen.getByTestId("calendar-side-panel")).getByRole("button", { name: "Next" }));
    fireEvent.click(within(screen.getByTestId("calendar-side-panel")).getByRole("button", { name: "Next" }));
    expect(titles()).toEqual(["May 2027", "June 2027"]);
    fireEvent.click(day(/June 2, 2027/));
    expect(titles()).toEqual(["May 2027", "June 2027"]);
    act(() => useCalendarStore.setState({ selectedDate: new Date(2027, 0, 5) }));
    expect(titles()).toEqual(["January 2027", "February 2027"]);
  });

  it("closes and opens from the header's button, kept as a setting", async () => {
    setup();
    fireEvent.click(screen.getByRole("button", { name: "Hide side panel" }));
    await waitFor(() => expect(screen.queryByTestId("calendar-side-panel")).toBeNull());
    expect(api.put).toHaveBeenCalledWith("/settings/display", { calendar_side_panel: false });
    expect(screen.getByRole("button", { name: "Show side panel" }).getAttribute("aria-pressed")).toBe("false");
  });

  it("folds the calendars, saying how many are hidden, and keeps the choice", async () => {
    lists.hidden = new Set(["rave:2"]);
    setup();
    const heading = within(screen.getByTestId("side-panel-calendars")).getByRole("button", { name: "Calendars" });
    expect(heading.getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(heading);
    await waitFor(() => expect(screen.queryByTestId("calendar-quick-list")).toBeNull());
    expect(api.put).toHaveBeenCalledWith("/settings/display", { calendar_panel_calendars: false });
    expect(within(screen.getByTestId("side-panel-calendars")).getByRole("button").textContent).toBe("Calendars (1 hidden)");
    expect(screen.getByTestId("happening-soon")).toBeTruthy();
  });

  it("puts Happening soon above the calendars while it has bookings", () => {
    const order = () => [...screen.getByTestId("calendar-side-panel").querySelectorAll("[data-testid^=side-panel-]")].map((e) => e.getAttribute("data-testid"));
    setup();
    expect(order()).toEqual(["side-panel-calendars", "side-panel-soon"]);
    cleanup();
    lists.bookings = 2;
    setup({ calendar_panel_soon: false });
    expect(order()).toEqual(["side-panel-soon", "side-panel-calendars"]);
  });

  it("stays closed where the setting closed it", async () => {
    setup({ calendar_side_panel: false });
    await screen.findByRole("button", { name: "Show side panel" });
    expect(screen.queryByTestId("calendar-side-panel")).toBeNull();
  });
});
