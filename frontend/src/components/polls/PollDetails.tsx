"use client";

import { useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Trash2 } from "lucide-react";
import { useConfirm } from "@/components/ui/AlertDialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useInvite, useParticipantAction, usePoll, usePollAction, usePollComment } from "@/hooks/usePolls";
import { errorMessage } from "@/lib/apiErrors";
import { capitalizeFirst, formatCalendarDate, formatClock } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { bestOptions } from "@/lib/poll";
import { cn } from "@/lib/utils";
import type { OwnerPoll, PollAnswer } from "@/types/poll";
import { AnswerMark } from "./PublicPollPage";

function when(o: { start: string; end: string }): string {
  const a = new Date(o.start);
  return `${capitalizeFirst(formatCalendarDate(a, "weekdayDayMonth"))} ${formatClock(a)}–${formatClock(new Date(o.end))}`;
}

/** Invite someone by address: they get a personal link by mail. */
function InviteForm({ poll }: { poll: OwnerPoll }) {
  const t = useTranslations("polls.owner");
  const invite = useInvite(poll.id);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [required, setRequired] = useState(true);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    invite.mutate(
      { name, email, required },
      {
        onSuccess: () => {
          setName("");
          setEmail("");
          toast.success(t("invited", { email }));
        },
        onError: (err: Error) => toast.error(t("failed", { error: errorMessage(err) })),
      },
    );
  };
  return (
    <form onSubmit={submit} className="flex flex-wrap items-end gap-2" data-testid="poll-invite">
      <label className="min-w-32 flex-1 space-y-1 text-xs">
        <span>{t("inviteName")}</span>
        <Input maxLength={100} value={name} onChange={(e) => setName(e.target.value)} />
      </label>
      <label className="min-w-44 flex-[2] space-y-1 text-xs">
        <span>{t("inviteEmail")}</span>
        <Input required type="email" maxLength={254} value={email} onChange={(e) => setEmail(e.target.value)} />
      </label>
      <label className="flex h-9 items-center gap-1.5 text-xs">
        <input type="checkbox" checked={required} onChange={(e) => setRequired(e.target.checked)} />
        {t("required")}
      </label>
      <Button type="submit" size="sm" disabled={invite.isPending}>
        {t("invite")}
      </Button>
    </form>
  );
}

/**
 * A poll as its organiser sees it: everyone's answers per time, with the
 * times most can make marked; pick a time (it becomes an event with
 * everyone invited), close or reopen voting; invite people, mark who must
 * be there for the time picked by itself, send a link again, remove
 * someone; comments.
 */
export function PollDetails({ id, onEdit }: { id: number; onEdit: (poll: OwnerPoll) => void }) {
  const t = useTranslations("polls.owner");
  const ta = useTranslations("polls.answers");
  const { data: poll, isLoading } = usePoll(id);
  const act = usePollAction(id);
  const people = useParticipantAction(id);
  const comments = usePollComment(id);
  const confirm = useConfirm();
  const [comment, setComment] = useState("");
  const failed = { onError: (e: Error) => toast.error(t("failed", { error: errorMessage(e) })) };
  if (isLoading || !poll) return <p className="text-sm text-muted-foreground">{t("loading")}</p>;
  const best = bestOptions(poll.options);
  const label = (a: PollAnswer | undefined) => (a === "yes" ? ta("yes") : a === "maybe" ? ta("maybe") : a === "no" ? ta("no") : ta("none"));
  const answered = poll.participants.filter((p) => p.answered_at !== null);

  return (
    <div className="space-y-4" data-testid="poll-details">
      <div className="flex flex-wrap items-center gap-2">
        <p className="min-w-0 flex-1 text-sm text-muted-foreground">
          {poll.status === "decided" ? t("statusDecided") : poll.status === "closed" ? t("statusClosed") : t("statusOpen")} · {t("answeredCount", { n: answered.length, total: poll.participants.length })}
        </p>
        {poll.status !== "decided" && (
          <Button size="sm" variant="outline" onClick={() => onEdit(poll)}>
            {t("edit")}
          </Button>
        )}
        {poll.status === "open" && (
          <Button size="sm" variant="outline" onClick={() => act.mutate({ action: "close" }, failed)}>
            {t("close")}
          </Button>
        )}
        {poll.status !== "open" && (
          <Button
            size="sm"
            variant="outline"
            onClick={async () => {
              if (poll.status !== "decided" || (await confirm({ title: t("reopenTitle"), message: t("reopenMessage"), confirmLabel: t("reopen") }))) act.mutate({ action: "reopen" }, failed);
            }}
            data-testid="poll-reopen"
          >
            {t("reopen")}
          </Button>
        )}
      </div>

      <div className="overflow-x-auto rounded-md border border-border">
        <table className="w-full text-sm" data-testid="poll-results">
          <thead>
            <tr className="border-b border-border text-xs text-muted-foreground">
              <th className="p-2 text-left font-medium">{t("time")}</th>
              <th className="p-2 text-center font-medium">{t("tally")}</th>
              {answered.map((p) => (
                <th key={p.id} className="max-w-24 truncate p-2 text-center font-normal" title={p.email ?? p.name}>
                  {p.name}
                </th>
              ))}
              <th className="p-2" />
            </tr>
          </thead>
          <tbody>
            {poll.options.map((o) => (
              <tr key={o.id} className={cn("border-b border-border last:border-0", o.id === poll.chosen_option && "bg-primary/10", best.includes(o.id) && poll.status !== "decided" && "font-medium")}>
                <td className="whitespace-nowrap p-2 tabular-nums">{when(o)}</td>
                <td className="whitespace-nowrap p-2 text-center text-xs">{t("tallyValue", { yes: o.yes, maybe: o.maybe, no: o.no })}</td>
                {answered.map((p) => (
                  <td key={p.id} className="p-2 text-center">
                    <AnswerMark answer={p.answers[String(o.id)]} label={label(p.answers[String(o.id)])} />
                  </td>
                ))}
                <td className="p-2 text-right">
                  {poll.status !== "decided" ? (
                    <Button
                      size="xs"
                      variant={best.includes(o.id) ? "default" : "outline"}
                      onClick={async () => {
                        if (await confirm({ title: t("pickTitle"), message: t("pickMessage", { when: when(o) }), confirmLabel: t("pick") })) act.mutate({ action: "pick", option: o.id }, failed);
                      }}
                      data-testid="poll-pick"
                    >
                      {t("pick")}
                    </Button>
                  ) : (
                    o.id === poll.chosen_option && <span className="text-xs text-primary">{t("picked")}</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <section className="space-y-2">
        <h3 className="text-sm font-medium">{t("participants")}</h3>
        {poll.participants.length === 0 ? (
          <p className="text-sm text-muted-foreground">{poll.audience === "link" ? t("noParticipantsLink") : t("noParticipants")}</p>
        ) : (
          <ul className="divide-y divide-border rounded-md border border-border" data-testid="poll-participants">
            {poll.participants.map((p) => (
              <li key={p.id} className="flex flex-wrap items-center gap-2 p-2 text-sm">
                <div className="min-w-0 flex-1">
                  <p className="truncate">{p.name}</p>
                  <p className="truncate text-xs text-muted-foreground">
                    {p.user_login ?? p.email ?? (p.email_pending ? t("emailPending") : t("noEmail"))}
                    {" · "}
                    {p.answered_at !== null ? t("hasAnswered") : t("notAnswered")}
                  </p>
                </div>
                <label className="flex items-center gap-1 text-xs">
                  <input type="checkbox" checked={p.required} onChange={(e) => people.mutate({ pid: p.id, action: "required", required: e.target.checked }, failed)} />
                  {t("required")}
                </label>
                {p.invited && poll.status === "open" && (
                  <Button size="xs" variant="ghost" onClick={() => people.mutate({ pid: p.id, action: "resend" }, { ...failed, onSuccess: () => toast.success(t("resent")) })}>
                    {t("resend")}
                  </Button>
                )}
                <Button
                  size="icon-sm"
                  variant="ghost"
                  className="text-destructive"
                  aria-label={t("remove", { name: p.name })}
                  title={t("remove", { name: p.name })}
                  onClick={async () => {
                    if (await confirm({ title: t("remove", { name: p.name }), message: t("removeMessage"), confirmLabel: t("removeConfirm"), destructive: true })) people.mutate({ pid: p.id, action: "remove" }, failed);
                  }}
                >
                  <Trash2 className="size-4" />
                </Button>
              </li>
            ))}
          </ul>
        )}
        {poll.status === "open" && <InviteForm poll={poll} />}
        {poll.auto_pick && <p className="text-xs text-muted-foreground">{t("autoPickNote")}</p>}
      </section>

      <section className="space-y-2">
        <h3 className="text-sm font-medium">{t("comments")}</h3>
        {poll.comments.length > 0 && (
          <ul className="space-y-2">
            {poll.comments.map((c) => (
              <li key={c.id} className="flex gap-2 rounded-md bg-muted/40 p-2 text-sm">
                <div className="min-w-0 flex-1">
                  <p className="text-xs text-muted-foreground">
                    <span className="font-medium text-foreground">{c.name}</span> · {formatCalendarDate(new Date(c.at * 1000), "weekdayDayMonth")} {formatClock(new Date(c.at * 1000))}
                  </p>
                  <p className="whitespace-pre-line break-words">{c.body}</p>
                </div>
                <Button size="icon-sm" variant="ghost" aria-label={t("deleteComment")} title={t("deleteComment")} onClick={() => comments.mutate({ remove: c.id }, failed)}>
                  <Trash2 className="size-4" />
                </Button>
              </li>
            ))}
          </ul>
        )}
        <form
          className="space-y-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (comment.trim()) comments.mutate({ body: comment }, { ...failed, onSuccess: () => setComment("") });
          }}
        >
          <textarea className="min-h-14 w-full rounded-md border border-border bg-background px-3 py-2 text-sm" maxLength={1000} value={comment} aria-label={t("commentLabel")} placeholder={t("commentLabel")} onChange={(e) => setComment(e.target.value)} />
          <Button type="submit" size="sm" variant="outline" disabled={!comment.trim() || comments.isPending}>
            {t("comment")}
          </Button>
        </form>
      </section>
    </div>
  );
}
