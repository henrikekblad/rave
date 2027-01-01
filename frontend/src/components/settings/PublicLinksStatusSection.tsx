"use client";

import type { ReactNode } from "react";
import { LOCAL_LINK_DOCS_URL } from "@/components/shared/LocalLinkNote";
import type { PublicLinksStatus } from "@/hooks/useStatus";
import { useTranslations } from "@/lib/i18n";
import { SettingsRow, SettingsSection, StatusBadge } from "./SettingsUi";

/**
 * Administrators: the links for people outside (booking pages, polls, share
 * links, invitations to people outside Rave) point to an address that looks
 * internal (backend `AppConfig::address_looks_internal`), so nobody outside
 * the network or VPN can open them. Nothing when both look fine.
 */
export function PublicLinksStatusSection({ links }: { links: PublicLinksStatus }) {
  const t = useTranslations("settings.status");
  if (!links.local && !links.external_local) return null;
  const docs = (chunks: ReactNode) => (
    <a href={LOCAL_LINK_DOCS_URL} target="_blank" rel="noopener noreferrer" className="underline">
      {chunks}
    </a>
  );
  return (
    <SettingsSection id="setting-public-links-status" title={t("publicLinks")} description={t.rich("publicLinksDescription", { link: docs })}>
      {links.local && links.url && (
        <SettingsRow label={t("publicLinksRave")} description={t("publicLinksRaveDetail", { url: links.url })}>
          <StatusBadge tone="warn">{t("publicLinksLocal")}</StatusBadge>
        </SettingsRow>
      )}
      {links.external_local && links.external_url && (
        <SettingsRow label={t("publicLinksExternal")} description={t("publicLinksExternalDetail", { url: links.external_url })}>
          <StatusBadge tone="warn">{t("publicLinksLocal")}</StatusBadge>
        </SettingsRow>
      )}
    </SettingsSection>
  );
}
