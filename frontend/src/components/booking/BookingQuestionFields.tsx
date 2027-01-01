"use client";

import { Plus, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { httpsOk, MAX_LONG_ANSWER, MAX_SHORT_ANSWER } from "@/lib/booking";
import { useTranslations } from "@/lib/i18n";
import type { BookingConsent, BookingQuestion } from "@/types/booking";

interface Props {
  /** The page's questions but its service (asked before the time). */
  questions: BookingQuestion[];
  answers: Record<string, string>;
  onAnswer: (id: string, value: string) => void;
  /** Guests the booker may add (0: none). */
  maxGuests: number;
  guests: string[];
  onGuests: (g: string[]) => void;
}

/**
 * What a booking page's own form asks (#330): its questions (short text,
 * long text, or one of a list) and the guests to invite too. Everything
 * typed here is sent as text.
 */
export function BookingQuestionFields({ questions, answers, onAnswer, maxGuests, guests, onGuests }: Props) {
  const t = useTranslations("booking.public");
  const label = (q: BookingQuestion) => (
    <>
      {q.label}
      {q.required && (
        <span className="text-destructive" aria-hidden>
          {" "}
          *
        </span>
      )}
    </>
  );
  return (
    <>
      {questions.map((q) =>
        q.kind === "choice" ? (
          <fieldset key={q.id} className="space-y-1 text-sm" data-testid="booking-answer" data-kind="choice">
            <legend className="mb-1">{label(q)}</legend>
            {q.options.map((o) => (
              <label key={o} className="flex items-center gap-2">
                <input type="radio" name={`answer-${q.id}`} className="size-4" required={q.required} checked={answers[q.id] === o} onChange={() => onAnswer(q.id, o)} />
                {o}
              </label>
            ))}
          </fieldset>
        ) : (
          <label key={q.id} className="block space-y-1 text-sm" data-testid="booking-answer" data-kind={q.kind}>
            <span>{label(q)}</span>
            {q.kind === "long" ? (
              <textarea
                className="min-h-16 w-full rounded-md border border-border bg-background px-3 py-2 text-sm"
                required={q.required}
                maxLength={MAX_LONG_ANSWER}
                value={answers[q.id] ?? ""}
                onChange={(e) => onAnswer(q.id, e.target.value)}
              />
            ) : (
              <Input required={q.required} maxLength={MAX_SHORT_ANSWER} value={answers[q.id] ?? ""} onChange={(e) => onAnswer(q.id, e.target.value)} />
            )}
          </label>
        ),
      )}
      {maxGuests > 0 && (
        <fieldset className="space-y-1.5 text-sm" data-testid="booking-guests">
          <legend className="mb-1">{t("guests")}</legend>
          <p className="text-xs text-muted-foreground">{t("guestsHint", { n: maxGuests })}</p>
          {guests.map((g, i) => (
            <div key={i} className="flex items-center gap-2">
              <Input type="email" autoComplete="off" maxLength={254} value={g} onChange={(e) => onGuests(guests.map((x, j) => (j === i ? e.target.value : x)))} aria-label={t("guestEmail", { n: i + 1 })} data-testid="booking-guest" />
              <Button type="button" variant="ghost" size="sm" onClick={() => onGuests(guests.filter((_, j) => j !== i))} aria-label={t("removeGuest")}>
                <X className="size-4" />
              </Button>
            </div>
          ))}
          <Button type="button" variant="outline" size="sm" disabled={guests.length >= maxGuests} onClick={() => onGuests([...guests, ""])} data-testid="booking-add-guest">
            <Plus className="size-4" />
            {t("addGuest")}
          </Button>
        </fieldset>
      )}
    </>
  );
}

/** The policy a booker must accept to book: a box, and the policy's link (only an https one). */
export function BookingConsentBox({ consent, checked, onChange }: { consent: BookingConsent; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="flex items-start gap-2 text-sm" data-testid="booking-consent">
      <input type="checkbox" className="mt-0.5 size-4" required checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span>
        {httpsOk(consent.url) ? (
          <a href={consent.url} target="_blank" rel="noopener noreferrer" className="underline">
            {consent.text}
          </a>
        ) : (
          consent.text
        )}
      </span>
    </label>
  );
}
