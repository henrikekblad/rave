"use client";

import { X } from "lucide-react";
import { Switch } from "@/components/ui/switch";
import { useDisplayPreferences, useUpdateDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { useServerCapability } from "@/hooks/usePgp";
import { useTranslateInfo } from "@/hooks/useTranslate";
import { useLocale, useTranslations } from "@/lib/i18n";
import { languageName, neverWith, parseNever, sourceLanguages } from "@/lib/translate/languages";
import { SettingsRow, SettingsSection, selectClass } from "./SettingsUi";

/**
 * Settings → Reading → Translation: whether the reading pane offers to
 * translate messages in other languages, and the languages it never offers
 * ("Never for …" in a message). Only where the server translates.
 */
export function TranslationSection() {
  const t = useTranslations("settings.reading");
  const locale = useLocale();
  const available = useServerCapability("translate", false);
  const { data: prefs } = useDisplayPreferences();
  const update = useUpdateDisplayPreferences();
  const info = useTranslateInfo(available).data;
  if (!available || !prefs) return null;

  const never = parseNever(prefs.translate_never);
  const addable = info ? sourceLanguages(info.pairs, locale, info.engine === "bergamot").filter((l) => !never.includes(l)) : [];
  const setNever = (code: string, on: boolean) => update.mutate({ translate_never: neverWith(prefs.translate_never, code, on) });

  return (
    <SettingsSection title={t("translation")}>
      <SettingsRow
        id="setting-translate"
        label={t("translateOffer")}
        description={info?.engine === "libretranslate" ? t("translateOfferLibre") : t("translateOfferBergamot")}
      >
        <Switch
          aria-label={t("translateOffer")}
          checked={prefs.translate_offer !== false}
          onChange={(on) => update.mutate({ translate_offer: on })}
        />
      </SettingsRow>
      <div>
        <SettingsRow id="setting-translate-never" label={t("translateNever")} description={t("translateNeverDescription")}>
          {addable.length > 0 && (
            <select
              aria-label={t("translateNeverAdd")}
              value=""
              onChange={(e) => e.target.value && setNever(e.target.value, true)}
              className={selectClass}
            >
              <option value="">{t("translateNeverAdd")}</option>
              {addable.map((code) => (
                <option key={code} value={code}>
                  {languageName(code, locale, true)}
                </option>
              ))}
            </select>
          )}
        </SettingsRow>
        <div className="-mt-2 flex flex-wrap gap-2 px-4 pb-4" data-testid="translate-never-list">
          {never.length === 0 ? (
            <span className="text-xs text-muted-foreground">{t("translateNeverNone")}</span>
          ) : (
            never.map((code) => (
              <span key={code} className="inline-flex items-center gap-1 rounded-full border border-border px-2 py-0.5 text-xs">
                {languageName(code, locale, true)}
                <button
                  type="button"
                  aria-label={t("translateNeverRemove", { language: languageName(code, locale) })}
                  onClick={() => setNever(code, false)}
                  className="rounded-full p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground"
                >
                  <X className="size-3" />
                </button>
              </span>
            ))
          )}
        </div>
      </div>
    </SettingsSection>
  );
}
