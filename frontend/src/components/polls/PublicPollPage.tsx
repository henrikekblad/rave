"use client";

import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type FormEvent } from "react";
import { AlertCircle, CalendarCheck, Check, Loader2, MailCheck, Minus, Star, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ApiRequestError, errorMessage } from "@/lib/apiErrors";
import { browserZone } from "@/lib/booking";
import { capitalizeFirst, formatCalendarDate, formatClock } from "@/lib/i18n/format";
import { getLocale, useTranslations } from "@/lib/i18n";
import { bestSoFar, dropPollFragment, myPollApi, pollIntentFromHash, pollSlugFromPath, publicPollApi, storeRef, storedRef } from "@/lib/poll";
import { publicCall as call, signedInAccount } from "@/lib/publicApi";
import { cn } from "@/lib/utils";
import type { PollAnswer, PollAnswers, PollView, Voted } from "@/types/poll";
import { useAutosave, type SaveState } from "./useAutosave";

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";
const noSubscribe = () => () => {};

function when(o: { start: string; end: string }): string {
  const a = new Date(o.start);
  const b = new Date(o.end);
  const sameDay = a.toDateString() === b.toDateString();
  const end = sameDay ? formatClock(b) : `${formatCalendarDate(b, "weekdayDayMonth")} ${formatClock(b)}`;
  return `${capitalizeFirst(formatCalendarDate(a, "weekdayDayMonthLong"))}, ${formatClock(a)}–${end}`;
}

/** If need be's yellow: apart from the theme's orange (the primary colour), readable in both themes. */
const MAYBE_TEXT = "text-yellow-700 dark:text-yellow-300";

/** One answer as a small mark (Yes, If need be, No), with its name for screen readers. */
export function AnswerMark({ answer, label }: { answer: PollAnswer | undefined; label: string }) {
  if (answer === "yes") return <Check className="mx-auto size-4 text-green-700 dark:text-green-400" aria-label={label} />;
  if (answer === "maybe") return <span className={cn("mx-auto block w-fit text-sm font-semibold", MAYBE_TEXT)} aria-label={label}>(✓)</span>;
  if (answer === "no") return <X className="mx-auto size-4 text-red-600 dark:text-red-400" aria-label={label} />;
  return <Minus className="mx-auto size-4 text-muted-foreground/50" aria-label={label} />;
}

/** The answer buttons' colours when chosen: green, yellow and red, each with text that reads on it. */
const CHOSEN: Record<PollAnswer, string> = {
  yes: "border-green-700 bg-green-700 text-white hover:bg-green-700 dark:border-green-600 dark:bg-green-600",
  maybe: "border-yellow-400 bg-yellow-300 text-yellow-950 hover:bg-yellow-300 dark:border-yellow-400 dark:bg-yellow-400",
  no: "border-red-600 bg-red-600 text-white hover:bg-red-600 dark:border-red-500 dark:bg-red-600",
};

/** Saving, saved, or what went wrong, beside the times. */
function SaveStatus({ state, onRetry }: { state: SaveState; onRetry: () => void }) {
  const t = useTranslations("polls.public");
  let inner = null;
  if (state.kind === "pending" || state.kind === "saving") {
    inner = (
      <span className="flex items-center gap-1 text-muted-foreground">
        <Loader2 className="size-3.5 animate-spin" aria-hidden />
        {t("saving")}
      </span>
    );
  } else if (state.kind === "saved") {
    inner = (
      <span className="flex items-center gap-1 text-green-700 dark:text-green-400">
        <Check className="size-3.5" aria-hidden />
        {t("savedShort")}
      </span>
    );
  } else if (state.kind === "retrying") {
    inner = <span className="text-muted-foreground">{t("retrying")}</span>;
  } else if (state.kind === "error") {
    inner = (
      <span className="flex flex-wrap items-center gap-1 text-destructive">
        <AlertCircle className="size-3.5" aria-hidden />
        {t("notSaved", { error: state.message })}
        <button type="button" className="underline" onClick={onRetry}>
          {t("retry")}
        </button>
      </span>
    );
  }
  return (
    <p role="status" aria-live="polite" className="min-h-5 text-xs" data-testid="poll-save-state" data-state={state.kind}>
      {inner}
    </p>
  );
}

/**
 * A meeting poll (`/p/<slug>`, #328): no account needed. The proposed times
 * in the visitor's own zone, with Yes / If need be / No per time, the
 * counts and (when the poll shows them) everyone's answers, and comments.
 * Each click saves (useAutosave). Someone new with the link gives a name
 * first (and may give an address for the invitation, confirmed by mail);
 * their browser keeps the reference that lets them change their answers.
 * The fragment carries a personal link (`#k=`) or an address confirmation
 * (`#c=`). A signed-in user of this Rave answers as themselves, sees which
 * times they are busy at, and may hold their Yes times as tentative.
 */
export function PublicPollPage() {
  const t = useTranslations("polls.public");
  const ta = useTranslations("polls.answers");
  const slug = useSyncExternalStore(noSubscribe, () => pollSlugFromPath(window.location.pathname), () => undefined);
  // Read once: the fragment is taken off the address bar once used, and the
  // page goes on as it was opened.
  const [intent] = useState(() => (typeof window === "undefined" ? null : pollIntentFromHash(window.location.hash)));
  const [account, setAccount] = useState<string | null | undefined>(undefined);
  const [poll, setPoll] = useState<PollView | null>(null);
  const [asUser, setAsUser] = useState(false);
  const [ref, setRef] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirmed, setConfirmed] = useState<boolean | null>(null);
  const [draft, setDraft] = useState<PollAnswers>({});
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [hold, setHold] = useState(false);
  // Someone new with the link has given their name (their first answer then creates them).
  const [named, setNamed] = useState(false);
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [comment, setComment] = useState("");
  // What the next save sends: the latest of each, also between renders.
  const latest = useRef({ draft, name, email, hold, ref, asUser, account, slug });
  useLayoutEffect(() => {
    latest.current = { ...latest.current, draft, name, email, hold, asUser, account, slug };
  });

  useEffect(() => {
    void signedInAccount().then(setAccount);
  }, []);

  const show = (p: PollView) => {
    setPoll(p);
    setError(null);
    setDraft(p.me?.answers ?? {});
    setName(p.me?.name ?? "");
    setHold(p.me?.hold ?? false);
  };

  const keepRef = (r: string | null) => {
    latest.current.ref = r;
    setRef(r);
  };

  // An address confirmation link.
  useEffect(() => {
    if (!slug || intent?.kind !== "confirm") return;
    call("POST", publicPollApi(slug, "verify"), { ref: intent.ref })
      .then(
        () => setConfirmed(true),
        () => setConfirmed(false),
      )
      .finally(dropPollFragment);
  }, [slug, intent]);

  // The poll: as the signed-in user, with a personal link or the kept
  // reference, or as someone who has not answered yet.
  useEffect(() => {
    if (!slug || account === undefined) return;
    let gone = false;
    const personal = intent?.kind === "personal" ? intent.ref : null;
    // Kept in this browser, the link leaves the address bar (in a private
    // window, where nothing is kept, it stays, so a reload still answers).
    if (personal && storeRef(slug, personal)) dropPollFragment();
    const load = async (): Promise<{ view: PollView; user: boolean; ref: string | null }> => {
      if (account) {
        try {
          return { view: await call<PollView>("GET", myPollApi(slug), undefined, account), user: true, ref: null };
        } catch (e) {
          if (!(e instanceof ApiRequestError) || e.status !== 401) throw e;
        }
      }
      const kept = personal ?? storedRef(slug);
      if (kept) {
        try {
          return { view: await call<PollView>("POST", publicPollApi(slug, "me"), { ref: kept }), user: false, ref: kept };
        } catch (e) {
          if (!(e instanceof ApiRequestError) || e.code !== "POLL_BAD_TOKEN") throw e;
          storeRef(slug, null);
          if (personal) throw e;
        }
      }
      return { view: await call<PollView>("GET", publicPollApi(slug)), user: false, ref: null };
    };
    load()
      .then((r) => {
        if (gone) return;
        setAsUser(r.user);
        latest.current.asUser = r.user;
        keepRef(r.ref);
        show(r.view);
      })
      .catch((e) => {
        if (gone) return;
        const code = e instanceof ApiRequestError ? e.code : undefined;
        setError(code === "POLL_NOT_FOUND" ? t("notAvailable") : code === "POLL_BAD_TOKEN" ? t("badLink") : code === "POLL_NOT_INVITED" ? t("notInvited") : errorMessage(e));
      });
    return () => {
      gone = true;
    };
  }, [slug, account, intent, t]);

  // The whole answer set each time (the server's vote takes them all).
  const saver = useAutosave(async (changed, leaving) => {
    const { draft: answersNow, name: nameNow, email: emailNow, hold: holdNow, ref: refNow, asUser: user, account: acc, slug: s } = latest.current;
    if (!s) return;
    const answers = Object.entries(answersNow).map(([option, answer]) => ({ option: Number(option), answer }));
    // Sent as the page goes: a keepalive request, which the browser finishes after the tab is closed.
    const keep = { keepalive: leaving };
    const r = user
      ? await call<Voted>("POST", myPollApi(s, "vote"), { name: nameNow, answers, hold: holdNow, language: getLocale() }, acc, keep)
      : await call<Voted>("POST", publicPollApi(s, "vote"), { ref: refNow ?? undefined, name: nameNow, email: emailNow, answers, language: getLocale() }, undefined, keep);
    if (r.ref) {
      storeRef(s, r.ref);
      keepRef(r.ref);
    }
    // The address goes once (its confirmation mail has gone, or it was already known).
    if (latest.current.email === emailNow) setEmail("");
    setPoll(r.poll);
    // A click made while this was on its way stays as clicked.
    if (!changed()) {
      setDraft(r.poll.me?.answers ?? {});
      setHold(r.poll.me?.hold ?? false);
    }
  });

  const answer = (option: number, a: PollAnswer) => {
    setDraft((d) => ({ ...d, [String(option)]: a }));
    saver.schedule();
  };

  // The name (and address) form: first for someone new, or "Change" later.
  const submitDetails = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    setEditing(false);
    if (!poll?.me) {
      setNamed(true);
      // Answers clicked before naming (none: the buttons wait) would go now.
      if (Object.keys(draft).length > 0) saver.schedule();
    } else {
      saver.schedule();
    }
  };

  const sendComment = async (e: FormEvent) => {
    e.preventDefault();
    if (!slug || !comment.trim()) return;
    setBusy(true);
    setFormError(null);
    try {
      const p = asUser
        ? await call<PollView>("POST", myPollApi(slug, "comments"), { body: comment }, account)
        : await call<PollView>("POST", publicPollApi(slug, "comments"), { ref, body: comment });
      setComment("");
      setPoll(p);
    } catch (err) {
      setFormError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const answerLabel = (a: PollAnswer | undefined) => (a === "yes" ? ta("yes") : a === "maybe" ? ta("maybe") : a === "no" ? ta("no") : ta("none"));
  const best = poll && poll.status === "open" ? bestSoFar(poll.options, poll.answered) : [];

  let body;
  if (slug === null || (error && !poll)) {
    body = (
      <p className="text-center text-sm text-muted-foreground" data-testid="poll-not-available">
        {error ?? t("notAvailable")}
      </p>
    );
  } else if (!poll) {
    body = (
      <div className="flex justify-center p-6">
        <Loader2 className="size-5 animate-spin text-muted-foreground" aria-label={t("loading")} />
      </div>
    );
  } else {
    const chosen = poll.options.find((o) => o.id === poll.chosen);
    const newcomer = !poll.me && !asUser;
    // Someone new with the link answers once they have given a name.
    const waiting = newcomer && !named;
    const askName = waiting || editing;
    const mayGiveEmail = !poll.me?.invited && !poll.me?.email;
    body = (
      <div className="space-y-5">
        <header className="space-y-1">
          <h1 className="text-xl font-semibold" data-testid="poll-title">
            {poll.title}
          </h1>
          <p className="text-sm text-muted-foreground">{t("by", { name: poll.organizer })}</p>
          {poll.location && <p className="text-sm">{t("location", { location: poll.location })}</p>}
          {poll.description && <p className="whitespace-pre-line text-sm">{poll.description}</p>}
          {poll.deadline && poll.status === "open" && (
            <p className="text-sm text-muted-foreground">{t("deadline", { when: `${capitalizeFirst(formatCalendarDate(new Date(poll.deadline * 1000), "weekdayDayMonthLong"))} ${formatClock(new Date(poll.deadline * 1000))}` })}</p>
          )}
        </header>

        {confirmed !== null && (
          <p role="status" className="flex gap-2 rounded-md border border-border bg-muted/40 p-3 text-sm" data-testid="poll-confirmed">
            <MailCheck className="size-5 shrink-0 text-primary" aria-hidden />
            {confirmed ? t("addressConfirmed") : t("badLink")}
          </p>
        )}
        {chosen && (
          <p role="status" className="flex gap-2 rounded-md border border-border bg-muted/40 p-3 text-sm" data-testid="poll-decided">
            <CalendarCheck className="size-5 shrink-0 text-primary" aria-hidden />
            {t("decided", { when: when(chosen) })}
          </p>
        )}
        {poll.status === "closed" && <p className="rounded-md bg-muted/50 p-3 text-sm">{t("closed")}</p>}
        {!poll.may_vote && poll.status === "open" && !poll.public && !poll.me && (
          <p className="rounded-md bg-muted/50 p-3 text-sm">
            {t("signInRequired")}{" "}
            <a className="underline" href={`${BASE}/`}>
              {t("signIn")}
            </a>
          </p>
        )}

        {poll.may_vote && !asUser && (newcomer || poll.me) && (
          <section className="space-y-2" aria-label={t("you")} data-testid="poll-you">
            {askName ? (
              <form onSubmit={submitDetails} className="space-y-3 rounded-md border border-border p-3" data-testid="poll-details">
                {newcomer && !named && <p className="text-sm font-medium">{t("nameFirst")}</p>}
                <label className="block space-y-1 text-sm">
                  <span>{t("name")}</span>
                  <Input required autoComplete="name" maxLength={100} value={name} onChange={(e) => setName(e.target.value)} data-testid="poll-name" />
                </label>
                {mayGiveEmail && (
                  <label className="block space-y-1 text-sm">
                    <span>{t("email")}</span>
                    <Input type="email" autoComplete="email" maxLength={254} value={email} onChange={(e) => setEmail(e.target.value)} data-testid="poll-email" />
                    <span className="block text-xs text-muted-foreground">{poll.me?.email_pending ? t("emailPending") : t("emailHint")}</span>
                  </label>
                )}
                {newcomer && <p className="text-xs text-muted-foreground">{t("editHint")}</p>}
                <div className="flex flex-wrap gap-2">
                  <Button type="submit" size="sm" disabled={!name.trim()} data-testid="poll-continue">
                    {newcomer && !named ? t("continue") : t("saveDetails")}
                  </Button>
                  {editing && (
                    <Button type="button" size="sm" variant="ghost" onClick={() => {
                        setEditing(false);
                        setName(poll.me?.name ?? name);
                      }}>
                      {t("cancel")}
                    </Button>
                  )}
                </div>
              </form>
            ) : (
              <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
                <span data-testid="poll-answering-as">{t("answeringAs", { name: poll.me?.name ?? name })}</span>
                <Button type="button" size="sm" variant="ghost" className="h-7 px-2" onClick={() => setEditing(true)} data-testid="poll-change-details">
                  {t("change")}
                </Button>
                {poll.me?.email_pending && <span className="basis-full text-xs text-muted-foreground">{t("emailPending")}</span>}
              </div>
            )}
          </section>
        )}

        <section className="space-y-3" aria-label={poll.may_vote ? t("chooseTimes") : t("times")}>
          <div className="flex flex-wrap items-start justify-between gap-x-3 gap-y-1">
            <div>
              <h2 className="text-sm font-medium">{poll.may_vote ? t("chooseTimes") : t("times")}</h2>
              <p className="text-xs text-muted-foreground">{t("zoneNote", { zone: browserZone() })}</p>
            </div>
            {poll.may_vote && <SaveStatus state={saver.state} onRetry={saver.retry} />}
          </div>
          {poll.may_vote && <p className="text-xs text-muted-foreground">{waiting ? t("nameBeforeAnswers") : t("answerHint")}</p>}
          <ul className="divide-y divide-border rounded-md border border-border" data-testid="poll-options">
            {poll.options.map((o) => {
              const mine = draft[String(o.id)];
              const isBest = best.includes(o.id);
              return (
                <li key={o.id} className={cn("flex flex-wrap items-center gap-2 p-2 text-sm", o.id === poll.chosen && "bg-primary/10")} data-testid="poll-option">
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                      <span className="tabular-nums">{when(o)}</span>
                      {isBest && (
                        <span className="inline-flex items-center gap-1 rounded-full bg-green-700/10 px-2 py-0.5 text-xs font-medium text-green-700 dark:bg-green-400/15 dark:text-green-400" data-testid="poll-best">
                          <Star className="size-3" aria-hidden />
                          {t("bestSoFar")}
                        </span>
                      )}
                    </p>
                    <p className="flex flex-wrap items-center gap-x-2.5 text-xs text-muted-foreground tabular-nums" data-testid="poll-counts">
                      <span className="sr-only">{t("counts", { yes: o.yes, maybe: o.maybe, no: o.no })}</span>
                      <span aria-hidden className="inline-flex items-center gap-0.5">
                        <Check className="size-3 text-green-700 dark:text-green-400" />
                        {o.yes}
                      </span>
                      <span aria-hidden className="inline-flex items-center gap-0.5">
                        <span className={cn("font-semibold", MAYBE_TEXT)}>(✓)</span>
                        {o.maybe}
                      </span>
                      <span aria-hidden className="inline-flex items-center gap-0.5">
                        <X className="size-3 text-red-600 dark:text-red-400" />
                        {o.no}
                      </span>
                      {poll.busy.includes(o.id) && <span className="text-amber-700 dark:text-amber-400">{t("youAreBusy")}</span>}
                    </p>
                  </div>
                  {poll.may_vote && (
                    <div role="radiogroup" aria-label={when(o)} className="flex gap-1">
                      {(["yes", "maybe", "no"] as const).map((a) => (
                        <button
                          key={a}
                          type="button"
                          role="radio"
                          aria-checked={mine === a}
                          disabled={waiting}
                          onClick={() => answer(o.id, a)}
                          data-testid={`poll-answer-${a}`}
                          className={cn(
                            "min-h-9 rounded-md border border-border px-2 text-xs hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50",
                            mine === a && cn("font-medium", CHOSEN[a]),
                          )}
                        >
                          {answerLabel(a)}
                        </button>
                      ))}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>

          {poll.may_vote && asUser && (
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={hold}
                onChange={(e) => {
                  setHold(e.target.checked);
                  saver.schedule();
                }}
                data-testid="poll-hold"
              />
              {t("hold")}
            </label>
          )}
        </section>

        {poll.show_votes && poll.participants.length > 0 && (
          <section className="space-y-2" aria-label={t("everyone")}>
            <h2 className="text-sm font-medium">{t("everyone")}</h2>
            <div className="overflow-x-auto rounded-md border border-border">
              <table className="w-full text-sm" data-testid="poll-grid">
                <thead>
                  <tr className="border-b border-border">
                    <th className="p-2 text-left font-medium">{t("participant")}</th>
                    {poll.options.map((o) => (
                      <th key={o.id} className={cn("p-2 text-center text-xs font-normal text-muted-foreground", best.includes(o.id) && "font-medium text-foreground")}>
                        {formatCalendarDate(new Date(o.start), "weekdayDayMonth")}
                        <br />
                        {formatClock(new Date(o.start))}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {poll.participants.map((p) => (
                    <tr key={p.id} className="border-b border-border last:border-0">
                      <td className="max-w-40 truncate p-2">{p.name}</td>
                      {poll.options.map((o) => (
                        <td key={o.id} className="p-2 text-center">
                          <AnswerMark answer={p.answers[String(o.id)]} label={answerLabel(p.answers[String(o.id)])} />
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
                <tfoot>
                  <tr className="border-t border-border bg-muted/40" data-testid="poll-totals">
                    <th scope="row" className="p-2 text-left font-medium">
                      {t("total")}
                    </th>
                    {poll.options.map((o) => (
                      <td key={o.id} className="p-2 text-center text-xs tabular-nums" aria-label={t("counts", { yes: o.yes, maybe: o.maybe, no: o.no })}>
                        <span className="inline-flex items-center gap-0.5 font-medium">
                          <Check className="size-3 text-green-700 dark:text-green-400" aria-hidden />
                          {o.yes}
                        </span>
                        {o.maybe > 0 && <span className={cn("ml-1", MAYBE_TEXT)}>+{o.maybe}</span>}
                      </td>
                    ))}
                  </tr>
                </tfoot>
              </table>
            </div>
          </section>
        )}

        {(poll.comments.length > 0 || poll.me || asUser) && (
          <section className="space-y-2" aria-label={t("comments")}>
            <h2 className="text-sm font-medium">{t("comments")}</h2>
            {poll.comments.length > 0 && (
              <ul className="space-y-2" data-testid="poll-comments">
                {poll.comments.map((c) => (
                  <li key={c.id} className="rounded-md bg-muted/40 p-2 text-sm">
                    <p className="text-xs text-muted-foreground">
                      <span className="font-medium text-foreground">{c.name}</span>
                      {c.organizer && ` · ${t("organizer")}`} · {formatCalendarDate(new Date(c.at * 1000), "weekdayDayMonth")} {formatClock(new Date(c.at * 1000))}
                    </p>
                    <p className="whitespace-pre-line break-words">{c.body}</p>
                  </li>
                ))}
              </ul>
            )}
            {formError && (
              <p role="alert" className="text-sm text-destructive">
                {formError}
              </p>
            )}
            {poll.me ? (
              <form onSubmit={sendComment} className="space-y-2">
                <textarea
                  className="min-h-16 w-full rounded-md border border-border bg-background px-3 py-2 text-sm"
                  maxLength={1000}
                  value={comment}
                  aria-label={t("commentLabel")}
                  placeholder={t("commentLabel")}
                  onChange={(e) => setComment(e.target.value)}
                />
                <Button type="submit" size="sm" variant="outline" disabled={busy || !comment.trim()}>
                  {t("comment")}
                </Button>
              </form>
            ) : (
              <p className="text-xs text-muted-foreground">{t("commentAfterAnswer")}</p>
            )}
          </section>
        )}
      </div>
    );
  }

  return (
    <main className="mx-auto flex min-h-dvh w-full max-w-3xl flex-col gap-6 p-4 sm:justify-center sm:p-6">
      <div className="rounded-lg border border-border bg-card p-4 shadow-sm sm:p-6">{body}</div>
      <p className="text-center text-xs text-muted-foreground">{t("footer")}</p>
    </main>
  );
}
