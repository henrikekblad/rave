"use client";

import { useMemo } from "react";
import { useFolderLists, type ShownSection } from "@/hooks/useFolderLists";
import { useTagMessages, useTags } from "@/hooks/useTags";
import { useListScope } from "@/hooks/useFolderSources";
import { useUiStore } from "@/stores/useUiStore";
import type { ListSection } from "@/lib/inboxSections";
import type { MessageHeader } from "@/types/message";

/** One inbox section of the list (an inbox type other than Default), with its own pages. */
export interface SectionState {
  key: string;
  section: ListSection;
  /** Its loaded rows (also while folded). */
  messages: MessageHeader[];
  /** Its messages (or conversations) in all. */
  total: number;
  collapsed: boolean;
  isPending: boolean;
  hasNextPage: boolean;
  /** A next page may be asked for now (not while its first page loads again, #281). */
  canFetchNextPage: boolean;
  isFetchingNextPage: boolean;
  fetchNextPage: () => unknown;
}

/**
 * The rows the message list shows and the state of their loading: the open
 * folder's list (its year, account, quick filters, inbox tab), its inbox
 * sections' lists, or a tag's.
 */
export interface MessageListData {
  /** A tag's list (every folder), not a folder's. */
  isTagView: boolean;
  /** The tag's name for the header, once the tags have loaded. */
  activeTagName: string | undefined;
  /** The rows on screen, in order (the sections' not folded, one after the other). */
  messages: MessageHeader[];
  /** The inbox's sections, or null for one list. */
  sections: SectionState[] | null;
  /** The folder's list has data (the previous one's while a new one loads). */
  hasData: boolean;
  isLoading: boolean;
  isFetching: boolean;
  isError: boolean;
  refetch: () => Promise<unknown>;
  /** The one list's next page (the sections page each on their own). */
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

  const lists = useFolderLists(activeFolder, scope);
  const folderQuery = lists.main;
  const tagQuery = useTagMessages(activeTagId);
  const { data: tagsData } = useTags();

  // Select the right data source based on whether a tag filter is active.
  const isTagView = !!activeTagId;
  const shown = isTagView ? null : lists.sections;
  const data = isTagView ? undefined : folderQuery.data;
  // isPending, not isLoading: the folder query waits (disabled) for the folder list after a
  // reload, and isLoading is false then, which showed "No messages" for a moment.
  const isLoading = isTagView ? tagQuery.isLoading : shown ? shown.some((s) => s.query.isPending) : folderQuery.isPending;
  const hasNextPage = isTagView || shown ? false : !!folderQuery.hasNextPage;
  // A next page waits while the list loads again (a folder opened with a
  // stale list, a WebSocket refresh): fetchNextPage would cancel that load and
  // send the same first-page request a second time, appending to the old
  // rows (#281). The effects below run again once it has landed.
  const canFetchNextPage = hasNextPage && !folderQuery.isFetching;

  const tagData = tagQuery.data;
  const folderRows = lists.rows;
  const messages = useMemo(
    () => (isTagView ? (tagData?.messages ?? []) : folderRows),
    [isTagView, tagData, folderRows],
  );
  // While a new folder (or year, account, filter) loads, the list still shows the
  // previous one's rows (keepPreviousData).
  const showingPrevious = !isTagView && lists.isPlaceholderData;

  // Rebuilt when a section's rows or state change, not on every render (the
  // list's lines are memoized on them).
  const state = shown?.map((s) => `${s.key}|${s.collapsed}|${s.query.isPending}|${s.query.hasNextPage}|${s.query.isFetching}|${s.query.isFetchingNextPage}`).join("\n") ?? "";
  const d0 = shown?.[0]?.query.data;
  const d1 = shown?.[1]?.query.data;
  const d2 = shown?.[2]?.query.data;
  const d3 = shown?.[3]?.query.data;
  const d4 = shown?.[4]?.query.data;
  const sections = useMemo<SectionState[] | null>(
    () =>
      shown?.map((s) => ({
        key: s.key,
        section: s.section,
        messages: s.messages,
        total: s.query.data?.pages[0]?.total_count ?? 0,
        collapsed: s.collapsed,
        isPending: s.query.isPending,
        hasNextPage: !!s.query.hasNextPage,
        canFetchNextPage: !!s.query.hasNextPage && !s.query.isFetching,
        isFetchingNextPage: s.query.isFetchingNextPage,
        fetchNextPage: s.query.fetchNextPage,
      })) ?? null,
    // eslint-disable-next-line react-hooks/exhaustive-deps -- see above: the state and each slot's rows
    [state, d0, d1, d2, d3, d4],
  );

  if (shown && sections) {
    const some = (f: (q: ShownSection["query"]) => boolean) => shown.some((s) => f(s.query));
    return {
      isTagView,
      activeTagName: undefined,
      messages,
      sections,
      hasData: some((q) => !!q.data),
      isLoading,
      isFetching: some((q) => q.isFetching),
      isError: some((q) => q.isError),
      refetch: () => Promise.all(shown.map((s) => s.query.refetch())),
      fetchNextPage: folderQuery.fetchNextPage,
      hasNextPage: false,
      isFetchingNextPage: false,
      canFetchNextPage: false,
      totalCount: sections.reduce((n, s) => n + s.total, 0),
      isSyncing: some((q) => q.data?.pages[0]?.syncing ?? false),
      showingPrevious,
      firstRowReady: !isLoading && !some((q) => q.isError) && !showingPrevious,
    };
  }

  return {
    isTagView,
    activeTagName: tagsData?.tags.find((t) => t.id === activeTagId)?.name,
    messages,
    sections: null,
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
