"use client";

import { useQuery } from "@tanstack/react-query";
import { apiGet } from "@/lib/api";
import type { TranslateInfo } from "@/lib/translate/engine";

/** Translating messages (backend routes/translate.rs). */
export const translateKeys = {
  info: ["translate", "info"] as const,
  admin: ["admin", "translate"] as const,
};

/** The engine and the language pairs it has; only asked when `enabled`. */
export function useTranslateInfo(enabled: boolean) {
  return useQuery({
    queryKey: translateKeys.info,
    queryFn: () => apiGet<TranslateInfo>("/translate"),
    enabled,
    staleTime: 10 * 60_000,
    retry: false,
  });
}
