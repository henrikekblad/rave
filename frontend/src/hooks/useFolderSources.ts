"use client";

import { useMemo } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";

import { apiGet } from "@/lib/api";
import { resolveFolderId } from "@/lib/folders";
import { folderSourcesKey, withYear, type ListScope } from "@/lib/messageLists";
import { listTab } from "@/lib/inboxTabs";
import { useFolders } from "@/hooks/useFolders";
import { useUiStore } from "@/stores/useUiStore";
import { useTranslations } from "@/lib/i18n";
import { formatFolderName } from "@/components/mail/FolderTree";
import { accountLabels } from "@/components/settings/accounts/model";
import type { FolderSourcesResponse } from "@/types/generated/FolderSourcesResponse";

/** How often the counts are asked for again while older mail's accounts are still being filled in. */
const UNKNOWN_REFETCH_MS = 15_000;

/**
 * Per-account inbox: the connected accounts whose mail is delivered into
 * `folder`, each with its unread messages there, and the unread mail that
 * arrived directly. Under the folder's ["messages", folder] key, so a move,
 * a delete or a WebSocket event for the folder refreshes the counts too.
 */
export function useFolderSources(folder: string | null, enabled: boolean) {
  const queryClient = useQueryClient();
  const foldersLoaded = !!useFolders().data;
  return useQuery({
    queryKey: folderSourcesKey(folder ?? ""),
    queryFn: () =>
      apiGet<FolderSourcesResponse>(`/folders/${encodeURIComponent(resolveFolderId(queryClient, folder ?? ""))}/sources`),
    enabled: enabled && !!folder && foldersLoaded,
    refetchInterval: (query) => ((query.state.data?.unknown ?? 0) > 0 ? UNKNOWN_REFETCH_MS : false),
  });
}

/** The part of the open folder shown: year, account, quick filters, inbox tab. */
export function useListScope(): ListScope {
  const year = useUiStore((s) => s.activeYear);
  const source = useUiStore((s) => s.activeSource);
  const filters = useUiStore((s) => s.listFilters);
  const tab = useUiStore((s) => (s.activeYear === null ? listTab(s.inboxTabs, s.activeFolder, s.tabFolders, s.activeTab) : null));
  const assigned = useUiStore((s) => s.listAssigned);
  return useMemo(() => ({ year, source, filters, tab, assigned }), [year, source, filters, tab, assigned]);
}

/**
 * A source's name as the inbox's per-account entries show it (the account's
 * name, its address when another account goes by the same name), or `other`
 * ("Other") for the mailbox's own mail.
 */
export function sourceLabel(source: string, data: FolderSourcesResponse | undefined, other: string): string | null {
  if (source === "direct") return other;
  const account = data?.accounts.find((a) => String(a.id) === source);
  return data && account ? accountLabels(data.accounts)(account) : null;
}

/** The open folder's title with the year or account shown: "Archive · 2025", "Inbox · Gmail". */
export function useListTitle(): string {
  const folder = useUiStore((s) => s.activeFolder);
  const year = useUiStore((s) => s.activeYear);
  const source = useUiStore((s) => s.activeSource);
  const t = useTranslations("folderTree");
  const { data } = useFolderSources(folder, source !== null);
  const title = withYear(formatFolderName(folder), year);
  const label = source === null ? null : sourceLabel(source, data, t("otherMail"));
  return label ? `${title} · ${label}` : title;
}
