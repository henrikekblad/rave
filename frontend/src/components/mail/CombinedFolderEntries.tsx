"use client";

import { useMemo } from "react";
import { Archive, FileText, Send } from "lucide-react";
import { SELECTED_BG_INTERACTIVE } from "@/lib/selectionTint";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { useUiStore } from "@/stores/useUiStore";
import { COMBINED_KINDS, combinedCount, combinedFolders, combinedKindOf, openCombinedView, type CombinedKind } from "@/lib/combinedFolders";
import type { Folder } from "@/types/folder";
import { UnreadBadge } from "./UnreadBadge";
import { sharedDisplayName } from "./folderTreeModel";

const ICONS: Record<CombinedKind, typeof Send> = { sent: Send, drafts: FileText, archive: Archive };

/** A folder's name in an entry's tooltip (`formatName` as the list shows names): a shared mailbox's with the mailbox's name. */
function folderTitle(folder: Folder, formatName: (name: string) => string): string {
  if (!folder.shared) return formatName(folder.name);
  const inMailbox = sharedDisplayName(folder) ?? formatName(folder.name.split(folder.delimiter ?? "/").slice(2).join(folder.delimiter ?? "/"));
  return `${folder.shared.mailbox_name} / ${inMailbox}`;
}

/**
 * All Sent, All Drafts and All Archive in the folder list, under the inbox:
 * each kind of folder of the user's own mailbox and of the shared mailboxes
 * they are in, with the folders under them (lib/combinedFolders.ts). An entry
 * shows only when it gathers more than one folder, with the unread count (for
 * drafts, the drafts waiting). In the Unread & pinned view only one with a
 * count, or the one open.
 */
export function CombinedFolderEntries({
  folders,
  filtered,
  indentPx,
  formatName,
}: {
  folders: readonly Folder[];
  /** The Unread & pinned view. */
  filtered: boolean;
  indentPx: number;
  /** A folder's name as the folder list shows it (FolderTree's formatFolderName). */
  formatName: (name: string) => string;
}) {
  const t = useTranslations("folderTree.combined");
  const searchActive = useUiStore((s) => s.searchActive);
  const searchQuery = useUiStore((s) => s.searchQuery);
  // The view open (also narrowed by a quick filter).
  const open = searchActive ? combinedKindOf(searchQuery) : null;
  const entries = useMemo(
    () =>
      COMBINED_KINDS.map((kind) => {
        const list = combinedFolders(folders, kind);
        return { kind, list, count: combinedCount(list, kind) };
      }).filter((e) => e.list.length > 1),
    [folders],
  );
  const shown = entries.filter((e) => !filtered || e.count > 0 || open === e.kind);
  if (shown.length === 0) return null;

  return (
    <div role="group" aria-label={t("group")} data-testid="combined-folders" className="flex flex-col gap-0.5">
      {shown.map(({ kind, list, count }) => {
        const Icon = ICONS[kind];
        const isActive = open === kind;
        const label = t(kind);
        return (
          <button
            key={kind}
            type="button"
            data-combined={kind}
            aria-current={isActive ? "page" : undefined}
            aria-label={count > 0 ? `${label}, ${kind === "drafts" ? t("draftsWaiting", { count }) : t("unread", { count })}` : label}
            title={t("title", { folders: list.map(({ folder }) => folderTitle(folder, formatName)).join(", ") })}
            onClick={() => openCombinedView(kind)}
            className={cn(
              "flex items-center rounded-md transition-colors",
              isActive
                ? cn(SELECTED_BG_INTERACTIVE, "font-semibold text-primary")
                : "font-medium text-sidebar-foreground hover:bg-sidebar-foreground/10 active:bg-sidebar-foreground/15",
            )}
            style={{ paddingLeft: `${indentPx}px` }}
          >
            <span className="size-6 shrink-0" aria-hidden />
            <span className="flex flex-1 items-center gap-2 py-2 pr-3 text-sm">
              <Icon className="size-4 shrink-0" aria-hidden />
              <span className="flex-1 truncate text-left">{label}</span>
              {count > 0 && <UnreadBadge count={count} muted={kind === "drafts"} />}
            </span>
          </button>
        );
      })}
    </div>
  );
}
