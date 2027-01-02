"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { adminCall } from "@/hooks/useAdmin";
import { translateKeys } from "@/hooks/useTranslate";
import { apiDelete, apiGet } from "@/lib/api";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { formatSize } from "../format";
import { SettingsRow, SettingsSection, StatusBadge } from "../SettingsUi";

/** `GET /api/admin/translate` (backend routes/translate.rs). */
interface TranslateAdmin {
  engine: "bergamot" | "libretranslate" | null;
  cache_files: number;
  cache_bytes: number;
  cache_limit: number;
  server: string | null;
}

/**
 * Administration → Translation: which engine translates messages
 * (TRANSLATE_ENABLED, TRANSLATE_URL), and Mozilla's language models the
 * server keeps (TRANSLATE_CACHE_MB), which can be removed: they are
 * downloaded again when someone translates.
 */
export function TranslationAdmin() {
  const t = useTranslations("settings.admin");
  const queryClient = useQueryClient();
  const { data } = useQuery({
    queryKey: translateKeys.admin,
    queryFn: () => adminCall(() => apiGet<TranslateAdmin>("/admin/translate")),
    retry: false,
  });
  const clear = useMutation({
    mutationFn: () => adminCall(() => apiDelete("/admin/translate/cache")),
    onSuccess: () => toast.success(t("translationCleared")),
    onError: (e) => toast.error(errorMessage(e)),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: translateKeys.admin }),
  });
  if (!data) return null;

  const engine =
    data.engine === "bergamot"
      ? { text: t("translationBergamot"), badge: t("translationBadgeBergamot"), tone: "ok" as const }
      : data.engine === "libretranslate"
        ? { text: t("translationLibre", { server: data.server ?? "" }), badge: t("translationBadgeLibre"), tone: "ok" as const }
        : { text: t("translationOffDetail"), badge: t("translationBadgeOff"), tone: "muted" as const };

  return (
    <SettingsSection id="setting-admin-translate" title={t("translation")}>
      <SettingsRow label={t("translationEngine")} description={engine.text}>
        <StatusBadge tone={engine.tone}>{engine.badge}</StatusBadge>
      </SettingsRow>
      <SettingsRow
        label={t("translationModels")}
        description={t("translationModelsDetail", {
          size: formatSize(data.cache_bytes),
          limit: formatSize(data.cache_limit),
          count: data.cache_files,
        })}
      >
        <Button variant="outline" size="sm" onClick={() => clear.mutate()} disabled={clear.isPending || data.cache_files === 0}>
          <Trash2 className="size-4" />
          {t("translationClear")}
        </Button>
      </SettingsRow>
    </SettingsSection>
  );
}
