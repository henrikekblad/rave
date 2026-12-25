"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost } from "@/lib/api";
import type { SmimeIdentity } from "@/types/generated/SmimeIdentity";
import type { SmimeIdentityRecord } from "@/types/generated/SmimeIdentityRecord";

export const smimeKeys = {
  identities: ["smime-identities"] as const,
  identity: (id: string) => ["smime-identities", id] as const,
};

/** The user's own S/MIME certificates (no keys). */
export function useSmimeIdentities({ enabled = true }: { enabled?: boolean } = {}) {
  return useQuery({
    queryKey: smimeKeys.identities,
    queryFn: () => apiGet<SmimeIdentity[]>("/smime/identities"),
    enabled,
  });
}

/** One own certificate with its sealed key, fetched when it is to be used. */
export function fetchSmimeIdentity(id: string): Promise<SmimeIdentityRecord> {
  return apiGet<SmimeIdentityRecord>(`/smime/identities/${encodeURIComponent(id)}`);
}

export interface StoreSmimeIdentity {
  id: string;
  certificate: string;
  chain: string[];
  private_key_enc: string;
  identity_id?: number | null;
}

export function useStoreSmimeIdentity() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (params: StoreSmimeIdentity) => apiPost<SmimeIdentity>("/smime/identities", params as unknown as Record<string, unknown>),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: smimeKeys.identities }),
  });
}

export function useDeleteSmimeIdentity() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => apiDelete<{ status: string }>(`/smime/identities/${encodeURIComponent(id)}`),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: smimeKeys.identities }),
  });
}
