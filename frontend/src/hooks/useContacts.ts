"use client";

import { useInfiniteQuery, useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { apiGet, apiPost, apiPostFormData, apiDelete } from "@/lib/api";
import { errorMessage } from "@/lib/apiErrors";
import type { Contact, ContactBook, ContactInput, ContactsResponse } from "@/types/contact";

const PAGE_SIZE = 30;

export function useContacts(search?: string) {
  return useInfiniteQuery({
    queryKey: ["contacts", search ?? ""],
    queryFn: ({ pageParam = 0 }) => {
      const params = new URLSearchParams();
      if (search) params.set("q", search);
      params.set("limit", String(PAGE_SIZE));
      params.set("offset", String(pageParam));
      return apiGet<ContactsResponse>(`/contacts?${params.toString()}`);
    },
    initialPageParam: 0,
    getNextPageParam: (lastPage, allPages) => {
      const loaded = allPages.reduce((n, p) => n + p.contacts.length, 0);
      return loaded < lastPage.total_count ? loaded : undefined;
    },
  });
}

/** Reload the lists after a write; a refused write (an address book's
 * server said no, or the contact changed there) shown, and the lists
 * reloaded too, since the server's copy may have been fetched. */
function useContactWrite() {
  const queryClient = useQueryClient();
  return {
    onError: (err: unknown) => toast.error(errorMessage(err)),
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: ["contacts"] });
      queryClient.invalidateQueries({ queryKey: ["contacts-all-for-autocomplete"] });
      queryClient.invalidateQueries({ queryKey: ["calendar-caldav"] });
    },
  };
}

export function useCreateContact() {
  const write = useContactWrite();
  return useMutation({
    mutationFn: (body: ContactInput & { is_favorite?: boolean }) => apiPost<Contact>("/contacts", body as Record<string, unknown>),
    ...write,
  });
}

export function useUpdateContact() {
  const write = useContactWrite();
  return useMutation({
    mutationFn: (body: ContactInput & { id: string; is_favorite?: boolean; source?: string }) =>
      apiPost<Contact>("/contacts", body as Record<string, unknown>),
    ...write,
  });
}

export function useDeleteContact() {
  const write = useContactWrite();
  return useMutation({
    mutationFn: (id: string) => apiDelete(`/contacts/${id}`),
    ...write,
  });
}

/** Address books of calendar & contacts accounts with Contacts on (`can_write`: new contacts can go there). */
export function useContactBooks(enabled = true) {
  return useQuery({
    queryKey: ["contact-books"],
    queryFn: async () => (await apiGet<{ books: ContactBook[] }>("/contacts/books")).books,
    enabled,
    staleTime: 60 * 1000,
  });
}

export function useImportContacts() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (file: File) => {
      const formData = new FormData();
      formData.append("file", file);
      return apiPostFormData<{ created: number; updated: number; skipped: number }>(
        "/contacts/import",
        formData,
      );
    },
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["contacts"] });
      queryClient.invalidateQueries({ queryKey: ["contacts-all-for-autocomplete"] });
    },
  });
}

export function useAutocomplete(query: string) {
  return useQuery({
    queryKey: ["contacts-autocomplete", query],
    queryFn: async () => {
      const res = await apiGet<{ suggestions: { email: string; name: string }[] }>(
        `/contacts/autocomplete?q=${encodeURIComponent(query)}&limit=10`,
      );
      return res.suggestions;
    },
    enabled: query.length >= 2,
  });
}

/** Whether this address is in the address book (from the autocomplete list, fetched once). */
export function useIsContact(email: string): boolean {
  const { data } = useQuery({
    queryKey: ["contacts-all-for-autocomplete"],
    queryFn: () =>
      apiGet<{ suggestions: { email: string; source?: string }[] }>("/contacts/autocomplete/all"),
    staleTime: 5 * 60 * 1000,
  });
  const lower = email.toLowerCase();
  return !!data?.suggestions.some((s) => s.source === "contact" && s.email.toLowerCase() === lower);
}
