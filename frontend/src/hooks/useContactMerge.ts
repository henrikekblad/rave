"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { CHAT_LINKS_KEY } from "@/hooks/useChatLinks";
import type { Contact, ContactMerge, DuplicatesView, MergeFields, PhoneCountry } from "@/types/contact";

/** The duplicates (Contacts → Duplicates), with the dismissed pairs. */
export function useDuplicates(enabled = true) {
  return useQuery({
    queryKey: ["contact-duplicates"],
    queryFn: () => apiGet<DuplicatesView>("/contacts/duplicates"),
    enabled,
  });
}

/** How many groups look like duplicates (the Duplicates button's badge). */
export function useDuplicateCount() {
  return useQuery({
    queryKey: ["contact-duplicates", "count"],
    queryFn: () => apiGet<{ likely?: number; possible?: number }>("/contacts/duplicates?count=1"),
    staleTime: 60 * 1000,
    select: (d) => ({ likely: d.likely ?? 0, possible: d.possible ?? 0 }),
  });
}

/** The merges of the last 30 days, newest first. */
export function useContactMerges(enabled = true) {
  return useQuery({
    queryKey: ["contact-merges"],
    queryFn: async () => (await apiGet<{ merges: ContactMerge[] }>("/contacts/merges")).merges ?? [],
    enabled,
  });
}

/** After a merge, an undo or a dismissal: the contacts and everything made of them again. */
function useReload() {
  const queryClient = useQueryClient();
  return () => {
    for (const key of ["contacts", "contacts-all-for-autocomplete", "contact-duplicates", "contact-merges", "contact-groups", "contact-group-members", "contact-photos"]) {
      queryClient.invalidateQueries({ queryKey: [key] });
    }
    // Chat names of people linked to a merged contact.
    queryClient.invalidateQueries({ queryKey: CHAT_LINKS_KEY });
    queryClient.invalidateQueries({ queryKey: ["chat", "rooms"] });
  };
}

/** Not duplicates (`on`), or that undone. */
export function useDismissDuplicates() {
  const reload = useReload();
  return useMutation({
    mutationFn: ({ members, on }: { members: string[]; on: boolean }) =>
      on ? apiPost("/contacts/duplicates/dismiss", { members }) : apiDelete("/contacts/duplicates/dismiss", { members }),
    onSettled: reload,
  });
}

export type MergeRequest = { members: string[]; survivor: string; token: string; fields?: MergeFields };
export type MergeResult = { id: number; survivor: Contact; removed: string[] };

export function useMergeContacts() {
  const reload = useReload();
  return useMutation({
    mutationFn: (req: MergeRequest) => apiPost<MergeResult>("/contacts/merge", req as unknown as Record<string, unknown>),
    onSettled: reload,
  });
}

export type MergeAllResult = {
  batch: string;
  results: { members: string[]; id?: number; survivor?: Contact; error?: string }[];
};

/** Merge all likely: each group merged (and logged) on its own. */
export function useMergeAll() {
  const reload = useReload();
  return useMutation({
    mutationFn: (groups: { members: string[]; token: string }[]) => apiPost<MergeAllResult>("/contacts/merge/all", { groups }),
    onSettled: reload,
  });
}

/** Undo a merge; `mode` when the contact that stayed was changed after it. */
export function useUndoMerge() {
  const reload = useReload();
  return useMutation({
    mutationFn: ({ id, mode }: { id: number; mode?: "keep" | "restore" }) =>
      apiPost<{ survivor: Contact | null; restored: string[] }>(`/contacts/merges/${id}/undo`, mode ? { mode } : {}),
    onSettled: reload,
  });
}

/** Settings → Contacts: the default country calling code for phone numbers. */
export function useContactSettings() {
  return useQuery({
    queryKey: ["contact-settings"],
    queryFn: () => apiGet<{ phone_country: PhoneCountry }>("/contacts/settings"),
  });
}

export function useUpdateContactSettings() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (phone_country: string | null) => apiPut<{ phone_country: PhoneCountry }>("/contacts/settings", { phone_country }),
    onSuccess: (data) => {
      queryClient.setQueryData(["contact-settings"], data);
      queryClient.invalidateQueries({ queryKey: ["contact-duplicates"] });
    },
  });
}
