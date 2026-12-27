import type { Folder } from "@/types/folder";
import { decodeImapUtf7 } from "@/lib/imapUtf7";
import { findSpecialFolder } from "@/lib/swipe";
import { MAILBOX_SOURCE } from "@/lib/accountColours";
import { isViewQuery, normalizeSearchQuery, parseSearchQuery } from "@/lib/search-parser";
import type { MailSourcesState } from "@/hooks/useMailSources";
import { useUiStore } from "@/stores/useUiStore";

/**
 * Combined views (#267): All Sent, All Drafts and All Archive, one kind of
 * folder gathered from the user's own mailbox and every shared mailbox they
 * are in, with the folders under each (`Sent/2019`), newest first. They are
 * searches (`in:all-sent`, ...) listed with the message list's rows, as
 * Starred is; the server settles which folders they take
 * (backend/src/search/mail.rs, `combined_folders`), and this file mirrors it
 * for the folder list's entries and their counts.
 */
export type CombinedKind = "sent" | "drafts" | "archive";

export const COMBINED_KINDS: readonly CombinedKind[] = ["sent", "drafts", "archive"];

/** The search a combined view is. */
export function combinedQuery(kind: CombinedKind): string {
  return `in:all-${kind}`;
}

/**
 * The combined view a search shows: one of them (any case), alone or
 * narrowed by other view filters (a quick filter's `is:unread`), else null.
 */
export function combinedKindOf(query: string): CombinedKind | null {
  const normalized = normalizeSearchQuery(query);
  if (!isViewQuery(normalized)) return null;
  const kinds = parseSearchQuery(normalized).filters.flatMap((f) => {
    const match = f.operator === "in" && !f.negated ? /^all-(sent|drafts|archive)$/i.exec(f.value) : null;
    return match ? [match[1].toLowerCase() as CombinedKind] : [];
  });
  return kinds.length === 1 ? kinds[0] : null;
}

/** Whole names (lower case) Sent and Drafts go by without special use, as the server has them. */
const NAMES: Record<"sent" | "drafts", { flag: string; names: string[] }> = {
  sent: { flag: "\\sent", names: ["sent", "sent items", "sent messages", "sent mail", "[gmail]/sent mail", "inbox.sent"] },
  drafts: { flag: "\\drafts", names: ["drafts", "draft", "[gmail]/drafts", "inbox.drafts"] },
};

const noSelect = (f: Folder) => f.attributes.some((a) => a.toLowerCase() === "\\noselect");

/** The user's own folder of the kind: special use first, then a common name (the archive as Archive finds it). */
export function ownFolder(folders: readonly Folder[], kind: CombinedKind): string | null {
  const own = folders.filter((f) => !f.shared);
  if (kind === "archive") return findSpecialFolder(own, "archive");
  const { flag, names } = NAMES[kind];
  const flagged = own.find((f) => f.attributes.some((a) => a.toLowerCase() === flag));
  if (flagged) return flagged.name;
  for (const want of names) {
    const named = own.find((f) => f.name.toLowerCase() === want);
    if (named) return named.name;
  }
  return null;
}

/** A folder a combined view takes, and the folder of its kind it is in or under. */
export interface CombinedFolder {
  folder: Folder;
  /** The folder of the kind (its own, or the one it is under). */
  base: Folder;
}

/**
 * The folders a combined view gathers, in the folder list's order: the
 * user's own folder of the kind, each shared mailbox's, and every folder
 * under one of those (that can hold mail).
 */
export function combinedFolders(folders: readonly Folder[], kind: CombinedKind): CombinedFolder[] {
  const own = ownFolder(folders, kind);
  const bases = folders.filter((f) => (f.shared ? f.shared.kind === kind : f.name === own));
  const out: CombinedFolder[] = [];
  const seen = new Set<string>();
  for (const base of bases) {
    const under = base.name + (base.delimiter ?? "/");
    for (const f of folders) {
      if ((f.name === base.name || f.name.startsWith(under)) && !noSelect(f) && !seen.has(f.name)) {
        seen.add(f.name);
        out.push({ folder: f, base });
      }
    }
  }
  return out;
}

/**
 * The count a combined view's entry shows: the drafts waiting (as Drafts
 * counts them), else the unread messages.
 */
export function combinedCount(entries: readonly CombinedFolder[], kind: CombinedKind): number {
  return entries.reduce((n, { folder }) => n + (kind === "drafts" ? folder.total_count : folder.unread_count), 0);
}

/** What a row of a combined view needs to say whose it is. */
export interface SourceRow {
  folder_name: string;
  from_address?: string | null;
  fetched_from?: string | null;
}

/**
 * The account or mailbox a row of a combined view is from, as its chip says
 * it: a shared mailbox's name; in the user's own Sent and Drafts the
 * connected account whose address it was sent from, in the archive the
 * account it came to (`fetched_from`), else the mailbox's own address. A
 * folder under the one of its kind adds its path (`Team · 2019`).
 */
export function combinedSourceLabel(
  row: SourceRow,
  kind: CombinedKind,
  entries: readonly CombinedFolder[],
  sources: MailSourcesState,
  mailbox: string,
): string {
  const entry = entries.find((e) => e.folder.name === row.folder_name);
  const folder = entry?.folder;
  let label: string;
  if (folder?.shared) {
    label = folder.shared.mailbox_name;
  } else {
    const key =
      kind === "archive"
        ? (row.fetched_from ?? null)
        : row.from_address
          ? (sources.dots?.byAddress?.get(row.from_address.toLowerCase()) ?? null)
          : null;
    const account = key && key !== MAILBOX_SOURCE ? sources.accounts.get(key) : undefined;
    label = account?.label ?? mailbox;
  }
  if (!entry || entry.base.name === entry.folder.name) return label;
  const under = entry.folder.name.slice(entry.base.name.length + (entry.base.delimiter ?? "/").length);
  return `${label} · ${decodeImapUtf7(under).split(entry.base.delimiter ?? "/").join(" / ")}`;
}

/** Opens a combined view: the search, its rows as a folder's, the cursor on the first. */
export function openCombinedView(kind: CombinedKind): void {
  const ui = useUiStore.getState();
  ui.setViewMode("mail");
  ui.setActiveTag(null);
  ui.setSearchQuery(combinedQuery(kind));
  ui.setSearchActive(true);
  ui.setListCursorToFirst(true);
  ui.setMobileSearchOpen(true);
  ui.setMobilePanelView("list");
}
