"use client";

import { useCallback } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { useUpdateEvent } from "@/hooks/useCalendar";
import { apiPost } from "@/lib/api";
import { translate } from "@/lib/i18n";
import { formatCalendarDate, formatDateRange } from "@/lib/i18n/format";
import { rememberUndo } from "@/lib/shortcuts/handlers";
import { choose } from "@/components/shared/confirmStore";
import type { CalendarEvent, CalendarEventsResponse, InvitationsOutcome, RecurrenceScope } from "@/types/calendar";
import { formatTime, isRecurringEvent } from "./calendarUtils";
import { eventTimes, sameTimes, timesBody, withTimes, type EventTimes } from "./eventMove";

const browserTimeZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;
/** How long the move's toast (and its Undo) stays. */
const TOAST_MS = 8000;

/** "Tue 3 Mar, 10:15 – 11:15" / "Tue 3 Mar – Thu 5 Mar" (all day). */
export function describeTimes(times: EventTimes, allDay: boolean, timeFormat: string): string {
  if (allDay) return formatDateRange(times.start, times.end, "weekdayDayMonth");
  const from = `${formatCalendarDate(times.start, "weekdayDayMonth")}, ${formatTime(times.start.toISOString(), timeFormat)}`;
  const sameDay = times.start.toDateString() === times.end.toDateString();
  const to = sameDay
    ? formatTime(times.end.toISOString(), timeFormat)
    : `${formatCalendarDate(times.end, "weekdayDayMonth")}, ${formatTime(times.end.toISOString(), timeFormat)}`;
  return `${from} – ${to}`;
}

/**
 * Which occurrences of a repeating event a drag moves: the same choice as
 * changing its time in the form (null: cancelled).
 */
export function askScope(): Promise<RecurrenceScope | null> {
  const tf = translate("calendar.form");
  return choose<RecurrenceScope>({
    message: tf("scopeEditTitle"),
    // The main choice (Enter) last: this event only.
    choices: [
      { value: "all", label: tf("scopeAll") },
      { value: "following", label: tf("scopeFollowing") },
      { value: "this", label: tf("scopeThis") },
    ],
  });
}

/**
 * Saves a drag (or a keyboard move): new times through the event form's
 * save (`PUT /calendar/events/{id}`), a repeating event after asking which
 * occurrences; the event shows at its new place at once. A meeting's guests
 * get the update as from the form, held back a minute for further moves
 * (`defer`) and sent once. The toast offers Undo (Z too) and, while the
 * guests' update waits, Send now.
 */
export function useMoveEvent(timeFormat: string): (ev: CalendarEvent, times: EventTimes, kind: "move" | "resize") => Promise<void> {
  const queryClient = useQueryClient();
  const update = useUpdateEvent();
  const mutateAsync = update.mutateAsync;

  return useCallback(
    async (ev, times, kind) => {
      const orig = eventTimes(ev);
      if (sameTimes(orig, times)) return;
      let scope: RecurrenceScope | undefined;
      if (isRecurringEvent(ev)) {
        const chosen = await askScope();
        if (!chosen) return;
        scope = chosen;
      }
      const t = translate("calendar.move");
      const tc = translate("common");
      // At its new place until the server answers (the lists then refetch).
      queryClient.setQueriesData<CalendarEventsResponse>({ queryKey: ["calendar-events"] }, (data) =>
        data ? { ...data, events: data.events.map((e) => (e.id === ev.id ? withTimes(e, times) : e)) } : data,
      );
      const save = (target: string, to: EventTimes, s: RecurrenceScope | undefined) =>
        mutateAsync({ id: target, scope: s, defer: true, time_zone: browserTimeZone(), ...timesBody(to, ev.all_day) });
      let saved: CalendarEvent & { invitations?: InvitationsOutcome };
      try {
        saved = await save(ev.id, times, scope);
      } catch (e) {
        toast.error(translate("calendar.form")("saveFailed", { error: (e as Error).message }));
        return;
      }
      // Undo puts it back where it was: the occurrence now has the id the
      // server answered; a series split off by "this and following" moves
      // back whole. The guests' update still waiting is then not sent.
      const undoScope: RecurrenceScope | undefined = scope === "following" ? "all" : scope;
      const undoId = saved?.id ?? ev.id;
      let undone = false;
      const undo = () => {
        if (undone) return;
        undone = true;
        save(undoId, orig, undoScope).then(
          () => toast(t("undone")),
          (e: Error) => toast.error(t("undoFailed", { error: e.message })),
        );
      };
      rememberUndo(undo, TOAST_MS);
      const inv = saved?.invitations;
      const waiting = inv?.status === "deferred" && (inv.outbox?.length ?? 0) > 0 ? inv : null;
      const when = describeTimes(times, ev.all_day, timeFormat);
      toast(kind === "move" ? t("moved", { when }) : t("resized", { when }), {
        duration: TOAST_MS,
        description: waiting ? t("guestsLater", { count: waiting.guests }) : undefined,
        action: { label: tc("undo"), onClick: undo },
        cancel: waiting
          ? {
              label: t("sendNow"),
              onClick: () => {
                Promise.all((waiting.outbox ?? []).map((id) => apiPost(`/outbox/${id}/send-now`, {}))).then(
                  () => toast.success(t("guestsSent", { count: waiting.guests })),
                  (e: Error) => toast.error(t("sendNowFailed", { error: e.message })),
                );
              },
            }
          : undefined,
      });
    },
    [queryClient, mutateAsync, timeFormat],
  );
}
