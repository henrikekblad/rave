"use client";

import { useEffect, useMemo, useState, useSyncExternalStore, type FormEvent } from "react";
import { CalendarCheck, ChevronLeft, ChevronRight, Loader2, MailCheck } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ApiRequestError, errorMessage, type ApiErrorBody } from "@/lib/apiErrors";
import { addDays, browserZone, intentFromHash, publicBookingApi, slotsByDay, slugFromPath, type PageIntent } from "@/lib/booking";
import { capitalizeFirst, formatCalendarDate, formatClock } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { Booked, BookingView, PublicPageView, Slot } from "@/types/booking";

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";
const DAYS = 7;
const noSubscribe = () => () => {};

/** A JSON request of the page: `account` makes it the signed-in user's (the app's session). */
async function call<T>(method: string, url: string, body?: unknown, account?: string | null): Promise<T> {
  const res = await fetch(url, {
    method,
    credentials: "same-origin",
    cache: "no-store",
    headers: {
      ...(body !== undefined ? { "Content-Type": "application/json" } : {}),
      ...(method !== "GET" ? { "X-Requested-With": "XMLHttpRequest" } : {}),
      ...(account ? { "X-Active-Account": account } : {}),
    },
    ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
  });
  if (!res.ok) {
    const b = (await res.json().catch(() => ({}))) as { error?: ApiErrorBody };
    throw new ApiRequestError(b.error ?? {}, res.status);
  }
  return (await res.json()) as T;
}

/** The signed-in account of this browser on this Rave, if any (its id for `X-Active-Account`). */
async function signedInAccount(): Promise<string | null> {
  try {
    const res = await fetch(`${BASE}/api/auth/accounts`, { credentials: "same-origin", cache: "no-store" });
    if (!res.ok) return null;
    const data = (await res.json()) as { accounts?: { id: string; external?: boolean }[] };
    return data.accounts?.find((a) => !a.external)?.id ?? null;
  } catch {
    return null;
  }
}

function when(s: { start: string; end: string }): string {
  const a = new Date(s.start);
  const b = new Date(s.end);
  return `${capitalizeFirst(formatCalendarDate(a, "full"))}, ${formatClock(a)}–${formatClock(b)}`;
}

/**
 * A booking page (`/b/<slug>`, #263): no session needed. The page's free
 * slots by day in the visitor's own zone, a week at a time; picking one
 * opens the form (name and address for someone with the link, who then
 * confirms by mail; a signed-in user of this server books at once). The
 * fragment carries the mailed links: `#v=` confirms, `#m=` shows the
 * booking with Cancel and Move, `#move=` moves one of My bookings.
 */
export function PublicBookingPage() {
  const t = useTranslations("booking.public");
  const ts = useTranslations("booking.status");
  const slug = useSyncExternalStore(noSubscribe, () => slugFromPath(window.location.pathname), () => undefined);
  const intent = useSyncExternalStore(noSubscribe, () => window.location.hash, () => "");
  const parsed: PageIntent = useMemo(() => intentFromHash(intent), [intent]);
  const [account, setAccount] = useState<string | null | undefined>(undefined);
  const [page, setPage] = useState<PublicPageView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [offset, setOffset] = useState(0);
  const [duration, setDuration] = useState<number | null>(null);
  const [chosen, setChosen] = useState<Slot | null>(null);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [done, setDone] = useState<Booked | null>(null);
  const [managed, setManaged] = useState<BookingView | null>(null);
  const [reload, setReload] = useState(0);

  useEffect(() => {
    void signedInAccount().then(setAccount);
  }, []);

  // The page and its slots for the week shown.
  useEffect(() => {
    if (!slug || account === undefined) return;
    const from = addDays(new Date(), offset * DAYS);
    const to = addDays(from, DAYS);
    const q = { from: (offset === 0 ? new Date() : from).toISOString(), to: to.toISOString(), duration };
    let gone = false;
    const load = async () => {
      if (account) {
        try {
          const qs = new URLSearchParams(Object.entries(q).filter(([, v]) => v !== null) as [string, string][]).toString();
          return await call<PublicPageView>("GET", `${BASE}/api/my-bookings/pages/${slug}?${qs}`, undefined, account);
        } catch (e) {
          if (!(e instanceof ApiRequestError) || e.status !== 401) throw e;
        }
      }
      return call<PublicPageView>("GET", publicBookingApi(slug, "", q));
    };
    load()
      .then((p) => !gone && (setPage(p), setError(null)))
      .catch((e) => !gone && setError(e instanceof ApiRequestError && e.code === "BOOKING_NOT_FOUND" ? t("notAvailable") : errorMessage(e)));
    return () => {
      gone = true;
    };
  }, [slug, account, offset, duration, reload, t]);

  // A mailed link: confirm the address, or show the booking it manages.
  useEffect(() => {
    if (!slug || !parsed || parsed.kind === "move") return;
    const rest = parsed.kind === "verify" ? "verify" : "manage";
    call<Booked | BookingView>("POST", publicBookingApi(slug, rest), { ref: parsed.ref })
      .then((r) => ("booking" in r ? (setDone(r), setManaged(r.booking)) : setManaged(r)))
      .catch((e) => setError(e instanceof ApiRequestError && e.code === "BOOKING_BAD_TOKEN" ? t("badLink") : errorMessage(e)));
  }, [slug, parsed, t]);

  const moving: { id: string } | null = parsed?.kind === "move" ? { id: parsed.id } : managed && managed.open && parsed?.kind === "manage" ? { id: managed.id } : null;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!slug || !chosen || !page) return;
    setBusy(true);
    setFormError(null);
    try {
      const body = { start: chosen.start, duration: page.mode === "free" ? page.duration : undefined, name, email, note, time_zone: browserZone() };
      let r: Booked;
      if (moving && parsed?.kind === "move") {
        const b = await call<BookingView>("POST", `${BASE}/api/my-bookings/${moving.id}/move`, { start: chosen.start, duration: body.duration }, account);
        r = { status: b.status, booking: b };
      } else if (moving && parsed?.kind === "manage") {
        const b = await call<BookingView>("POST", publicBookingApi(slug, "move"), { ref: parsed.ref, start: chosen.start, duration: body.duration });
        r = { status: b.status, booking: b };
        setManaged(b);
      } else if (page.may_book && account && page.signed_in) {
        r = await call<Booked>("POST", `${BASE}/api/my-bookings/pages/${slug}`, { start: body.start, duration: body.duration, note }, account);
      } else {
        r = await call<Booked>("POST", publicBookingApi(slug, "book"), body);
      }
      setDone(r);
      setChosen(null);
      setReload((n) => n + 1);
    } catch (err) {
      setFormError(errorMessage(err));
      if (err instanceof ApiRequestError && err.code === "BOOKING_SLOT_TAKEN") {
        setChosen(null);
        setReload((n) => n + 1);
      }
    } finally {
      setBusy(false);
    }
  };

  const cancel = async (b: BookingView) => {
    if (!slug) return;
    setBusy(true);
    try {
      const r =
        parsed?.kind === "manage"
          ? await call<BookingView>("POST", publicBookingApi(slug, "cancel"), { ref: parsed.ref })
          : await call<BookingView>("DELETE", `${BASE}/api/my-bookings/${b.id}`, undefined, account);
      setManaged(r);
      setReload((n) => n + 1);
    } catch (err) {
      setFormError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const zone = browserZone();
  const anonymousForm = !(account && page?.signed_in && page.may_book);
  const days = page ? slotsByDay(page.slots) : [];
  // The week shown reaches past the last bookable day: no later weeks.
  const atEnd = !page || new Date(page.to).getTime() >= new Date(page.until).getTime();

  let body;
  if (slug === null || (error && !page && !managed)) {
    body = (
      <p className="text-center text-sm text-muted-foreground" data-testid="booking-not-available">
        {error ?? t("notAvailable")}
      </p>
    );
  } else if (!page && !managed) {
    body = (
      <div className="flex justify-center p-6">
        <Loader2 className="size-5 animate-spin text-muted-foreground" aria-label={t("loading")} />
      </div>
    );
  } else {
    body = (
      <div className="space-y-5">
        {page && (
          <header className="space-y-1">
            <h1 className="text-xl font-semibold" data-testid="booking-title">
              {page.title}
            </h1>
            {page.owner_name && <p className="text-sm text-muted-foreground">{t("with", { name: page.owner_name })}</p>}
            {page.team === "collective" && <p className="text-sm text-muted-foreground">{t("teamCollective")}</p>}
            {page.team === "round_robin" && <p className="text-sm text-muted-foreground">{t("teamRoundRobin")}</p>}
            {page.description && <p className="whitespace-pre-line text-sm">{page.description}</p>}
          </header>
        )}

        {done && (
          <div role="status" className="flex gap-3 rounded-md border border-border bg-muted/40 p-3 text-sm" data-testid="booking-done">
            {done.status === "unverified" ? <MailCheck className="size-5 shrink-0 text-primary" aria-hidden /> : <CalendarCheck className="size-5 shrink-0 text-primary" aria-hidden />}
            <div>
              <p className="font-medium">{done.status === "unverified" ? t("checkMail") : done.status === "pending" ? t("requested") : t("booked")}</p>
              <p className="text-muted-foreground">{when(done.booking)}</p>
              {done.status === "unverified" && <p className="text-muted-foreground">{t("checkMailHint", { email: done.booking.email })}</p>}
            </div>
          </div>
        )}

        {managed && parsed?.kind === "manage" && (
          <section className="space-y-2 rounded-md border border-border p-3" data-testid="booking-managed">
            <p className="text-sm font-medium">{t("yourBooking")}</p>
            <p className="text-sm">{when(managed)}</p>
            <p className="text-xs text-muted-foreground">{ts(managed.status)}</p>
            {managed.open && (
              <div className="flex flex-wrap gap-2">
                <Button variant="outline" size="sm" disabled={busy} onClick={() => void cancel(managed)} data-testid="booking-cancel">
                  {t("cancelBooking")}
                </Button>
                <span className="self-center text-xs text-muted-foreground">{t("moveHint")}</span>
              </div>
            )}
          </section>
        )}

        {page && page.sign_in_required && (
          <p className="rounded-md bg-muted/50 p-3 text-sm" data-testid="booking-sign-in">
            {t("signInRequired")}{" "}
            <a className="underline" href={`${BASE}/`}>
              {t("signIn")}
            </a>
          </p>
        )}
        {page && page.signed_in && !page.may_book && !page.anonymous && <p className="rounded-md bg-muted/50 p-3 text-sm">{t("notAllowed")}</p>}

        {page && (page.may_book || page.anonymous) && (!managed || moving) && (
          <section className="space-y-3" aria-label={t("chooseTime")}>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-sm font-medium">{moving ? t("chooseNewTime") : t("chooseTime")}</h2>
              {page.mode === "free" && page.durations.length > 1 && (
                <div role="radiogroup" aria-label={t("duration")} className="flex gap-1">
                  {page.durations.map((d) => (
                    <button
                      key={d}
                      type="button"
                      role="radio"
                      aria-checked={page.duration === d}
                      onClick={() => setDuration(d)}
                      className={cn("rounded-md border border-border px-2 py-1 text-xs", page.duration === d && "border-primary bg-primary text-primary-foreground")}
                    >
                      {t("minutes", { n: d })}
                    </button>
                  ))}
                </div>
              )}
            </div>
            <div className="flex items-center justify-between gap-2">
              <Button variant="ghost" size="sm" disabled={offset === 0} onClick={() => setOffset((o) => o - 1)} aria-label={t("earlier")}>
                <ChevronLeft className="size-4" />
              </Button>
              <span className="text-xs text-muted-foreground">{t("zoneNote", { zone })}</span>
              <Button variant="ghost" size="sm" disabled={atEnd} onClick={() => setOffset((o) => o + 1)} aria-label={t("later")}>
                <ChevronRight className="size-4" />
              </Button>
            </div>
            {days.length === 0 ? (
              <p className="text-sm text-muted-foreground" data-testid="booking-no-slots">
                {t("noSlots")}
              </p>
            ) : (
              <ul className="space-y-3" data-testid="booking-days">
                {days.map((d) => (
                  <li key={d.day}>
                    <h3 className="mb-1.5 text-xs font-medium text-muted-foreground">{capitalizeFirst(formatCalendarDate(new Date(d.slots[0].start), "weekdayDayMonthLong"))}</h3>
                    <div className="flex flex-wrap gap-1.5">
                      {d.slots.map((s) => (
                        <button
                          key={s.start}
                          type="button"
                          disabled={s.left === 0}
                          aria-pressed={chosen?.start === s.start}
                          onClick={() => setChosen(s)}
                          data-testid="booking-slot"
                          className={cn(
                            "min-h-10 rounded-md border border-border px-3 text-sm tabular-nums hover:bg-accent disabled:cursor-not-allowed disabled:opacity-40",
                            chosen?.start === s.start && "border-primary bg-primary text-primary-foreground hover:bg-primary",
                          )}
                        >
                          {formatClock(new Date(s.start))}
                          {page.mode === "slots" && <span className="ml-1 text-xs opacity-80">{s.left === 0 ? t("full") : `–${formatClock(new Date(s.end))}`}</span>}
                        </button>
                      ))}
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}

        {chosen && page && (
          <form onSubmit={submit} className="space-y-3 rounded-md border border-border p-3" data-testid="booking-form">
            <p className="text-sm font-medium">{when(chosen)}</p>
            {!moving && anonymousForm && (
              <>
                <label className="block space-y-1 text-sm">
                  <span>{t("name")}</span>
                  <Input required autoComplete="name" maxLength={100} value={name} onChange={(e) => setName(e.target.value)} />
                </label>
                <label className="block space-y-1 text-sm">
                  <span>{t("email")}</span>
                  <Input required type="email" autoComplete="email" maxLength={254} value={email} onChange={(e) => setEmail(e.target.value)} />
                </label>
              </>
            )}
            {!moving && (
              <label className="block space-y-1 text-sm">
                <span>{t("note")}</span>
                <textarea className="min-h-16 w-full rounded-md border border-border bg-background px-3 py-2 text-sm" maxLength={1000} value={note} onChange={(e) => setNote(e.target.value)} />
              </label>
            )}
            {!moving && anonymousForm && <p className="text-xs text-muted-foreground">{t("mailNotice")}</p>}
            {page.approval && !moving && <p className="text-xs text-muted-foreground">{t("approvalNotice")}</p>}
            {formError && (
              <p role="alert" className="text-sm text-destructive">
                {formError}
              </p>
            )}
            <div className="flex gap-2">
              <Button type="submit" disabled={busy} data-testid="booking-submit">
                {busy && <Loader2 className="size-4 animate-spin" />}
                {moving ? t("move") : t("book")}
              </Button>
              <Button type="button" variant="ghost" onClick={() => setChosen(null)}>
                {t("back")}
              </Button>
            </div>
          </form>
        )}
        {!chosen && formError && (
          <p role="alert" className="text-sm text-destructive">
            {formError}
          </p>
        )}

        {page && page.mine.length > 0 && !moving && (
          <section className="space-y-2" data-testid="booking-mine">
            <h2 className="text-sm font-medium">{t("yourBookings")}</h2>
            <ul className="divide-y divide-border rounded-md border border-border">
              {page.mine.map((b) => (
                <li key={b.id} className="flex flex-wrap items-center justify-between gap-2 p-2 text-sm">
                  <span>
                    {when(b)} <span className="text-xs text-muted-foreground">· {ts(b.status)}</span>
                  </span>
                  <Button variant="ghost" size="sm" disabled={busy} onClick={() => void cancel(b)}>
                    {t("cancelBooking")}
                  </Button>
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>
    );
  }

  return (
    <main className="mx-auto flex min-h-dvh w-full max-w-2xl flex-col gap-6 p-4 sm:justify-center sm:p-6">
      <div className="rounded-lg border border-border bg-card p-4 shadow-sm sm:p-6">{body}</div>
      <p className="text-center text-xs text-muted-foreground">{t("footer")}</p>
    </main>
  );
}
