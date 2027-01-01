"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import type { OwnerParticipant, OwnerPoll, PollInput, PollsResponse } from "@/types/poll";

/* Meeting polls of the user's own calendars (#328). */

export const pollKeys = {
  all: ["polls"] as const,
  list: () => [...pollKeys.all, "list"] as const,
  one: (id: number) => [...pollKeys.all, "one", id] as const,
};

export function usePolls(enabled = true) {
  return useQuery({
    queryKey: pollKeys.list(),
    enabled,
    queryFn: () => apiGet<PollsResponse>("/calendar/polls"),
    staleTime: 30_000,
  });
}

export function usePoll(id: number | null) {
  return useQuery({
    queryKey: pollKeys.one(id ?? 0),
    enabled: id !== null,
    queryFn: () => apiGet<OwnerPoll>(`/calendar/polls/${id}`),
  });
}

/** After a change of a poll: the list and the poll load again (and the calendar when an event may have changed). */
function useRefresh() {
  const qc = useQueryClient();
  return (calendar = false) => {
    void qc.invalidateQueries({ queryKey: pollKeys.all });
    if (calendar) void qc.invalidateQueries({ queryKey: ["calendar-events"] });
  };
}

export function useSavePoll() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({ id, input }: { id: number | null; input: PollInput }) =>
      id === null ? apiPost<OwnerPoll>("/calendar/polls", { ...input }) : apiPut<OwnerPoll>(`/calendar/polls/${id}`, { ...input }),
    onSuccess: () => refresh(true),
  });
}

export function useDeletePoll() {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: (id: number) => apiDelete<void>(`/calendar/polls/${id}`),
    onSuccess: () => refresh(true),
  });
}

/** pick, reopen or close a poll. */
export function usePollAction(id: number) {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({ action, option }: { action: "pick" | "reopen" | "close"; option?: number }) =>
      apiPost<OwnerPoll>(`/calendar/polls/${id}/${action}`, action === "pick" ? { option } : {}),
    onSuccess: () => refresh(true),
  });
}

export function useInvite(id: number) {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: (input: { name: string; email: string; required: boolean }) => apiPost<OwnerParticipant>(`/calendar/polls/${id}/participants`, input),
    onSuccess: () => refresh(),
  });
}

export function useParticipantAction(id: number) {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({ pid, action, required }: { pid: number; action: "required" | "remove" | "resend"; required?: boolean }) =>
      action === "required"
        ? apiPut<unknown>(`/calendar/polls/${id}/participants/${pid}`, { required })
        : action === "remove"
          ? apiDelete<unknown>(`/calendar/polls/${id}/participants/${pid}`)
          : apiPost<unknown>(`/calendar/polls/${id}/participants/${pid}/resend`, {}),
    onSuccess: () => refresh(true),
  });
}

export function usePollComment(id: number) {
  const refresh = useRefresh();
  return useMutation({
    mutationFn: ({ body, remove }: { body?: string; remove?: number }) =>
      remove !== undefined ? apiDelete<unknown>(`/calendar/polls/${id}/comments/${remove}`) : apiPost<unknown>(`/calendar/polls/${id}/comments`, { body }),
    onSuccess: () => refresh(),
  });
}
