"use client";

import { useState, type FormEvent } from "react";
import { Plus, Trash2 } from "lucide-react";
import { DateTimeField } from "@/components/shared/DateTimeField";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { LocalLinkNote } from "@/components/shared/LocalLinkNote";
import { useSavePoll } from "@/hooks/usePolls";
import { errorMessage } from "@/lib/apiErrors";
import { browserZone } from "@/lib/booking";
import { useTranslations } from "@/lib/i18n";
import { instantToLocal, localToInstant } from "@/lib/poll";
import type { OwnerPoll, PollAudience, PollInput } from "@/types/poll";

const LENGTHS = [15, 30, 45, 60, 90, 120, 180, 240];

/** Tomorrow at 10:00, local. */
function firstStart(): string {
  const d = new Date();
  d.setDate(d.getDate() + 1);
  d.setHours(10, 0, 0, 0);
  return instantToLocal(d.toISOString());
}

/** A day after `local`, at the same time. */
function dayAfter(local: string): string {
  const d = new Date(local);
  if (Number.isNaN(d.getTime())) return firstStart();
  d.setDate(d.getDate() + 1);
  return instantToLocal(d.toISOString());
}

/**
 * A poll's form: what it is about, the times proposed (starts in the
 * organiser's zone, one length for all), who takes part, whether they see
 * each other's answers, a deadline and whether the time is picked by
 * itself.
 */
export function PollForm({ calendarId, poll, onDone }: { calendarId: number; poll: OwnerPoll | null; onDone: (saved: OwnerPoll | null) => void }) {
  const t = useTranslations("polls.form");
  const save = useSavePoll();
  const firstLength = poll?.options[0] ? Math.round((new Date(poll.options[0].end).getTime() - new Date(poll.options[0].start).getTime()) / 60000) : 60;
  const [title, setTitle] = useState(poll?.title ?? "");
  const [description, setDescription] = useState(poll?.description ?? "");
  const [location, setLocation] = useState(poll?.location ?? "");
  const [length, setLength] = useState(firstLength);
  const [starts, setStarts] = useState<string[]>(poll ? poll.options.map((o) => instantToLocal(o.start)) : [firstStart()]);
  const [audience, setAudience] = useState<PollAudience>(poll?.audience ?? "link");
  const [showVotes, setShowVotes] = useState(poll?.show_votes ?? true);
  const [deadline, setDeadline] = useState(poll?.deadline ? instantToLocal(poll.deadline) : "");
  const [autoPick, setAutoPick] = useState(poll?.auto_pick ?? false);
  const [error, setError] = useState<string | null>(null);
  const lengths = LENGTHS.includes(length) ? LENGTHS : [...LENGTHS, length].sort((a, b) => a - b);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    const options: PollInput["options"] = [];
    for (const s of starts) {
      const start = localToInstant(s);
      if (!start) {
        setError(t("badTime"));
        return;
      }
      options.push({ start, end: new Date(new Date(start).getTime() + length * 60000).toISOString() });
    }
    if (options.length === 0) {
      setError(t("noTimes"));
      return;
    }
    const input: PollInput = {
      calendar_id: poll?.calendar_id ?? calendarId,
      title,
      description,
      location,
      time_zone: poll?.time_zone ?? browserZone(),
      audience,
      show_votes: showVotes,
      deadline: deadline ? localToInstant(deadline) : null,
      auto_pick: autoPick,
      options,
    };
    save.mutate({ id: poll?.id ?? null, input }, { onSuccess: (p) => onDone(p), onError: (err: Error) => setError(t("saveFailed", { error: errorMessage(err) })) });
  };

  return (
    <form onSubmit={submit} className="space-y-4" data-testid="poll-form">
      <LocalLinkNote kind="calendar" />
      <label className="block space-y-1 text-sm">
        <span>{t("title")}</span>
        <Input required maxLength={100} value={title} placeholder={t("titlePlaceholder")} onChange={(e) => setTitle(e.target.value)} data-testid="poll-form-title" />
      </label>
      <label className="block space-y-1 text-sm">
        <span>{t("description")}</span>
        <textarea className="min-h-16 w-full rounded-md border border-border bg-background px-3 py-2 text-sm" maxLength={2000} value={description} onChange={(e) => setDescription(e.target.value)} />
      </label>
      <label className="block space-y-1 text-sm">
        <span>{t("location")}</span>
        <Input maxLength={200} value={location} onChange={(e) => setLocation(e.target.value)} />
      </label>

      <fieldset className="space-y-2">
        <legend className="text-sm font-medium">{t("times")}</legend>
        <label className="flex items-center gap-2 text-sm">
          <span>{t("length")}</span>
          <select className="h-8 rounded-md border border-border bg-background px-2 text-sm" value={length} onChange={(e) => setLength(Number(e.target.value))}>
            {lengths.map((l) => (
              <option key={l} value={l}>
                {t("minutes", { n: l })}
              </option>
            ))}
          </select>
        </label>
        <ul className="space-y-1.5" data-testid="poll-form-times">
          {starts.map((s, i) => (
            <li key={i} className="flex items-center gap-2">
              <DateTimeField value={s} required ariaLabel={t("start", { n: i + 1 })} onChange={(v) => setStarts((all) => all.map((x, j) => (j === i ? v : x)))} className="flex-1" />
              <Button type="button" size="icon-sm" variant="ghost" aria-label={t("removeTime")} title={t("removeTime")} disabled={starts.length === 1} onClick={() => setStarts((all) => all.filter((_, j) => j !== i))}>
                <Trash2 className="size-4" />
              </Button>
            </li>
          ))}
        </ul>
        <Button type="button" size="sm" variant="outline" disabled={starts.length >= 100} onClick={() => setStarts((all) => [...all, dayAfter(all[all.length - 1] ?? firstStart())])} data-testid="poll-form-add-time">
          <Plus className="size-4" />
          {t("addTime")}
        </Button>
      </fieldset>

      <fieldset className="space-y-1.5">
        <legend className="text-sm font-medium">{t("audience")}</legend>
        {(["link", "invited"] as const).map((a) => (
          <label key={a} className="flex items-start gap-2 text-sm">
            <input type="radio" name="poll-audience" className="mt-1" checked={audience === a} onChange={() => setAudience(a)} />
            <span>{a === "link" ? t("audienceLink") : t("audienceInvited")}</span>
          </label>
        ))}
      </fieldset>

      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={showVotes} onChange={(e) => setShowVotes(e.target.checked)} />
        {t("showVotes")}
      </label>
      <div className="space-y-1 text-sm">
        <span>{t("deadline")}</span>
        <div className="flex items-center gap-2">
          <DateTimeField value={deadline} ariaLabel={t("deadline")} onChange={setDeadline} className="flex-1" />
          {deadline && (
            <Button type="button" size="sm" variant="ghost" onClick={() => setDeadline("")}>
              {t("noDeadline")}
            </Button>
          )}
        </div>
        <p className="text-xs text-muted-foreground">{t("deadlineHint")}</p>
      </div>
      <label className="flex items-start gap-2 text-sm">
        <input type="checkbox" className="mt-1" checked={autoPick} onChange={(e) => setAutoPick(e.target.checked)} />
        <span>
          {t("autoPick")}
          <span className="block text-xs text-muted-foreground">{t("autoPickHint")}</span>
        </span>
      </label>

      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      <div className="flex gap-2">
        <Button type="submit" disabled={save.isPending} data-testid="poll-form-save">
          {poll ? t("save") : t("create")}
        </Button>
        <Button type="button" variant="ghost" onClick={() => onDone(null)}>
          {t("cancel")}
        </Button>
      </div>
    </form>
  );
}
