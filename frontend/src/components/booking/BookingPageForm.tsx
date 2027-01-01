"use client";

import { useMemo, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { DateTimeField } from "@/components/shared/DateTimeField";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { LocalLinkNote } from "@/components/shared/LocalLinkNote";
import { Switch } from "@/components/ui/switch";
import { useQuickCalendarGroups } from "@/hooks/useCalendarQuickList";
import { useSaveBookingPage, type PageInput } from "@/hooks/useBooking";
import { errorMessage } from "@/lib/apiErrors";
import { AUDIENCE_KEY, browserZone, defaultRules, questionsValid, serviceOf, slotGrid, spansValid } from "@/lib/booking";
import { formatWeekday } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import type { BookingAudience, BookingMode, BookingPage, BookingRules, BookingTeam, WeeklySpan } from "@/types/booking";
import { BookingQuestionsEditor } from "./BookingQuestionsEditor";
import { TeamHosts } from "./TeamHosts";

const TEAM_KEY: Record<BookingTeam, "teamNone" | "teamCollective" | "teamRoundRobin"> = { none: "teamNone", collective: "teamCollective", round_robin: "teamRoundRobin" };

/** Weekdays as the page stores them (0 = Monday) to `formatWeekday`'s (0 = Sunday). */
const WEEK = [0, 1, 2, 3, 4, 5, 6];
const jsDay = (d: number) => (d + 1) % 7;

function numberOr(v: string, fallback: number | null): number | null {
  const n = Number(v);
  return v.trim() === "" ? fallback : Number.isFinite(n) ? Math.round(n) : fallback;
}

/** Opening hours, one stretch per weekday (free times). */
function HoursEditor({ weekly, onChange }: { weekly: WeeklySpan[]; onChange: (w: WeeklySpan[]) => void }) {
  const t = useTranslations("booking.form");
  return (
    <div className="space-y-1.5" data-testid="booking-hours">
      {WEEK.map((day) => {
        const span = weekly.find((s) => s.day === day);
        const set = (patch: Partial<WeeklySpan> | null) => {
          const rest = weekly.filter((s) => s.day !== day);
          onChange(patch === null ? rest : [...rest, { day, start: span?.start ?? "09:00", end: span?.end ?? "17:00", ...patch }].sort((a, b) => a.day - b.day));
        };
        return (
          <div key={day} className="flex flex-wrap items-center gap-2 text-sm">
            <label className="flex w-28 items-center gap-2">
              <input type="checkbox" className="size-4" checked={!!span} onChange={(e) => set(e.target.checked ? {} : null)} />
              {formatWeekday(jsDay(day), "long")}
            </label>
            {span && (
              <>
                <DateTimeField timeOnly value={span.start} onChange={(v) => set({ start: v })} ariaLabel={t("from")} className="w-28" />
                <span aria-hidden>–</span>
                <DateTimeField timeOnly value={span.end === "24:00" ? "00:00" : span.end} onChange={(v) => set({ end: v === "00:00" ? "24:00" : v })} ariaLabel={t("to")} className="w-28" />
              </>
            )}
          </div>
        );
      })}
    </div>
  );
}

/** The slot grid of a fixed-slots page: made from days, a stretch and a length. */
function SlotsEditor({ weekly, onChange }: { weekly: WeeklySpan[]; onChange: (w: WeeklySpan[]) => void }) {
  const t = useTranslations("booking.form");
  const [days, setDays] = useState<number[]>(() => [...new Set(weekly.map((s) => s.day))].sort());
  const [start, setStart] = useState(weekly[0]?.start ?? "07:00");
  const [end, setEnd] = useState(() => {
    const e = weekly.length ? weekly[weekly.length - 1].end : "16:00";
    return e === "24:00" ? "00:00" : e;
  });
  const [length, setLength] = useState(() => {
    const s = weekly[0];
    if (!s) return 180;
    const m = (x: string) => Number(x.slice(0, 2)) * 60 + Number(x.slice(3));
    return m(s.end) - m(s.start);
  });
  const make = () => onChange(slotGrid(days, start, end, length));
  const byDay = WEEK.map((d) => weekly.filter((s) => s.day === d));
  return (
    <div className="space-y-2" data-testid="booking-slots-editor">
      <div className="flex flex-wrap gap-2">
        {WEEK.map((d) => (
          <label key={d} className="flex items-center gap-1 text-sm">
            <input type="checkbox" className="size-4" checked={days.includes(d)} onChange={(e) => setDays(e.target.checked ? [...days, d].sort() : days.filter((x) => x !== d))} />
            {formatWeekday(jsDay(d))}
          </label>
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <DateTimeField timeOnly value={start} onChange={setStart} ariaLabel={t("from")} className="w-28" />
        <span aria-hidden>–</span>
        <DateTimeField timeOnly value={end} onChange={setEnd} ariaLabel={t("to")} className="w-28" />
        <label className="flex items-center gap-1">
          {t("slotLength")}
          <Input type="number" min={5} max={1440} step={5} value={length} onChange={(e) => setLength(Number(e.target.value) || 60)} className="w-20" />
        </label>
        <Button type="button" variant="outline" size="sm" onClick={make} data-testid="booking-make-slots">
          {t("makeSlots")}
        </Button>
      </div>
      <ul className="space-y-0.5 text-xs text-muted-foreground" data-testid="booking-slot-summary">
        {byDay.map((spans, d) =>
          spans.length ? (
            <li key={d}>
              <span className="font-medium text-foreground">{formatWeekday(jsDay(d))}</span>: {spans.map((s) => `${s.start}–${s.end}`).join(", ")}
            </li>
          ) : null,
        )}
      </ul>
    </div>
  );
}

/** The calendars whose busy times block slots (the page's own calendar always counts for free times). */
function BusyCalendars({ value, onChange, own }: { value: string[]; onChange: (v: string[]) => void; own: string }) {
  const tq = useTranslations("calendar.quickList");
  const groups = useQuickCalendarGroups().filter((g) => g.source !== "shared" && g.source !== "tasks");
  return (
    <div className="max-h-40 space-y-1 overflow-y-auto rounded-md border border-border p-2" data-testid="booking-busy-calendars">
      {groups.flatMap((g) =>
        g.calendars
          .filter((c) => c.key !== own)
          .map((c) => (
            <label key={c.key} className="flex items-center gap-2 text-sm">
              <input type="checkbox" className="size-4" checked={value.includes(c.key)} onChange={(e) => onChange(e.target.checked ? [...value, c.key] : value.filter((k) => k !== c.key))} />
              <span className="truncate">{c.name ?? tq("raveCalendar")}</span>
              {g.account && <span className="truncate text-xs text-muted-foreground">{g.account}</span>}
            </label>
          )),
      )}
    </div>
  );
}

/**
 * Making or changing a booking page of one of the user's calendars: what it
 * is called, who may book, its weekly hours or slot grid, and its rules.
 */
export function BookingPageForm({ calendarId, page, mode: newMode, onDone }: { calendarId: number; page: BookingPage | null; mode: BookingMode; onDone: (saved?: BookingPage) => void }) {
  const t = useTranslations("booking.form");
  const save = useSaveBookingPage();
  const mode = page?.mode ?? newMode;
  const [title, setTitle] = useState(page?.title ?? "");
  const [description, setDescription] = useState(page?.description ?? "");
  const [enabled, setEnabled] = useState(page?.enabled ?? true);
  const [audience, setAudience] = useState<BookingAudience>(page?.audience ?? "both");
  const [allowed, setAllowed] = useState((page?.allowed ?? []).join(", "));
  const [rules, setRules] = useState<BookingRules>(() => ({ ...defaultRules(mode, browserZone()), ...page?.rules }));
  const [durations, setDurations] = useState((page?.rules.durations ?? [30]).join(", "));
  const set = (patch: Partial<BookingRules>) => setRules((r) => ({ ...r, ...patch }));
  const own = `rave:${calendarId}`;
  const parsedDurations = useMemo(
    () =>
      durations
        .split(/[,\s]+/)
        .map((d) => Number(d))
        .filter((d) => Number.isInteger(d) && d >= 5 && d <= 720),
    [durations],
  );
  const service = mode === "free" ? serviceOf(rules.questions) : null;
  const questions = rules.questions.map((q) => ({ ...q, label: q.label.trim(), options: q.options.map((o) => o.trim()), lengths: mode === "free" ? q.lengths : [] }));
  const consent = rules.consent ? { text: rules.consent.text.trim(), url: rules.consent.url.trim() } : null;
  // Booking at once is a choice only where people with the link book.
  const anonymous = audience === "both" || audience === "public";
  const atOnce = anonymous && rules.book_at_once;
  // Guests are mailed only once someone vouched for the booking: its booker
  // by the mailed link, or the owner by approving it (the server refuses
  // guests on a page that books at once without approval).
  const guestsLocked = atOnce && !rules.approval;
  const maxGuests = guestsLocked ? 0 : rules.max_guests;
  const valid =
    title.trim() !== "" &&
    spansValid(rules.weekly, mode) &&
    (mode === "slots" || service !== null || parsedDurations.length > 0) &&
    questionsValid(questions, mode === "free", maxGuests, consent);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!valid) return;
    const input: PageInput = {
      calendar_id: calendarId,
      mode,
      title: title.trim(),
      description,
      enabled,
      audience,
      allowed: audience === "listed" ? allowed.split(/[,\s]+/).map((a) => a.trim()).filter(Boolean) : [],
      rules: {
        ...rules,
        durations: mode === "free" && parsedDurations.length > 0 ? parsedDurations.slice(0, 6) : rules.durations,
        questions,
        consent,
        book_at_once: atOnce,
        max_guests: maxGuests,
        busy_calendars: rules.busy_calendars.filter((k) => k !== own),
        team: mode === "free" ? rules.team : "none",
      },
    };
    save.mutate(
      { id: page?.id ?? null, input },
      { onSuccess: (saved) => onDone(saved), onError: (err: Error) => toast.error(t("saveFailed", { error: errorMessage(err) })) },
    );
  };

  const num = (label: string, value: number | null, onChange: (v: number | null) => void, opts: { min?: number; max?: number; optional?: boolean; testId?: string } = {}) => (
    <label className="flex items-center justify-between gap-2 text-sm">
      <span>{label}</span>
      <Input
        type="number"
        min={opts.min ?? 0}
        max={opts.max}
        value={value ?? ""}
        placeholder={opts.optional ? t("noLimit") : undefined}
        onChange={(e) => onChange(numberOr(e.target.value, opts.optional ? null : (opts.min ?? 0)))}
        className="w-24"
        data-testid={opts.testId}
      />
    </label>
  );

  return (
    <form onSubmit={submit} className="space-y-4" data-testid="booking-page-form">
      <p className="text-xs text-muted-foreground">{mode === "free" ? t("modeFreeHint") : t("modeSlotsHint")}</p>
      <LocalLinkNote kind="calendar" />
      <label className="block space-y-1 text-sm">
        <span>{t("title")}</span>
        <Input required maxLength={100} value={title} onChange={(e) => setTitle(e.target.value)} placeholder={mode === "free" ? t("titlePlaceholderFree") : t("titlePlaceholderSlots")} />
      </label>
      <label className="block space-y-1 text-sm">
        <span>{t("description")}</span>
        <textarea className="min-h-16 w-full rounded-md border border-border bg-background px-3 py-2 text-sm" maxLength={2000} value={description} onChange={(e) => setDescription(e.target.value)} />
      </label>
      <label className="flex items-center justify-between gap-2 text-sm">
        <span>{t("enabled")}</span>
        <Switch checked={enabled} onChange={setEnabled} aria-label={t("enabled")} />
      </label>

      <fieldset className="space-y-1.5">
        <legend className="text-sm font-medium">{t("audience")}</legend>
        {(["both", "public", "server", "listed"] as const).map((a) => (
          <label key={a} className="flex items-start gap-2 text-sm">
            <input type="radio" name="audience" className="mt-0.5 size-4" checked={audience === a} onChange={() => setAudience(a)} />
            <span>{t(AUDIENCE_KEY[a])}</span>
          </label>
        ))}
        {audience === "listed" && (
          <Input value={allowed} onChange={(e) => setAllowed(e.target.value)} placeholder={t("allowedPlaceholder")} aria-label={t("allowed")} data-testid="booking-allowed" />
        )}
      </fieldset>

      {anonymous && (
        <fieldset className="space-y-1.5" data-testid="booking-confirm-choice">
          <legend className="text-sm font-medium">{t("confirm")}</legend>
          <label className="flex items-start gap-2 text-sm">
            <input type="radio" name="confirm" className="mt-0.5 size-4" checked={!rules.book_at_once} onChange={() => set({ book_at_once: false })} data-testid="booking-confirm-mail" />
            <span>{t("confirmMail")}</span>
          </label>
          <label className="flex items-start gap-2 text-sm">
            <input type="radio" name="confirm" className="mt-0.5 size-4" checked={rules.book_at_once} onChange={() => set({ book_at_once: true })} data-testid="booking-confirm-at-once" />
            <span>{t("confirmAtOnce")}</span>
          </label>
          <p className="text-xs text-muted-foreground">{t("confirmHint")}</p>
        </fieldset>
      )}

      {mode === "free" && (
        <fieldset className="space-y-1.5" data-testid="booking-team-choice">
          <legend className="text-sm font-medium">{t("team")}</legend>
          {(["none", "collective", "round_robin"] as const).map((v) => (
            <label key={v} className="flex items-start gap-2 text-sm">
              <input type="radio" name="team" className="mt-0.5 size-4" checked={rules.team === v} onChange={() => set({ team: v })} />
              <span>{t(TEAM_KEY[v])}</span>
            </label>
          ))}
          {rules.team !== "none" && (page ? <TeamHosts page={page} /> : <p className="text-xs text-muted-foreground">{t("teamSaveFirst")}</p>)}
        </fieldset>
      )}

      <fieldset className="space-y-2">
        <legend className="text-sm font-medium">{mode === "free" ? t("hours") : t("slots")}</legend>
        {mode === "free" ? <HoursEditor weekly={rules.weekly} onChange={(weekly) => set({ weekly })} /> : <SlotsEditor weekly={rules.weekly} onChange={(weekly) => set({ weekly })} />}
        <label className="flex items-center justify-between gap-2 text-sm">
          <span>{t("timeZone")}</span>
          <Input value={rules.time_zone} onChange={(e) => set({ time_zone: e.target.value.trim() })} className="w-48" />
        </label>
      </fieldset>

      <fieldset className="space-y-2">
        <legend className="text-sm font-medium">{t("rules")}</legend>
        {mode === "free" && (
          <>
            {service ? (
              <p className="text-xs text-muted-foreground" data-testid="booking-durations-service">
                {t("serviceSetsLengths")}
              </p>
            ) : (
              <>
                <label className="flex items-center justify-between gap-2 text-sm">
                  <span>{t("durations")}</span>
                  <Input value={durations} onChange={(e) => setDurations(e.target.value)} className="w-40" aria-describedby="booking-durations-hint" data-testid="booking-durations" />
                </label>
                <p id="booking-durations-hint" className="text-xs text-muted-foreground">
                  {t("durationsHint")}
                </p>
              </>
            )}
            {num(t("step"), rules.step, (v) => set({ step: v ?? 30 }), { min: 5, max: 240 })}
            {num(t("bufferBefore"), rules.buffer_before, (v) => set({ buffer_before: v ?? 0 }), { max: 240 })}
            {num(t("bufferAfter"), rules.buffer_after, (v) => set({ buffer_after: v ?? 0 }), { max: 240 })}
          </>
        )}
        {num(t("minNotice"), rules.min_notice, (v) => set({ min_notice: v ?? 0 }), { max: 86_400 })}
        {num(t("horizon"), rules.horizon_days, (v) => set({ horizon_days: v ?? 60 }), { min: 1, max: 366 })}
        {mode === "slots" && (
          <>
            {num(t("capacity"), rules.capacity, (v) => set({ capacity: v ?? 1 }), { min: 1, max: 100, testId: "booking-capacity" })}
            {num(t("maxPerWeek"), rules.max_per_week, (v) => set({ max_per_week: v }), { min: 1, max: 100, optional: true })}
            {num(t("maxPerMonth"), rules.max_per_month, (v) => set({ max_per_month: v }), { min: 1, max: 100, optional: true })}
            {num(t("maxOpen"), rules.max_open, (v) => set({ max_open: v }), { min: 1, max: 100, optional: true })}
          </>
        )}
        <label className="flex items-center justify-between gap-2 text-sm">
          <span>{t("approval")}</span>
          <Switch checked={rules.approval} onChange={(approval) => set({ approval })} aria-label={t("approval")} />
        </label>
      </fieldset>

      <BookingQuestionsEditor
        questions={rules.questions}
        onChange={(questions) => set({ questions })}
        free={mode === "free"}
        maxGuests={maxGuests}
        onMaxGuests={(max_guests) => set({ max_guests })}
        guestsLocked={guestsLocked}
        consent={rules.consent}
        onConsent={(consent) => set({ consent })}
      />

      <fieldset className="space-y-1.5">
        <legend className="text-sm font-medium">{t("busyCalendars")}</legend>
        <p className="text-xs text-muted-foreground">{mode === "free" ? t("busyCalendarsHintFree") : t("busyCalendarsHintSlots")}</p>
        <BusyCalendars value={rules.busy_calendars} onChange={(busy_calendars) => set({ busy_calendars })} own={own} />
      </fieldset>

      <div className="flex justify-end gap-2">
        <Button type="button" variant="ghost" onClick={() => onDone()}>
          {t("cancel")}
        </Button>
        <Button type="submit" disabled={!valid || save.isPending} data-testid="booking-page-save">
          {t("save")}
        </Button>
      </div>
    </form>
  );
}
