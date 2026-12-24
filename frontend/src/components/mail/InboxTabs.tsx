"use client";

import { Inbox, Info, MessagesSquare, Tag, Users } from "lucide-react";

import { useInboxTabCounts, useShownTabs } from "@/hooks/useInboxTabs";
import { useTranslations } from "@/lib/i18n";
import { listTab, type InboxTab } from "@/lib/inboxTabs";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";

export const TAB_ICONS: Record<InboxTab, typeof Inbox> = {
  primary: Inbox,
  promotions: Tag,
  social: Users,
  updates: Info,
  forums: MessagesSquare,
};

/**
 * The split inbox's tabs above the message list (Primary and the ones chosen
 * in Settings → Reading), each with its unread count. One row: a tab strip on
 * wider screens; on a phone a compact row that scrolls sideways, like the
 * quick filter chips (no swiping between tabs: sideways swipes belong to the
 * rows). Nothing when the folder shows no tabs.
 */
export function InboxTabs() {
  const t = useTranslations("inboxTabs");
  const folder = useUiStore((s) => s.activeFolder);
  const active = useUiStore((s) => listTab(s.inboxTabs, s.activeFolder, s.tabFolders, s.activeTab));
  const setActiveTab = useUiStore((s) => s.setActiveTab);
  const shown = useShownTabs();
  const { data } = useInboxTabCounts(folder);
  if (shown.length === 0) return null;
  const unread = (tab: InboxTab) => data?.tabs.find((c) => c.tab === tab)?.unread ?? 0;
  const sorting = data?.unclassified ?? 0;

  return (
    <div
      role="tablist"
      aria-label={t("label")}
      data-testid="inbox-tabs"
      className="flex shrink-0 items-stretch overflow-x-auto border-b border-border px-1 [scrollbar-width:none] md:px-2"
    >
      {shown.map((tab) => {
        const Icon = TAB_ICONS[tab];
        const on = tab === active;
        const n = unread(tab);
        return (
          <button
            key={tab}
            type="button"
            role="tab"
            aria-selected={on}
            data-tab={tab}
            onClick={() => setActiveTab(tab)}
            title={n > 0 ? t("tabUnread", { tab: t(tab), count: n }) : t(tab)}
            className={cn(
              "relative inline-flex shrink-0 items-center gap-1.5 border-b-2 px-3 py-1.5 text-xs font-medium transition-colors md:min-w-[8rem] md:py-2 md:text-sm",
              on ? "border-primary text-primary" : "border-transparent text-muted-foreground hover:bg-accent hover:text-foreground",
            )}
          >
            <Icon className="size-3.5 shrink-0 md:size-4" aria-hidden />
            <span>{t(tab)}</span>
            {n > 0 && (
              <span
                aria-hidden
                className={cn(
                  "rounded-full px-1.5 text-[11px] tabular-nums leading-4",
                  on ? "bg-primary text-primary-foreground" : "bg-muted text-foreground",
                )}
              >
                {n > 999 ? "999+" : n}
              </span>
            )}
          </button>
        );
      })}
      {sorting > 0 && (
        <span className="ml-auto shrink-0 self-center whitespace-nowrap px-3 text-xs text-muted-foreground" data-testid="inbox-tabs-sorting">
          {t("sorting", { count: sorting })}
        </span>
      )}
    </div>
  );
}
