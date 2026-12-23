/*
 * Files (issue #79): the place open in the Files view, as useUiStore keeps
 * it (and the URL shows it): null for the top of My files, a folder's id,
 * "recent", "trash", "mail" (mail attachments), "chat" (chat files), "immich",
 * "shared" (shared with me), "sharing" (shared by me) or "search:<query>".
 */

import { parseSearchQuery, type ParsedSearchQuery } from "@/lib/search-parser";

export type FilesPlace =
  | { kind: "folder"; id: number | null }
  | { kind: "recent" }
  | { kind: "trash" }
  | { kind: "mail" }
  | { kind: "chat" }
  | { kind: "immich" }
  | { kind: "shared" }
  | { kind: "sharing" }
  | { kind: "search"; query: string };

export function parsePlace(raw: string | null): FilesPlace {
  if (!raw) return { kind: "folder", id: null };
  if (raw === "recent" || raw === "trash" || raw === "mail" || raw === "chat" || raw === "immich" || raw === "shared" || raw === "sharing") return { kind: raw };
  if (raw.startsWith("search:")) return { kind: "search", query: raw.slice(7) };
  const id = Number(raw);
  return Number.isInteger(id) && id > 0 ? { kind: "folder", id } : { kind: "folder", id: null };
}

export function placeKey(place: FilesPlace): string | null {
  switch (place.kind) {
    case "folder":
      return place.id === null ? null : String(place.id);
    case "search":
      return `search:${place.query}`;
    default:
      return place.kind;
  }
}

/** The operators of the Files search (backend files/query.rs). */
export const FILES_OPERATORS: ReadonlySet<string> = new Set([
  "tag",
  "label",
  "type",
  "name",
  "content",
  "in",
  "folder",
  "from",
  "larger",
  "smaller",
  "before",
  "after",
  "sort",
  "order",
  "filename",
  "doctype",
  "correspondent",
  "asn",
  "field",
  "date",
  "created",
  "added",
  "modified",
]);

/** The operators are syntax (always English); their descriptions are files.search.tip.<desc>. */
export const FILES_SEARCH_TIPS = [
  { operator: "tag:", example: 'tag:receipts  or  -tag:work', desc: "tag" },
  { operator: "type:", example: "type:docs|sheets|slides|pdf|images|other", desc: "type" },
  { operator: "name:", example: "name:budget", desc: "name" },
  { operator: "content:", example: "content:invoice", desc: "content" },
  { operator: "in:", example: "in:Projects/Specs  or  in:trash", desc: "in" },
  { operator: "correspondent:", example: 'correspondent:"Example Energy"', desc: "correspondent" },
  { operator: "doctype:", example: "doctype:Invoice", desc: "doctype" },
  { operator: "field:", example: 'field:"Due date":<2027-01-01  field:Paid:yes', desc: "field" },
  { operator: "amount>", example: "amount>1000  amount:<=50", desc: "amount" },
  { operator: "asn:", example: "asn:42", desc: "asn" },
  { operator: "larger: / smaller:", example: "larger:10M  smaller:500k", desc: "size" },
  { operator: "after: / before:", example: "after:2026-12-01  before:last-week", desc: "date" },
  { operator: "date:", example: "date:2026-03", desc: "docdate" },
  { operator: "created:", example: "created:[-1 month to now]", desc: "created" },
  { operator: "sort:", example: "sort:newest|oldest|name|largest|smallest|type", desc: "sort" },
] as const;

/** The orders `sort:` takes (backend files/query.rs ResultOrder); none: the best match first. */
export const FILES_SORTS = ["name", "newest", "oldest", "largest", "smallest", "type"] as const;
export type FilesSort = (typeof FILES_SORTS)[number];

const SORT_TOKEN = /(^|\s)(?:sort|order):\S*/gi;

/** A query's `sort:` order, if it has a known one. */
export function sortOfQuery(q: string): FilesSort | null {
  const m = [...q.matchAll(/(?:^|\s)(?:sort|order):(\S+)/gi)].pop();
  const v = m?.[1]?.toLowerCase();
  return v && (FILES_SORTS as readonly string[]).includes(v) ? (v as FilesSort) : null;
}

/** The query with its `sort:` replaced by `sort` (or taken out for none). */
export function withSort(q: string, sort: FilesSort | null): string {
  const rest = q.replace(SORT_TOKEN, " ").replace(/\s+/g, " ").trim();
  return sort ? `${rest} sort:${sort}`.trim() : rest;
}

export function parseFilesQuery(q: string): ParsedSearchQuery {
  // `created:[-1 month to now]`: the brackets keep their blanks, as on the server.
  return parseSearchQuery(q, FILES_OPERATORS, true);
}

/** The `file_type`s a search's `type:` takes, in the order the filters show them. */
export const FILE_TYPES = ["docs", "sheets", "slides", "pdf", "images", "other"] as const;
