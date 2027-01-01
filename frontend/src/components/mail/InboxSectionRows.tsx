"use client";

import { ChevronDown, ChevronRight } from "lucide-react";
import { useTags } from "@/hooks/useTags";
import { useSavedSearches } from "@/hooks/useSavedSearches";
import { sourceLabel, useFolderSources } from "@/hooks/useFolderSources";
import { useUiStore } from "@/stores/useUiStore";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { InboxSectionSetting, ListSection } from "@/lib/inboxSections";

/** A line of the list that heads an inbox section, or ends one. */
export function sectionRowHeight(mobile: boolean): number {
  return mobile ? 40 : 32;
}

/**
 * The name of a section of the type Sections: its own, else its search's,
 * tag's or account's. `accounts`: the inbox's accounts are asked for (only
 * where an account's section has no name of its own).
 */
function useSectionSettingTitle(accounts = true): (setting: InboxSectionSetting) => string {
  const { data: tags } = useTags();
  const { data: searches } = useSavedSearches();
  const { data: sources } = useFolderSources("INBOX", accounts);
  const t = useTranslations("folderTree");
  return (setting) => {
    if (setting.name) return setting.name;
    if (setting.kind === "tag") return tags?.tags.find((x) => x.id === setting.id)?.name ?? "…";
    if (setting.kind === "search") return searches?.find((x) => String(x.id) === setting.id)?.name ?? "…";
    return sourceLabel(setting.id, sources, t("otherMail")) ?? "…";
  };
}

/** A section's title. */
function useSectionTitle(section: ListSection): string {
  const t = useTranslations("mailList");
  const title = section.title;
  const setting = title.kind === "setting" ? title.setting : null;
  const settingTitle = useSectionSettingTitle(setting?.kind === "account" && !setting.name);
  if (setting) return settingTitle(setting);
  if (title.kind === "unread") return t("sectionUnread");
  if (title.kind === "starred") return t("sectionStarred");
  return t("sectionRest");
}

/** The head of an inbox section: its title and count; a click folds it or unfolds it. */
export function InboxSectionHeader({
  sectionKey,
  section,
  total,
  collapsed,
  countsConversations,
}: {
  sectionKey: string;
  section: ListSection;
  total: number;
  collapsed: boolean;
  countsConversations: boolean;
}) {
  const t = useTranslations("mailList");
  const title = useSectionTitle(section);
  const Chevron = collapsed ? ChevronRight : ChevronDown;
  return (
    <button
      type="button"
      data-testid="inbox-section-header"
      data-section={sectionKey}
      aria-expanded={!collapsed}
      onClick={() => useUiStore.getState().toggleSectionCollapsed(sectionKey)}
      className="flex h-full w-full items-center gap-1.5 border-b border-border bg-muted/40 px-3 text-left text-xs font-semibold text-muted-foreground hover:bg-muted/70"
    >
      <Chevron className="size-3.5 shrink-0" />
      <span className="truncate">{title}</span>
      <span className="ml-auto shrink-0 font-normal tabular-nums">
        {t(countsConversations ? "conversationCount" : "messageCount", { count: total })}
      </span>
    </button>
  );
}

/** The end of a section with more rows on the server: they load when it comes into view, or on a click. */
export function InboxSectionMore({ loading, onMore }: { loading: boolean; onMore: () => void }) {
  const t = useTranslations("mailList");
  return (
    <div className="flex h-full items-center justify-center border-b border-border/60">
      <button
        type="button"
        data-testid="inbox-section-more"
        disabled={loading}
        onClick={onMore}
        className={cn("rounded px-2 py-1 text-xs text-primary hover:bg-accent", loading && "text-muted-foreground")}
      >
        {loading ? t("loadingMore") : t("sectionShowMore")}
      </button>
    </div>
  );
}

/** An unfolded section without mail. */
export function InboxSectionEmpty() {
  const t = useTranslations("mailList");
  return (
    <div data-testid="inbox-section-empty" className="flex h-full items-center border-b border-border/60 px-8 text-xs text-muted-foreground">
      {t("sectionEmpty")}
    </div>
  );
}
