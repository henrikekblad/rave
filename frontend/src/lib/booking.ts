/**
 * Booking pages and share links (#263): addresses, the links' fragments,
 * and the pure parts of the pages (slots by day, weekly spans).
 */
import type { BookingAudience, BookingConsent, BookingMode, BookingQuestion, BookingRules, QuestionKind, Slot, WeeklySpan } from "@/types/booking";

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";

/** The message key of an audience (in `booking.form` and `booking.owner`). */
export const AUDIENCE_KEY = {
  both: "audienceBoth",
  public: "audiencePublic",
  server: "audienceServer",
  listed: "audienceListed",
} as const satisfies Record<BookingAudience, string>;

/** The slug of `/b/<slug>` (with or without BASE_PATH), or null. */
export function slugFromPath(pathname: string): string | null {
  const m = /\/b\/([A-Za-z0-9_-]{22})\/?$/.exec(pathname);
  return m ? m[1] : null;
}

/** The token of `/c/<token>`, or null. */
export function linkTokenFromPath(pathname: string): string | null {
  const m = /\/c\/([A-Za-z0-9_-]{32})\/?$/.exec(pathname);
  return m ? m[1] : null;
}

/** What a booking page's fragment asks: confirm (`#v=`), manage (`#m=`) or move one of My bookings (`#move=`). */
export type PageIntent = { kind: "verify" | "manage"; ref: string } | { kind: "move"; id: string } | null;

export function intentFromHash(hash: string): PageIntent {
  const h = hash.replace(/^#/, "");
  const ref = /^(v|m)=([0-9a-f]{32}\.[A-Za-z0-9_-]{43})$/.exec(h);
  if (ref) return { kind: ref[1] === "v" ? "verify" : "manage", ref: ref[2] };
  const move = /^move=([0-9a-f]{32})$/.exec(h);
  if (move) return { kind: "move", id: move[1] };
  return null;
}

/** A public API path. */
export function publicBookingApi(slug: string, rest = "", query: Record<string, string | number | null | undefined> = {}): string {
  const q = Object.entries(query)
    .filter(([, v]) => v !== null && v !== undefined && v !== "")
    .map(([k, v]) => `${k}=${encodeURIComponent(String(v))}`)
    .join("&");
  return `${BASE}/api/public/booking/${slug}${rest ? `/${rest}` : ""}${q ? `?${q}` : ""}`;
}

/** The full address of a page's or link's path: under the server's public address, else this one. */
export function absoluteUrl(path: string, base: string | null, origin: string = typeof window === "undefined" ? "" : window.location.origin): string {
  if (base) return `${base.replace(/\/$/, "")}${path}`;
  return `${origin}${BASE}${path}`;
}

/** The local day (YYYY-MM-DD in the browser's zone) of an instant. */
export function localDay(iso: string): string {
  const d = new Date(iso);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** Slots grouped by the booker's local day, in order. */
export function slotsByDay(slots: Slot[]): { day: string; slots: Slot[] }[] {
  const out: { day: string; slots: Slot[] }[] = [];
  for (const s of [...slots].sort((a, b) => a.start.localeCompare(b.start))) {
    const day = localDay(s.start);
    const last = out[out.length - 1];
    if (last && last.day === day) last.slots.push(s);
    else out.push({ day, slots: [s] });
  }
  return out;
}

/**
 * The `count` days from `first` (local midnights) with each day's slots: the
 * day strip of a booking page, days without slots included.
 */
export function daysWithSlots(first: Date, count: number, slots: Slot[]): { day: string; date: Date; slots: Slot[] }[] {
  const byDay = new Map(slotsByDay(slots).map((d) => [d.day, d.slots]));
  return Array.from({ length: count }, (_, i) => {
    const date = addDays(first, i);
    const day = localDay(date.toISOString());
    return { day, date, slots: byDay.get(day) ?? [] };
  });
}

/**
 * The length (minutes) of a booking on a page, when there is one: the length
 * chosen on a free-times page, or the slots' length when they all have the same.
 */
export function meetingLength(mode: BookingMode, duration: number, slots: Slot[]): number | null {
  if (mode === "free") return duration;
  const lengths = new Set(slots.map((s) => Math.round((new Date(s.end).getTime() - new Date(s.start).getTime()) / 60_000)));
  return lengths.size === 1 ? [...lengths][0] : null;
}

/** Midnight (local) of the day `d` days after `from`. */
export function addDays(from: Date, d: number): Date {
  const x = new Date(from.getFullYear(), from.getMonth(), from.getDate() + d);
  return x;
}

function minutes(hhmm: string): number | null {
  const m = /^(\d{2}):(\d{2})$/.exec(hhmm);
  if (!m) return null;
  const v = Number(m[1]) * 60 + Number(m[2]);
  return Number(m[2]) < 60 && v <= 1440 ? v : null;
}

function hhmm(v: number): string {
  return `${String(Math.floor(v / 60)).padStart(2, "0")}:${String(v % 60).padStart(2, "0")}`;
}

/**
 * Slots of `length` minutes from `start` to `end` (e.g. hourly 16:00–22:00),
 * on each of `days`: the spans a fixed-slots page stores. A length that does
 * not divide the stretch leaves the rest out.
 */
export function slotGrid(days: number[], start: string, end: string, length: number): WeeklySpan[] {
  const a = minutes(start);
  const b = minutes(end === "00:00" ? "24:00" : end);
  if (a === null || b === null || b <= a || length < 5) return [];
  const out: WeeklySpan[] = [];
  for (const day of days) {
    for (let t = a; t + length <= b; t += length) out.push({ day, start: hhmm(t), end: hhmm(t + length) });
  }
  return out;
}

/** Whether a page's weekly spans are valid for its mode (what the server checks too). */
export function spansValid(spans: WeeklySpan[], mode: BookingMode): boolean {
  if (spans.length === 0) return false;
  for (const s of spans) {
    const a = minutes(s.start);
    const b = minutes(s.end === "00:00" ? "24:00" : s.end);
    if (a === null || b === null || a >= b || s.day < 0 || s.day > 6) return false;
  }
  if (mode === "slots") {
    for (let day = 0; day < 7; day++) {
      const d = spans
        .filter((s) => s.day === day)
        .map((s) => [minutes(s.start)!, minutes(s.end === "00:00" ? "24:00" : s.end)!] as const)
        .sort((x, y) => x[0] - y[0]);
      for (let i = 1; i < d.length; i++) if (d[i][0] < d[i - 1][1]) return false;
    }
  }
  return true;
}

/** Rules a new page starts from (as the server's `Rules::defaults`). */
export function defaultRules(mode: BookingMode, timeZone: string): BookingRules {
  const weekly =
    mode === "free"
      ? [0, 1, 2, 3, 4].map((day) => ({ day, start: "09:00", end: "17:00" }))
      : slotGrid([0, 1, 2, 3, 4, 5, 6], "07:00", "16:00", 180);
  return {
    time_zone: timeZone,
    weekly,
    durations: [30],
    step: 30,
    buffer_before: 0,
    buffer_after: 0,
    min_notice: 60,
    horizon_days: 60,
    busy_calendars: [],
    capacity: 1,
    max_per_week: null,
    max_per_month: null,
    max_open: null,
    approval: false,
    book_at_once: false,
    team: "none",
    questions: [],
    max_guests: 0,
    consent: null,
  };
}

/*
 * A page's own questions, guests and policy (#330), checked as the server
 * checks them (`booking::questions`).
 */

/** Questions a page may have, options a choice may have, guests a booker may add. */
export const MAX_QUESTIONS = 10;
export const MAX_OPTIONS = 20;
export const MAX_GUESTS = 5;
export const MAX_SHORT_ANSWER = 200;
export const MAX_LONG_ANSWER = 2000;

/** A new question of `kind`, with an id no other question of `taken` has. */
export function newQuestion(kind: QuestionKind, taken: BookingQuestion[]): BookingQuestion {
  let n = taken.length + 1;
  while (taken.some((q) => q.id === `q${n}`)) n += 1;
  return { id: `q${n}`, label: "", kind, required: false, options: kind === "choice" ? [""] : [], lengths: [] };
}

/** An https address without a user or password, one line. */
export function httpsOk(url: string): boolean {
  const m = /^https:\/\/([^/?#]*)/.exec(url);
  return !!m && m[1] !== "" && !m[1].includes("@") && url.length <= 500 && !/[\s<>"]/.test(url);
}

/** Whether a page's questions, guest limit and policy would be saved (`free`: a free-times page). */
export function questionsValid(questions: BookingQuestion[], free: boolean, maxGuests: number, consent: BookingConsent | null): boolean {
  if (questions.length > MAX_QUESTIONS || questions.filter((q) => q.lengths.length > 0).length > 1) return false;
  const ok = questions.every((q) => {
    const label = q.label.trim();
    if (label === "" || label.length > 200) return false;
    if (q.kind === "choice") {
      const opts = q.options.map((o) => o.trim());
      if (opts.length === 0 || opts.length > MAX_OPTIONS || opts.some((o) => o === "" || o.length > 100) || new Set(opts).size !== opts.length) return false;
    }
    if (q.lengths.length > 0) {
      if (!free || q.kind !== "choice" || !q.required || q.lengths.length !== q.options.length || q.lengths.some((d) => !Number.isInteger(d) || d < 5 || d > 720)) return false;
    }
    return true;
  });
  const consentOk = !consent || (consent.text.trim() !== "" && consent.text.trim().length <= 200 && httpsOk(consent.url.trim()));
  return ok && maxGuests >= 0 && maxGuests <= MAX_GUESTS && consentOk;
}

/** The page's service question, if one of its questions is. */
export function serviceOf(questions: BookingQuestion[] | undefined): BookingQuestion | null {
  return questions?.find((q) => q.lengths.length > 0) ?? null;
}

/** What is missing from a booker's answers: the required questions not answered, by id. */
export function missingAnswers(questions: BookingQuestion[], answers: Record<string, string>): string[] {
  return questions.filter((q) => q.required && !(answers[q.id] ?? "").trim()).map((q) => q.id);
}

/** The browser's zone (IANA), else UTC. */
export function browserZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}
