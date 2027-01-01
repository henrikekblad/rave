"use client";

import { useMemo } from "react";
import { useMessages } from "@/hooks/useMessages";
import { useTagMessages, useTags } from "@/hooks/useTags";
import { useListScope } from "@/hooks/useFolderSources";
import { useUiStore } from "@/stores/useUiStore";
import type { MessageHeader } from "@/types/message";

/**
 * The rows the message list shows and the state of their loading: the open
 * folder's list (its year, account, quick filters, inbox tab), or a tag's.
 */
export interface MessageListData {
  /** A tag's list (every folder), not a folder's. */
  isTagView: boolean;
  /** The tag's name for the header, once the tags have loaded. */
  activeTagName: string | undefined;
  messages: MessageHeader[];
  /** The folder's list has data (the previous one's while a new one loads). */
  hasData: boolean;
  isLoading: boolean;
  isFetching: boolean;
  isError: boolean;
  refetch: () => Promise<unknown>;
  fetchNextPage: () => unknown;
  hasNextPage: boolean;
  isFetchingNextPage: boolean;
  /** A next page may be asked for now (see below). */
  canFetchNextPage: boolean;
  totalCount: number;
  isSyncing: boolean;
  /** The rows are the previous list's while the new one loads (keepPreviousData). */
  showingPrevious: boolean;
  /** The first row is this list's own, so the cursor may start on it. */
  firstRowReady: boolean;
}

export function useMessageListData(): MessageListData {
  const activeFolder = useUiStore((s) => s.activeFolder);
  const activeTagId = useUiStore((s) => s.activeTagId);
  const scope = useListScope();

  const folderQuery = useMessages(activeFolder, scope);
  const tagQuery = useTagMessages(activeTagId);
  const { data: tagsData } = useTags();

  // Select the right data source based on whether a tag filter is active.
  const isTagView = !!activeTagId;
  const data = isTagView ? undefined : folderQuery.data;
  // isPending, not isLoading: the folder query waits (disabled) for the folder list after a
  // reload, and isLoading is false then, which showed "No messages" for a moment.
  const isLoading = isTagView ? tagQuery.isLoading : folderQuery.isPending;
  const hasNextPage = isTagView ? false : !!folderQuery.hasNextPage;
  // A next page waits while the list loads again (a folder opened with a
  // stale list, a WebSocket refresh): fetchNextPage would cancel that load and
  // send the same first-page request a second time, appending to the old
  // rows (#281). The effects below run again once it has landed.
  const canFetchNextPage = hasNextPage && !folderQuery.isFetching;

  // Flatten all pages into a single array of messages.
  const folderMessages = useMemo(() => data?.pages.flatMap((page) => page.messages) ?? [], [data]);
  const tagData = tagQuery.data;
  const messages = useMemo(
    () => (isTagView ? (tagData?.messages ?? []) : folderMessages),
    [isTagView, tagData, folderMessages],
  );
  // While a new folder (or year, account, filter) loads, the list still shows the
  // previous one's rows (keepPreviousData).
  const showingPrevious = !isTagView && folderQuery.isPlaceholderData;

  return {
    isTagView,
    activeTagName: tagsData?.tags.find((t) => t.id === activeTagId)?.name,
    messages,
    hasData: !!data,
    isLoading,
    isFetching: isTagView ? tagQuery.isFetching : folderQuery.isFetching,
    isError: isTagView ? tagQuery.isError : folderQuery.isError,
    refetch: isTagView ? tagQuery.refetch : folderQuery.refetch,
    fetchNextPage: folderQuery.fetchNextPage,
    hasNextPage,
    isFetchingNextPage: isTagView ? false : folderQuery.isFetchingNextPage,
    canFetchNextPage,
    totalCount: isTagView ? (tagQuery.data?.total_count ?? 0) : (data?.pages[0]?.total_count ?? 0),
    isSyncing: data?.pages[0]?.syncing ?? false,
    showingPrevious,
    firstRowReady: isTagView
      ? !tagQuery.isLoading && !tagQuery.isError && !tagQuery.isPlaceholderData
      : !folderQuery.isPending && !folderQuery.isError && !showingPrevious,
  };
}
