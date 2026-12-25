import { screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import { renderWithIntl } from "@/test/intl";
import type { CalendarEvent } from "@/types/calendar";

vi.mock("framer-motion", () => ({
  AnimatePresence: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

vi.mock("@/lib/motion/AnimatedDiv", () => ({
  AnimatedDiv: ({ children, ...props }: React.HTMLAttributes<HTMLDivElement> & Record<string, unknown>) => {
    // eslint-disable-next-line @typescript-eslint/no-unused-vars
    const { variants, initial, animate, exit, ...rest } = props;
    return <div {...(rest as React.HTMLAttributes<HTMLDivElement>)}>{children}</div>;
  },
}));

const ev = (id: string, title: string, calendars?: string[], day = 4): CalendarEvent =>
  ({
    id,
    title,
    description: "",
    location: "",
    start_time: `2026-12-0${day}T10:00:00`,
    end_time: `2026-12-0${day}T11:00:00`,
    all_day: false,
    recurrence_rule: null,
    attendees: "[]",
    organizer: "",
    status: "confirmed",
    source: "local",
    source_uid: null,
    meeting_url: null,
    color: null,
    reminder_minutes: null,
    created_at: "",
    updated_at: "",
    calendars,
  }) as CalendarEvent;
const EVENTS = vi.hoisted(() => [] as CalendarEvent[]);

const env = vi.hoisted(() => ({ mobile: false }));
vi.mock("@/hooks/useIsMobile", () => ({ useIsMobile: () => env.mobile }));

const store = vi.hoisted(() => ({
  selectedDate: new Date(2026, 11, 4, 12),
  viewMode: "month" as "month" | "week" | "day",
  showEventForm: true,
  editingEventId: null as string | null,
  setViewMode: () => {},
  setDate: () => {},
  selectEvent: () => {},
  openEventForm: () => {},
  closeEventForm: () => {},
  monthDensity: "comfortable" as "comfortable" | "compact",
}));
vi.mock("@/stores/useCalendarStore", () => ({
  useCalendarStore: (selector: (s: typeof store) => unknown) => selector(store),
}));
vi.mock("@/stores/useUiStore", () => ({
  useUiStore: (selector: (s: { effectiveAnimationMode: string }) => unknown) => selector({ effectiveAnimationMode: "off" }),
}));
vi.mock("@/hooks/useGraphCalendars", () => ({ useGraphCalendars: () => ({ data: undefined }), graphOrigin: () => null }));
vi.mock("@/hooks/useTasks", () => ({ useTasks: () => ({ data: undefined }), useUpdateTask: () => ({ mutate: vi.fn() }) }));
vi.mock("@/hooks/useCalendarTaskLists", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useCalendarTaskLists")>()),
  useHiddenCalendarTaskLists: () => new Set<number>(),
}));
vi.mock("@/hooks/useCalDavAccounts", () => ({ useCalDavAccounts: () => ({ data: undefined }) }));
vi.mock("../CalendarQuickList", () => ({ CalendarQuickList: () => null, CalendarQuickListButton: () => null }));
const quick = vi.hoisted(() => ({ hidden: new Set<string>() }));
vi.mock("@/hooks/useCalendarQuickList", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/hooks/useCalendarQuickList")>();
  return {
    ...actual,
    useQuickHiddenCalendars: () => quick.hidden,
    useShownEvents: (events: Parameters<typeof actual.shownEvents>[0] | undefined) => actual.shownEvents(events ?? [], quick.hidden),
  };
});
vi.mock("@/hooks/useCalendar", () => ({
  useCalendarEvents: () => ({ data: { events: EVENTS } }),
  useGoogleCalendars: () => ({ data: undefined }),
  useCalendarEvent: () => ({ data: null }),
  useCreateEvent: () => ({ isPending: false, mutate: vi.fn() }),
  useUpdateEvent: () => ({ isPending: false, mutate: vi.fn() }),
  useDeleteEvent: () => ({ isPending: false, mutate: vi.fn() }),
}));
vi.mock("@/hooks/useCalendarStickers", () => ({
  useCalendarStickers: () => ({ data: undefined }),
  usePutSticker: () => ({ mutate: vi.fn() }),
  useDeleteSticker: () => ({ mutate: vi.fn() }),
}));
vi.mock("../dayNotes", () => ({
  useCalendarDayNotes: () => ({ notes: new Map(), open: undefined }),
  useOpenDayNoteAction: () => undefined,
  DayNoteMark: () => null,
}));
vi.mock("@/hooks/useFloatingWindow", () => ({
  useFloatingWindow: () => ({
    attachWindow: () => {},
    style: {},
    resizeHandle: null,
    dragProps: { onPointerDown: undefined, onDoubleClick: undefined, style: undefined },
  }),
}));

import { MonthView } from "../MonthView";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";

/** Moving events (#270) saves through react-query. */
function QueryWrapper({ children }: { children: React.ReactNode }) {
  return <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>;
}

// The grid's height as a ResizeObserver reports it (jsdom has none).
let gridHeight = 0;
class FakeResizeObserver {
  constructor(private cb: ResizeObserverCallback) {}
  observe() {
    this.cb([{ contentRect: { height: gridHeight } } as ResizeObserverEntry], this as unknown as ResizeObserver);
  }
  unobserve() {}
  disconnect() {}
}

const dayCell = () => screen.getByText("Event 1").closest("[data-density] > div") as HTMLElement;

beforeEach(() => {
  // Eight events on 4 December.
  EVENTS.splice(0, EVENTS.length, ...[1, 2, 3, 4, 5, 6, 7, 8].map((n) => ev(`e${n}`, `Event ${n}`)));
  quick.hidden = new Set();
  env.mobile = true;
  store.monthDensity = "comfortable";
  vi.stubGlobal("ResizeObserver", FakeResizeObserver);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("month view density", () => {
  it("comfortable shows two events a day on a phone, the rest behind +N more", () => {
    gridHeight = 6 * 117;
    renderWithIntl(<MonthView weekStartsOn={1} timeFormat="24h" />, { wrapper: QueryWrapper });
    expect(screen.getByText("Event 2")).toBeTruthy();
    expect(screen.queryByText("Event 3")).toBeNull();
    expect(screen.getByText("+6 more")).toBeTruthy();
    expect(screen.getByText("Event 1").closest("button")?.className).toMatch(/text-\[10px\]/);
    expect(dayCell().className).toMatch(/\bp-1\b/);
  });

  it("compact fits as many as the day cell's height holds, in smaller, tighter rows", () => {
    store.monthDensity = "compact";
    gridHeight = 6 * 117;
    renderWithIntl(<MonthView weekStartsOn={1} timeFormat="24h" />, { wrapper: QueryWrapper });
    for (const n of [1, 2, 3, 4, 5]) expect(screen.getByText(`Event ${n}`)).toBeTruthy();
    expect(screen.queryByText("Event 6")).toBeNull();
    expect(screen.getByText("+3 more")).toBeTruthy();
    const chip = screen.getByText("Event 1").closest("button")!;
    expect(chip.className).toMatch(/text-\[9px\]/);
    expect(chip.className).toMatch(/leading-3/);
    expect(chip.className).toMatch(/truncate/);
    expect(dayCell().className).toMatch(/\bp-0\.5\b/);
  });

  it("compact still shows three a day in a short phone cell", () => {
    store.monthDensity = "compact";
    gridHeight = 6 * 82;
    renderWithIntl(<MonthView weekStartsOn={1} timeFormat="24h" />, { wrapper: QueryWrapper });
    expect(screen.getByText("Event 3")).toBeTruthy();
    expect(screen.queryByText("Event 4")).toBeNull();
    expect(screen.getByText("+5 more")).toBeTruthy();
  });

  it("keeps the whole day cell a tap target in compact", () => {
    store.monthDensity = "compact";
    gridHeight = 6 * 82;
    renderWithIntl(<MonthView weekStartsOn={1} timeFormat="24h" />, { wrapper: QueryWrapper });
    expect(dayCell().className).toMatch(/cursor-pointer/);
    // The date stays a 24 px button.
    expect(screen.getAllByRole("button", { name: "4" })[0].className).toMatch(/size-6/);
  });
});
