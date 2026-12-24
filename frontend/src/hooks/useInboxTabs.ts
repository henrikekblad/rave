"use client";

import { useCallback, useEffect } from "react";
import { useMutation, useQuery, useQueryClient, type InfiniteData } from "@tanstack/react-query";
import { toast } from "sonner";

import { apiGet, apiPost } from "@/lib/api";
import { resolveFolderId } from "@/lib/folders";
import { translate } from "@/lib/i18n";
import { folderTabsKey, shownListKey } from "@/lib/messageLists";
import { shownTabs, type InboxTab } from "@/lib/inboxTabs";
import { rememberUndo } from "@/lib/shortcuts/handlers";
import { useFolders } from "@/hooks/useFolders";
import { useUiStore } from "@/stores/useUiStore";
import type { InboxTabsResponse } from "@/types/generated/InboxTabsResponse";
import type { MoveToTabResponse } from "@/types/generated/MoveToTabResponse";
import type { MoveToTabUndo } from "@/types/generated/MoveToTabUndo";
import type { MessagesResponse } from "@/types/message";

/** How often the counts are asked for again while older mail is still being sorted into tabs. */
const UNCLASSIFIED_REFETCH_MS = 15_000;

/**
 * The inbox tabs of `folder` with their unread counts (of the account shown,
 * with the per-account inbox), while the split inbox is on. Under the
 * folder's ["messages", folder] key, so a move, a delete or a WebSocket event
 * for the folder refreshes the counts too. A folder other than the inbox that
 * the server says has tabs (a connected account's own inbox) is remembered,
 * so its list asks for a tab.
 */
export function useInboxTabCounts(folder: string | null) {
  const queryClient = useQueryClient();
  const foldersLoaded = !!useFolders().data;
  const on = useUiStore((s) => s.inboxTabs !== null);
  const source = useUiStore((s) => s.activeSource);
  const query = useQuery({
    queryKey: folderTabsKey(folder ?? "", source),
    queryFn: () => {
      const id = encodeURIComponent(resolveFolderId(queryClient, folder ?? ""));
      return apiGet<InboxTabsResponse>(`/folders/${id}/tabs${source ? `?source=${encodeURIComponent(source)}` : ""}`);
    },
    enabled: on && !!folder && foldersLoaded,
    refetchInterval: (q) => ((q.state.data?.unclassified ?? 0) > 0 ? UNCLASSIFIED_REFETCH_MS : false),
  });
  const shown = query.data?.shown;
  useEffect(() => {
    if (folder && shown !== undefined) useUiStore.getState().setTabFolder(folder, shown);
  }, [folder, shown]);
  return query;
}

/** The tabs the open folder shows (Primary first), or none. */
export function useShownTabs(): InboxTab[] {
  const tabs = useUiStore((s) => s.inboxTabs);
  const folder = useUiStore((s) => s.activeFolder);
  const tabFolders = useUiStore((s) => s.tabFolders);
  const year = useUiStore((s) => s.activeYear);
  return year === null ? shownTabs(tabs, folder, tabFolders) : [];
}

interface MoveArgs {
  folder: string;
  uids: number[];
  tab: InboxTab;
  onlyMessage?: boolean;
}

/**
 * Put messages in an inbox tab. By default their senders learn it: the
 * sender's other mail follows now and later. The toast offers Undo and, after
 * a sender move, "Only this message" (the sender's rule undone, just these
 * messages moved). The rows leave the tab shown at once.
 */
export function useMoveToTab(): (args: MoveArgs) => void {
  const queryClient = useQueryClient();
  const move = useMutation({
    mutationFn: ({ folder, uids, tab, onlyMessage }: MoveArgs) =>
      apiPost<MoveToTabResponse>("/inbox-tabs/move", {
        folder_id: resolveFolderId(queryClient, folder),
        uids,
        tab,
        only_message: onlyMessage === true,
      }),
    onMutate: ({ folder, uids, tab }) => {
      const key = shownListKey(folder);
      const shownTab = useUiStore.getState().activeTab ?? "primary";
      if (useUiStore.getState().activeFolder !== folder || shownTab === tab) return;
      queryClient.setQueryData<InfiniteData<MessagesResponse>>(key, (old) =>
        old?.pages
          ? {
              ...old,
              pages: old.pages.map((page) => ({
                ...page,
                messages: page.messages.filter((m) => !uids.includes(m.uid)),
                total_count: Math.max(0, page.total_count - page.messages.filter((m) => uids.includes(m.uid)).length),
              })),
            }
          : old,
      );
    },
    onSettled: (_data, _err, { folder }) => {
      void queryClient.invalidateQueries({ queryKey: ["messages", folder] });
    },
  });
  const undo = useMutation({
    mutationFn: (before: MoveToTabUndo) => apiPost<{ status: string }>("/inbox-tabs/undo", before as unknown as Record<string, unknown>),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: ["messages"] });
    },
  });
  const { mutateAsync: moveAsync } = move;
  const { mutateAsync: undoAsync } = undo;

  const run = useCallback(
    (args: MoveArgs) => {
      const t = translate("inboxTabs");
      const tabName = t(args.tab);
      void moveAsync(args).then(
        (res) => {
          const back = () =>
            void undoAsync(res.undo).catch((e: Error) => toast.error(t("undoFailed", { error: e.message })));
          rememberUndo(back);
          const sender = res.senders.length === 1 ? res.senders[0] : null;
          const message = res.senders.length === 0
            ? t("moved", { count: res.moved, tab: tabName })
            : sender
              ? t("movedSender", { sender, tab: tabName })
              : t("movedSenders", { count: res.senders.length, tab: tabName });
          toast(message, {
            duration: 8000,
            action: { label: translate("common")("undo"), onClick: back },
            cancel:
              res.senders.length > 0
                ? {
                    label: t("onlyThisMessage"),
                    onClick: () =>
                      void undoAsync(res.undo)
                        .then(() => moveAsync({ ...args, onlyMessage: true }))
                        .then(
                          (again) => {
                            rememberUndo(() => void undoAsync(again.undo));
                            toast(t("moved", { count: again.moved, tab: tabName }));
                          },
                          (e: Error) => toast.error(t("moveFailed", { error: e.message })),
                        ),
                  }
                : undefined,
          });
        },
        (e: Error) => toast.error(t("moveFailed", { error: e.message })),
      );
    },
    [moveAsync, undoAsync],
  );
  return run;
}
