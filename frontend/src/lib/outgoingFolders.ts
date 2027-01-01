import type { Folder } from "@/types/folder";
import { combinedFolders } from "@/lib/combinedFolders";

/** The kinds of folder whose mail is the user's own: a list of them says whom each message is to. */
export type OutgoingKind = "sent" | "drafts";

const KINDS: readonly OutgoingKind[] = ["sent", "drafts"];

/**
 * The folders with mail from the user, by name: Sent and Drafts, the shared
 * mailboxes', and the folders under them (those All Sent and All Drafts gather).
 */
export function outgoingFolders(folders: readonly Folder[]): ReadonlyMap<string, OutgoingKind> {
  return new Map(KINDS.flatMap((kind) => combinedFolders(folders, kind).map(({ folder }) => [folder.name, kind] as const)));
}
