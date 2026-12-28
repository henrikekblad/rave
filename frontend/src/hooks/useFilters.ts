"use client";

import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { apiGet, apiPost, apiPut, apiDelete } from "@/lib/api";
import { cachedSenders } from "@/lib/messageLists";
import type {
  FilterRule,
  FiltersResponse,
  CreateFilterRule,
  UpdateFilterRule,
  ReorderFiltersBody,
  ApplyFiltersResponse,
} from "@/types/filter";

export function useFilters() {
  const queryClient = useQueryClient();
  return useQuery({
    queryKey: ["filters"],
    queryFn: async () => {
      const data = await apiGet<FiltersResponse>("/filters");
      // Reading a Sieve script creates tags for keywords its rules set.
      if (data.source === "sieve" && data.rules.some((r) => r.actions.some((a) => a.action_type === "tag"))) {
        void queryClient.invalidateQueries({ queryKey: ["tags"] });
      }
      return data;
    },
  });
}

export function useCreateFilter() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (data: CreateFilterRule) =>
      apiPost<FilterRule>("/filters", data as Record<string, unknown>),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["filters"] });
    },
  });
}

export function useUpdateFilter() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, data }: { id: string; data: UpdateFilterRule }) =>
      apiPut<FilterRule>(`/filters/${id}`, data as Record<string, unknown>),
    // Also after an error: the script may have changed (`FILTER_CHANGED`).
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: ["filters"] });
    },
  });
}

export function useDeleteFilter() {
  const queryClient = useQueryClient();
  return useMutation({
    /** The rule as listed: in server-side Sieve mode its `version` makes sure it is still that rule. */
    mutationFn: (rule: { id: string; version?: string }) =>
      apiDelete(`/filters/${encodeURIComponent(rule.id)}${rule.version ? `?version=${encodeURIComponent(rule.version)}` : ""}`),
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: ["filters"] });
    },
  });
}

export function useReorderFilters() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: ReorderFiltersBody) =>
      apiPut<FiltersResponse>("/filters/reorder", body as Record<string, unknown>),
    onSuccess: (data) => {
      queryClient.setQueryData(["filters"], data);
    },
  });
}

export function useApplyFilters() {
  return useMutation({
    mutationFn: () => apiPost<ApplyFiltersResponse>("/filters/apply", {}),
  });
}

/**
 * Server-side Sieve mode: add (`blocked`) or remove a sender in the "Spam senders"
 * rule, which files their mail as junk and is kept first in the script.
 */
/**
 * Not junk over a selection (#184): the selected rows' senders (from the
 * loaded lists, `sendersOf`) no longer sent to Spam. `unblock` answers with
 * the addresses that were blocked (the others were left alone).
 */
export function useUnblockSenders() {
  const queryClient = useQueryClient();
  const junkSender = useJunkSender();
  return {
    sendersOf: (refs: readonly { folder: string; uid: number }[]) => cachedSenders(queryClient, refs),
    unblock: async (senders: readonly string[]): Promise<string[]> => {
      const results = await Promise.allSettled(senders.map((address) => junkSender.mutateAsync({ address, blocked: false })));
      return senders.filter((_, i) => {
        const r = results[i];
        return r.status === "fulfilled" && r.value.changed;
      });
    },
  };
}

export function useJunkSender() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: { address: string; blocked: boolean }) =>
      apiPost<{ changed: boolean; rule: string }>("/filters/junk-sender", body),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["filters"] });
    },
  });
}
