"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiBytes, apiDelete, apiGet, apiLinkUrl, apiPostBytes } from "@/lib/api";
import type { PdfSignature } from "@/types/generated/PdfSignature";

/** Signatures kept for signing PDFs (#265, backend crates/prefs/src/pdf_signatures.rs). */
export const pdfSignatureKeys = {
  list: ["pdf-signatures"] as const,
};

export type SignatureKind = "signature" | "initials";
export type SignatureSource = "drawn" | "typed";

type ListResponse = { signatures: PdfSignature[] };

/** The user's kept signatures and initials, the newest first. */
export function usePdfSignatures(enabled = true) {
  return useQuery({
    queryKey: pdfSignatureKeys.list,
    queryFn: async () => (await apiGet<ListResponse>("/pdf-signatures")).signatures,
    enabled,
    staleTime: 60_000,
  });
}

/** The address of a kept signature's PNG (for an `<img>`). */
export function pdfSignatureImageUrl(id: number): string {
  return apiLinkUrl(`/pdf-signatures/${id}/image`);
}

/** A kept signature's PNG bytes, to stamp. */
export async function fetchPdfSignaturePng(id: number): Promise<Uint8Array> {
  return new Uint8Array((await apiBytes(`/pdf-signatures/${id}/image`)).bytes);
}

/** Keep a signature (its PNG) for next time. */
export function useKeepPdfSignature() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ kind, source, png }: { kind: SignatureKind; source: SignatureSource; png: Blob }) =>
      apiPostBytes<PdfSignature>(`/pdf-signatures?kind=${kind}&source=${source}`, png, "image/png"),
    onSuccess: (saved) => qc.setQueryData<PdfSignature[]>(pdfSignatureKeys.list, (old) => [saved, ...(old ?? []).filter((s) => s.id !== saved.id)]),
  });
}

/** Remove a kept signature. */
export function useRemovePdfSignature() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: async (id: number) => (await apiDelete<ListResponse>(`/pdf-signatures/${id}`)).signatures,
    onSuccess: (left) => qc.setQueryData(pdfSignatureKeys.list, left),
  });
}
