"use client";

import { useEffect, useMemo, useState, useSyncExternalStore, type FormEvent } from "react";
import { CalendarCheck, Check, Loader2, MailCheck, Minus, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ApiRequestError, errorMessage } from "@/lib/apiErrors";
import { browserZone } from "@/lib/booking";
import { capitalizeFirst, formatCalendarDate, formatClock } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { bestOptions, myPollApi, pollIntentFromHash, pollSlugFromPath, publicPollApi, storeRef, storedRef } from "@/lib/poll";
import { publicCall as call, signedInAccount } from "@/lib/publicApi";
import { cn } from "@/lib/utils";
import type { PollAnswer, PollAnswers, PollView, Voted } from "@/types/poll";

const BASE = process.env.NEXT_PUBLIC_BASE_PATH || "";
const noSubscribe = () => () => {};

function when(o: { start: string; end: string }): string {
  const a = new Date(o.start);
  const b = new Date(o.end);
  const sameDay = a.toDateString() === b.toDateString();
  const end = sameDay ? formatClock(b) : `${formatCalendarDate(b, "weekdayDayMonth")} ${formatClock(b)}`;
  return `${capitalizeFirst(formatCalendarDate(a, "weekdayDayMonthLong"))}, ${formatClock(a)}–${end}`;
}

/** One answer as a small mark (Yes, If need be, No), with its name for screen readers. */
export function AnswerMark({ answer, label }: { answer: PollAnswer | undefined; label: string }) {
  if (answer === "yes") return <Check className="mx-auto size-4 text-green-600 dark:text-green-400" aria-label={label} />;
  if (answer === "maybe") return <span className="mx-auto block w-fit text-sm font-semibold text-amber-600 dark:text-amber-400" aria-label={label}>(✓)</span>;
  if (answer === "no") return <X className="mx-auto size-4 text-muted-foreground" aria-label={label} />;
  return <Minus className="mx-auto size-4 text-muted-foreground/50" aria-label={label} />;
}

/**
 * A meeting poll (`/p/<slug>`, #328): no account needed. The proposed times
 * in the visitor's own zone, with Yes / If need be / No per time, the
 * counts and (when the poll shows them) everyone's answers, and comments.
 * Someone new with the link gives a name (and may give an address for the
 * invitation, confirmed by mail); their browser keeps the reference that
 * lets them change their answers. The fragment carries a personal link
 * (`#k=`) or an address confirmation (`#c=`). A signed-in user of this
 * Rave answers as themselves, sees which times they are busy at, and may
 * hold their Yes times as tentative.
 */
export function PublicPollPage() {
  const t = useTranslations("polls.public");
  const ta = useTranslations("polls.answers");
  const slug = useSyncExternalStore(noSubscribe, () => pollSlugFromPath(window.location.pathname), () => undefined);
  const hash = useSyncExternalStore(noSubscribe, () => window.location.hash, () => "");
  const intent = useMemo(() => pollIntentFromHash(hash), [hash]);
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
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [comment, setComment] = useState("");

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

  // An address confirmation link.
  useEffect(() => {
    if (!slug || intent?.kind !== "confirm") return;
    call("POST", publicPollApi(slug, "verify"), { ref: intent.ref }).then(
      () => setConfirmed(true),
      () => setConfirmed(false),
    );
  }, [slug, intent]);

  // The poll: as the signed-in user, with a personal link or the kept
  // reference, or as someone who has not answered yet.
  useEffect(() => {
    if (!slug || account === undefined) return;
    let gone = false;
    const personal = intent?.kind === "personal" ? intent.ref : null;
    if (personal) storeRef(slug, personal);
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
        setRef(r.ref);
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

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!slug || !poll) return;
    setBusy(true);
    setFormError(null);
    setSaved(false);
    try {
      const answers = Object.entries(draft).map(([option, answer]) => ({ option: Number(option), answer }));
      const r = asUser
        ? await call<Voted>("POST", myPollApi(slug, "vote"), { name, answers, hold }, account)
        : await call<Voted>("POST", publicPollApi(slug, "vote"), { ref: ref ?? undefined, name, email, answers });
      if (r.ref) {
        storeRef(slug, r.ref);
        setRef(r.ref);
      }
      setEmail("");
      show(r.poll);
      setSaved(true);
    } catch (err) {
      setFormError(errorMessage(err));
    } finally {
      setBusy(false);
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
      show(p);
    } catch (err) {
      setFormError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const answerLabel = (a: PollAnswer | undefined) => (a === "yes" ? ta("yes") : a === "maybe" ? ta("maybe") : a === "no" ? ta("no") : ta("none"));
  const best = poll ? bestOptions(poll.options) : [];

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

        <form onSubmit={submit} className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-sm font-medium">{poll.may_vote ? t("chooseTimes") : t("times")}</h2>
            <span className="text-xs text-muted-foreground">{t("zoneNote", { zone: browserZone() })}</span>
          </div>
          {poll.may_vote && <p className="text-xs text-muted-foreground">{t("answerHint")}</p>}
          <ul className="divide-y divide-border rounded-md border border-border" data-testid="poll-options">
            {poll.options.map((o) => {
              const mine = draft[String(o.id)];
              return (
                <li key={o.id} className={cn("flex flex-wrap items-center gap-2 p-2 text-sm", o.id === poll.chosen && "bg-primary/10")} data-testid="poll-option">
                  <div className="min-w-0 flex-1">
                    <p className="tabular-nums">{when(o)}</p>
                    <p className="text-xs text-muted-foreground">
                      {t("counts", { yes: o.yes, maybe: o.maybe, no: o.no })}
                      {best.includes(o.id) && poll.status === "open" && ` · ${t("best")}`}
                      {poll.busy.includes(o.id) && <span className="ml-1 text-amber-700 dark:text-amber-400"> · {t("youAreBusy")}</span>}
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
                          onClick={() => setDraft((d) => ({ ...d, [String(o.id)]: a }))}
                          data-testid={`poll-answer-${a}`}
                          className={cn(
                            "min-h-9 rounded-md border border-border px-2 text-xs",
                            mine === a && a === "yes" && "border-green-600 bg-green-600 text-white",
                            mine === a && a === "maybe" && "border-amber-500 bg-amber-500 text-white",
                            mine === a && a === "no" && "border-muted-foreground bg-muted-foreground text-background",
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

          {poll.may_vote && (
            <div className="space-y-3 rounded-md border border-border p-3">
              {(newcomer || (poll.me && !poll.me.user)) && (
                <label className="block space-y-1 text-sm">
                  <span>{t("name")}</span>
                  <Input required={newcomer} autoComplete="name" maxLength={100} value={name} onChange={(e) => setName(e.target.value)} data-testid="poll-name" />
                </label>
              )}
              {!asUser && !poll.me?.invited && !poll.me?.email && (
                <label className="block space-y-1 text-sm">
                  <span>{t("email")}</span>
                  <Input type="email" autoComplete="email" maxLength={254} value={email} onChange={(e) => setEmail(e.target.value)} />
                  <span className="block text-xs text-muted-foreground">{poll.me?.email_pending ? t("emailPending") : t("emailHint")}</span>
                </label>
              )}
              {asUser && (
                <label className="flex items-center gap-2 text-sm">
                  <input type="checkbox" checked={hold} onChange={(e) => setHold(e.target.checked)} data-testid="poll-hold" />
                  {t("hold")}
                </label>
              )}
              {newcomer && <p className="text-xs text-muted-foreground">{t("editHint")}</p>}
              {formError && (
                <p role="alert" className="text-sm text-destructive">
                  {formError}
                </p>
              )}
              {saved && (
                <p role="status" className="text-sm text-muted-foreground" data-testid="poll-saved">
                  {t("saved")}
                </p>
              )}
              <Button type="submit" disabled={busy || Object.keys(draft).length === 0} data-testid="poll-submit">
                {busy && <Loader2 className="size-4 animate-spin" />}
                {poll.me?.answered ? t("update") : t("send")}
              </Button>
            </div>
          )}
        </form>

        {poll.show_votes && poll.participants.length > 0 && (
          <section className="space-y-2" aria-label={t("everyone")}>
            <h2 className="text-sm font-medium">{t("everyone")}</h2>
            <div className="overflow-x-auto rounded-md border border-border">
              <table className="w-full text-sm" data-testid="poll-grid">
                <thead>
                  <tr className="border-b border-border">
                    <th className="p-2 text-left font-medium">{t("participant")}</th>
                    {poll.options.map((o) => (
                      <th key={o.id} className="p-2 text-center text-xs font-normal text-muted-foreground">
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
