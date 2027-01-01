"use client";

import { ArrowDown, ArrowUp, Plus, Trash2, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { MAX_GUESTS, MAX_OPTIONS, MAX_QUESTIONS, newQuestion } from "@/lib/booking";
import { useTranslations } from "@/lib/i18n";
import type { BookingConsent, BookingQuestion, QuestionKind } from "@/types/booking";

const KIND_KEY: Record<QuestionKind, "kindShort" | "kindLong" | "kindChoice"> = { short: "kindShort", long: "kindLong", choice: "kindChoice" };
const selectClass = "h-8 rounded-md border border-border bg-background px-2 text-sm";

interface Props {
  questions: BookingQuestion[];
  onChange: (q: BookingQuestion[]) => void;
  /** A page for free times (the only kind that may have a service). */
  free: boolean;
  maxGuests: number;
  onMaxGuests: (n: number) => void;
  /** No guests: the page books at once without the owner's approval. */
  guestsLocked?: boolean;
  consent: BookingConsent | null;
  onConsent: (c: BookingConsent | null) => void;
}

/** One question: its text, kind, whether it is required, a choice's options and, as the service, their lengths. */
function QuestionRow({ q, index, count, free, serviceTaken, set, move, remove }: {
  q: BookingQuestion;
  index: number;
  count: number;
  free: boolean;
  /** Another question is the service already. */
  serviceTaken: boolean;
  set: (patch: Partial<BookingQuestion>) => void;
  move: (by: -1 | 1) => void;
  remove: () => void;
}) {
  const t = useTranslations("booking.form");
  const service = q.lengths.length > 0;
  const setOption = (i: number, value: string) => set({ options: q.options.map((o, j) => (j === i ? value : o)) });
  const removeOption = (i: number) => set({ options: q.options.filter((_, j) => j !== i), lengths: service ? q.lengths.filter((_, j) => j !== i) : [] });
  const addOption = () => set({ options: [...q.options, ""], lengths: service ? [...q.lengths, 30] : [] });
  const setKind = (kind: QuestionKind) => set({ kind, options: kind === "choice" ? (q.options.length ? q.options : [""]) : [], lengths: [] });
  return (
    <li className="space-y-2 rounded-md border border-border p-2" data-testid="booking-question">
      <div className="flex flex-wrap items-center gap-2">
        <Input value={q.label} maxLength={200} onChange={(e) => set({ label: e.target.value })} placeholder={t("questionLabel")} aria-label={t("questionLabel")} className="min-w-40 flex-1" data-testid="booking-question-label" />
        <select className={selectClass} value={q.kind} onChange={(e) => setKind(e.target.value as QuestionKind)} aria-label={t("questionKind")} data-testid="booking-question-kind">
          {(["short", "long", "choice"] as const).map((k) => (
            <option key={k} value={k}>
              {t(KIND_KEY[k])}
            </option>
          ))}
        </select>
        <label className="flex items-center gap-1 text-sm">
          <input type="checkbox" className="size-4" checked={q.required} disabled={service} onChange={(e) => set({ required: e.target.checked })} data-testid="booking-question-required" />
          {t("required")}
        </label>
        <div className="flex">
          <Button type="button" variant="ghost" size="sm" disabled={index === 0} onClick={() => move(-1)} aria-label={t("moveUp")}>
            <ArrowUp className="size-4" />
          </Button>
          <Button type="button" variant="ghost" size="sm" disabled={index === count - 1} onClick={() => move(1)} aria-label={t("moveDown")}>
            <ArrowDown className="size-4" />
          </Button>
          <Button type="button" variant="ghost" size="sm" onClick={remove} aria-label={t("removeQuestion")} data-testid="booking-question-remove">
            <Trash2 className="size-4" />
          </Button>
        </div>
      </div>
      {q.kind === "choice" && (
        <div className="space-y-1.5 pl-2">
          {free ? (
            <label className="flex items-start gap-2 text-sm">
              <input
                type="checkbox"
                className="mt-0.5 size-4"
                checked={service}
                disabled={!service && serviceTaken}
                onChange={(e) => set(e.target.checked ? { lengths: q.options.map(() => 30), required: true } : { lengths: [] })}
                data-testid="booking-question-service"
              />
              <span>
                {t("service")}
                <span className="block text-xs text-muted-foreground">{t("serviceHint")}</span>
              </span>
            </label>
          ) : (
            <p className="text-xs text-muted-foreground">{t("serviceSlotsHint")}</p>
          )}
          <ul className="space-y-1">
            {q.options.map((o, i) => (
              <li key={i} className="flex items-center gap-2">
                <Input value={o} maxLength={100} onChange={(e) => setOption(i, e.target.value)} placeholder={t("option", { n: i + 1 })} aria-label={t("option", { n: i + 1 })} className="flex-1" data-testid="booking-question-option" />
                {service && (
                  <label className="flex items-center gap-1 text-sm">
                    <Input
                      type="number"
                      min={5}
                      max={720}
                      step={5}
                      value={q.lengths[i] ?? 30}
                      onChange={(e) => set({ lengths: q.lengths.map((d, j) => (j === i ? Math.round(Number(e.target.value)) || 0 : d)) })}
                      className="w-20"
                      aria-label={t("serviceMinutes", { option: o || t("option", { n: i + 1 }) })}
                      data-testid="booking-question-length"
                    />
                    <span aria-hidden>{t("minutesShort")}</span>
                  </label>
                )}
                <Button type="button" variant="ghost" size="sm" disabled={q.options.length <= 1} onClick={() => removeOption(i)} aria-label={t("removeOption")}>
                  <X className="size-4" />
                </Button>
              </li>
            ))}
          </ul>
          <Button type="button" variant="outline" size="sm" disabled={q.options.length >= MAX_OPTIONS} onClick={addOption} data-testid="booking-question-add-option">
            <Plus className="size-4" />
            {t("addOption")}
          </Button>
        </div>
      )}
    </li>
  );
}

/**
 * What a booking page asks besides the name, the address and the message
 * (#330): its own questions in their order (one choice may be the page's
 * service, with a length per option, on a page for free times), how many
 * guests a booker may add, and a policy to accept.
 */
export function BookingQuestionsEditor({ questions, onChange, free, maxGuests, onMaxGuests, guestsLocked = false, consent, onConsent }: Props) {
  const t = useTranslations("booking.form");
  const serviceAt = questions.findIndex((q) => q.lengths.length > 0);
  const setAt = (i: number, patch: Partial<BookingQuestion>) => onChange(questions.map((q, j) => (j === i ? { ...q, ...patch } : q)));
  const move = (i: number, by: -1 | 1) => {
    const next = [...questions];
    const [q] = next.splice(i, 1);
    next.splice(i + by, 0, q);
    onChange(next);
  };
  return (
    <>
      <fieldset className="space-y-2" data-testid="booking-questions">
        <legend className="text-sm font-medium">{t("questions")}</legend>
        <p className="text-xs text-muted-foreground">{t("questionsHint")}</p>
        {questions.length > 0 && (
          <ol className="space-y-2">
            {questions.map((q, i) => (
              <QuestionRow
                key={q.id}
                q={q}
                index={i}
                count={questions.length}
                free={free}
                serviceTaken={serviceAt >= 0 && serviceAt !== i}
                set={(patch) => setAt(i, patch)}
                move={(by) => move(i, by)}
                remove={() => onChange(questions.filter((_, j) => j !== i))}
              />
            ))}
          </ol>
        )}
        <Button type="button" variant="outline" size="sm" disabled={questions.length >= MAX_QUESTIONS} onClick={() => onChange([...questions, newQuestion("short", questions)])} data-testid="booking-add-question">
          <Plus className="size-4" />
          {t("addQuestion")}
        </Button>
      </fieldset>

      <fieldset className="space-y-2">
        <legend className="text-sm font-medium">{t("guestsAndConsent")}</legend>
        <label className="flex items-center justify-between gap-2 text-sm">
          <span>{t("guests")}</span>
          <Input
            type="number"
            min={0}
            max={MAX_GUESTS}
            value={maxGuests}
            disabled={guestsLocked}
            onChange={(e) => onMaxGuests(Math.max(0, Math.min(MAX_GUESTS, Math.round(Number(e.target.value)) || 0)))}
            className="w-24"
            aria-describedby="booking-guests-hint"
            data-testid="booking-max-guests"
          />
        </label>
        <p id="booking-guests-hint" className="text-xs text-muted-foreground">
          {guestsLocked ? t("guestsAtOnce") : t("guestsHint")}
        </p>
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" className="size-4" checked={consent !== null} onChange={(e) => onConsent(e.target.checked ? { text: "", url: "https://" } : null)} data-testid="booking-consent-on" />
          {t("consent")}
        </label>
        {consent && (
          <div className="space-y-2 pl-6">
            <label className="block space-y-1 text-sm">
              <span>{t("consentText")}</span>
              <Input value={consent.text} maxLength={200} onChange={(e) => onConsent({ ...consent, text: e.target.value })} placeholder={t("consentTextPlaceholder")} data-testid="booking-consent-text" />
            </label>
            <label className="block space-y-1 text-sm">
              <span>{t("consentUrl")}</span>
              <Input type="url" value={consent.url} maxLength={500} onChange={(e) => onConsent({ ...consent, url: e.target.value })} data-testid="booking-consent-url" />
            </label>
          </div>
        )}
      </fieldset>
    </>
  );
}
