"use client";

import { useMemo } from "react";
import { useMessages } from "@/hooks/useMessages";
import { useUiStore } from "@/stores/useUiStore";
import { listSections, sectionKey, showsSections, type ListSection } from "@/lib/inboxSections";
import { sectionScope, type ListScope } from "@/lib/messageLists";
import type { MessageHeader } from "@/types/message";

type ListQuery = ReturnType<typeof useMessages>;

/** One inbox section on screen: its own list (query and pages). */
export interface ShownSection {
  section: ListSection;
  key: string;
  query: ListQuery;
  collapsed: boolean;
}

/** The folder's list, or its inbox sections' lists (lib/inboxSections). */
export interface FolderLists {
  /** The sections in order (Everything else last); null for one list. */
  sections: ShownSection[] | null;
  /** The one list, or the first section's. */
  main: ListQuery;
  /** The rows on screen in order: every section's not folded, one after the other. */
  rows: MessageHeader[];
  /** Some list still shows the rows of the one before it (keepPreviousData). */
  isPlaceholderData: boolean;
}

/**
 * The lists of `folder` as shown: one (the usual), or with an inbox type other
 * than Default the inbox's sections, each its own query with its own pages.
 * The hooks are called for every slot always, MAX_INBOX_SECTIONS sections
 * and Everything else (hooks cannot be called in a loop of changing
 * length); a slot without a section asks nothing (folder "").
 */
export function useFolderLists(folder: string, scope: ListScope): FolderLists {
  const view = useUiStore((s) => s.inboxView ?? null);
  const tagView = useUiStore((s) => !!s.activeTagId);
  const collapsedKeys = useUiStore((s) => s.collapsedSections);
  const sections = useMemo(
    () => (showsSections(view, folder, scope.year ?? null, tagView) ? listSections(view) : null),
    [view, folder, scope.year, tagView],
  );
  const slot = (i: number): [string, ListScope] => {
    if (!sections) return i === 0 ? [folder, scope] : ["", scope];
    const section = sections[i];
    return section ? [folder, sectionScope(scope, section)] : ["", scope];
  };
  const q0 = useMessages(...slot(0));
  const q1 = useMessages(...slot(1));
  const q2 = useMessages(...slot(2));
  const q3 = useMessages(...slot(3));
  const q4 = useMessages(...slot(4));
  const queries = [q0, q1, q2, q3, q4];

  const datas = queries.map((q) => q.data);
  const collapsedList = collapsedKeys ?? [];
  const shown: ShownSection[] | null = sections
    ? sections.map((section, i) => ({
        section,
        key: sectionKey(section),
        query: queries[i],
        collapsed: collapsedList.includes(sectionKey(section)),
      }))
    : null;
  const collapsedSig = shown?.map((s) => (s.collapsed ? "1" : "0")).join("") ?? "";
  const rows = useMemo(
    () => {
      if (!sections) return datas[0]?.pages.flatMap((p) => p.messages) ?? [];
      return sections.flatMap((_, i) =>
        collapsedSig[i] === "1" ? [] : (datas[i]?.pages.flatMap((p) => p.messages) ?? []),
      );
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the slots' data, each its own dependency
    [sections, collapsedSig, datas[0], datas[1], datas[2], datas[3], datas[4]],
  );
  const isPlaceholderData = shown ? shown.some((s) => s.query.isPlaceholderData) : q0.isPlaceholderData;
  return { sections: shown, main: q0, rows, isPlaceholderData };
}
