/**
 * Inbox types (issue #200), as in Gmail: Default (one list, in the split
 * inbox's tabs when that is on), Unread first, Starred first, and Sections
 * (up to four saved searches, tags or accounts). Every type but Default shows
 * the inbox as sections, each its own list from the server (`section=` and
 * `except=` of `GET /api/folders/{id}/messages`), then Everything else. A
 * message (with conversations on, a conversation) shows in the first section
 * it belongs to: each section leaves out those before it. The split inbox's
 * tabs are off with any type but Default (sections inside tabs would be
 * confusing).
 */

export type InboxType = "default" | "unread" | "starred" | "sections";

export const INBOX_TYPES: readonly InboxType[] = ["default", "unread", "starred", "sections"];

export function isInboxType(value: unknown): value is InboxType {
  return typeof value === "string" && (INBOX_TYPES as readonly string[]).includes(value);
}

/** What a section of the type Sections is made of. */
export type InboxSectionKind = "search" | "tag" | "account";

/** A section of the type Sections, as stored (`inbox_sections` in the display preferences). */
export interface InboxSectionSetting {
  kind: InboxSectionKind;
  /** A saved search's id, a tag's id, or a connected account's id ("direct": the mailbox's own mail). */
  id: string;
  /** Shown instead of the search's, tag's or account's name ("" for none). */
  name: string;
}

/** Most sections before Everything else. */
export const MAX_INBOX_SECTIONS = 4;

/** The inbox as sections (any type but Default), as last seen here. */
export interface InboxView {
  type: Exclude<InboxType, "default">;
  sections: InboxSectionSetting[];
}

/** The inbox view of the stored preferences: null for Default (and Sections without any). */
export function inboxViewOf(type: string | undefined, sections: readonly InboxSectionSetting[] | undefined): InboxView | null {
  if (!isInboxType(type) || type === "default") return null;
  if (type !== "sections") return { type, sections: [] };
  const valid = (sections ?? []).filter(isSectionSetting).slice(0, MAX_INBOX_SECTIONS);
  return valid.length > 0 ? { type, sections: valid } : null;
}

export function isSectionSetting(value: unknown): value is InboxSectionSetting {
  const v = value as InboxSectionSetting | null;
  return !!v && (v.kind === "search" || v.kind === "tag" || v.kind === "account") && typeof v.id === "string" && v.id !== "" && typeof v.name === "string";
}

/** A section's condition as the list's `section=` / `except=` name it. */
export function sectionSpec(s: InboxSectionSetting): string {
  return s.kind === "account" ? `source:${s.id}` : `${s.kind}:${s.id}`;
}

/** The key of Everything else (its collapsed state, its React key). */
export const REST_SECTION = "rest";

/** One section of the inbox as the list shows it. */
export interface ListSection {
  /** Its condition (`section=`), null for Everything else; also its key. */
  spec: string | null;
  /** The sections before it (`except=`). */
  except: string[];
  /** Where its title comes from. */
  title:
    | { kind: "unread" | "starred" | "rest" }
    | { kind: "setting"; setting: InboxSectionSetting };
}

/** The key of a section: its condition, or REST_SECTION for Everything else. */
export function sectionKey(section: ListSection): string {
  return section.spec ?? REST_SECTION;
}

/** The sections of an inbox view, in order, Everything else last. */
export function listSections(view: InboxView): ListSection[] {
  const heads: { spec: string; title: ListSection["title"] }[] =
    view.type === "unread"
      ? [{ spec: "unread", title: { kind: "unread" } }]
      : view.type === "starred"
        ? [{ spec: "starred", title: { kind: "starred" } }]
        : view.sections.map((setting) => ({ spec: sectionSpec(setting), title: { kind: "setting", setting } }));
  // The same condition twice: the second would always be empty.
  const seen = new Set<string>();
  const unique = heads.filter((h) => !seen.has(h.spec) && !!seen.add(h.spec));
  const out: ListSection[] = unique.map((h, i) => ({ spec: h.spec, except: unique.slice(0, i).map((x) => x.spec), title: h.title }));
  out.push({ spec: null, except: unique.map((h) => h.spec), title: { kind: "rest" } });
  return out;
}

/**
 * Whether a folder's list shows as sections: the inbox (the unified one or
 * one account's), not one year of it, with an inbox type other than Default.
 */
export function showsSections(view: InboxView | null, folder: string, year: number | null, tagView: boolean): view is InboxView {
  return view !== null && folder === "INBOX" && year === null && !tagView;
}
