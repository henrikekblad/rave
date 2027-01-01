"use client";

import { useCallback } from "react";
import { useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { useUiStore } from "@/stores/useUiStore";

export interface SavedSearch {
  id: number;
  name: string;
  query: string;
}

/** Mail's saved searches (the folder list), the chat list's saved filters (chips) or Files' saved views (its sidebar). */
export type SavedSearchKind = "mail" | "chat" | "files";

const keyOf = (kind: SavedSearchKind) => (kind === "mail" ? ["saved-searches"] : ["saved-searches", kind]);
const suffix = (kind: SavedSearchKind) => (kind === "mail" ? "" : `?kind=${kind}`);

/** Searches kept under a name in the folder list, or chat filters as chips (stored on the server). */
export function useSavedSearches(kind: SavedSearchKind = "mail") {
  return useQuery({ queryKey: keyOf(kind), queryFn: () => apiGet<SavedSearch[]>(`/search/saved${suffix(kind)}`), staleTime: 60_000 });
}

export function useSaveSearch(kind: SavedSearchKind = "mail") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (s: { name?: string; query: string }) => apiPost<SavedSearch[]>(`/search/saved${suffix(kind)}`, s),
    onSuccess: (list) => queryClient.setQueryData(keyOf(kind), list),
  });
}

/**
 * An inbox section made of a saved search lists what the server finds for
 * it (lib/inboxSections): a changed or deleted search lists the inbox again.
 */
function refreshSearchSections(queryClient: QueryClient, kind: SavedSearchKind) {
  if (kind !== "mail" || !useUiStore.getState().inboxView?.sections.some((s) => s.kind === "search")) return;
  void queryClient.invalidateQueries({ queryKey: ["messages", "INBOX"] });
}

export function useUpdateSavedSearch(kind: SavedSearchKind = "mail") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ...body }: { id: number; name?: string; query?: string }) =>
      apiPut<SavedSearch[]>(`/search/saved/${id}${suffix(kind)}`, body),
    onSuccess: (list) => {
      queryClient.setQueryData(keyOf(kind), list);
      refreshSearchSections(queryClient, kind);
    },
  });
}

export function useDeleteSavedSearch(kind: SavedSearchKind = "mail") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) => apiDelete<SavedSearch[]>(`/search/saved/${id}${suffix(kind)}`),
    onMutate: (id) =>
      queryClient.setQueryData<SavedSearch[]>(keyOf(kind), (old) => (old ?? []).filter((s) => s.id !== id)),
    onSuccess: (list) => {
      queryClient.setQueryData(keyOf(kind), list);
      refreshSearchSections(queryClient, kind);
    },
  });
}

/** Run a saved search: the search field shows it and the list shows its results. */
export function useRunSavedSearch() {
  return useCallback((query: string) => {
    const ui = useUiStore.getState();
    ui.setActiveTag(null);
    ui.setSearchQuery(query);
    ui.setSearchActive(true);
    ui.setMobileSearchOpen(true);
    ui.setMobilePanelView("list");
  }, []);
}
