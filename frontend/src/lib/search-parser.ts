/**
 * Client-side search query parser for display purposes.
 * Mirrors the backend parser so we can show filter chips in the UI.
 */
import { translate } from "@/lib/i18n";

export interface ParsedFilter {
  /** The operator key, e.g. "from", "to", "cc", "subject", "in", "after", "before", "date", "has", "tag" */
  operator: string;
  /** The value, e.g. "alice@example.com" */
  value: string;
  /** The raw token from the query string (used for removal) */
  raw: string;
  /** Whether this filter is negated (prefixed with `-`, e.g. `-from:newsletter@`) */
  negated?: boolean;
}

export interface ParsedSearchQuery {
  /** Remaining free-text after extracting operators */
  text: string;
  /** Extracted filter tokens */
  filters: ParsedFilter[];
}

const KNOWN_OPERATORS = new Set([
  "from",
  "to",
  "cc",
  "subject",
  "in",
  "folder",
  "date",
  "after",
  "before",
  "has",
  "filename",
  "is",
  "tag",
  // Gmail's word for a tag (the server takes it as tag:).
  "label",
]);

/**
 * The operators whose value may be a `[A to B]` range (the Files search's
 * dates): after any other one a `[` is an ordinary character
 * (`name:[draft tag:bills` keeps its `tag:`). As `RANGE_OPERATORS` on the
 * server (backend/src/search/mail.rs).
 */
const RANGE_OPERATORS: ReadonlySet<string> = new Set(["date", "created", "added", "modified"]);

/** Whether `token` (a token so far) is a range operator and its colon. */
function opensRange(token: string): boolean {
  if (!token.endsWith(":")) return false;
  const op = token.slice(0, -1).replace(/^-/, "").toLowerCase();
  return RANGE_OPERATORS.has(op);
}

/**
 * Tokenize a query string, respecting quoted values attached to operators.
 * E.g. `from:"John Doe" hello` => [{token: 'from:John Doe', raw: 'from:"John Doe"'}, ...]
 */
function tokenize(input: string, brackets = false): Array<{ token: string; raw: string }> {
  const results: Array<{ token: string; raw: string }> = [];
  let i = 0;

  while (i < input.length) {
    // Skip whitespace
    if (input[i] === " " || input[i] === "\t") {
      i++;
      continue;
    }

    let token = "";
    let raw = "";
    // Read non-whitespace characters
    while (i < input.length && input[i] !== " " && input[i] !== "\t") {
      if (input[i] === '"') {
        raw += '"';
        i++; // skip opening quote
        while (i < input.length && input[i] !== '"') {
          token += input[i];
          raw += input[i];
          i++;
        }
        if (i < input.length) {
          raw += '"';
          i++; // skip closing quote
        }
      } else if (brackets && input[i] === "[" && opensRange(token)) {
        // Up to the closing bracket (or the end), blanks and all.
        while (i < input.length) {
          const ch = input[i];
          token += ch;
          raw += ch;
          i++;
          if (ch === "]") break;
        }
      } else {
        token += input[i];
        raw += input[i];
        i++;
      }
    }

    if (token) {
      results.push({ token, raw });
    }
  }

  return results;
}

/**
 * Normalize a search query by trimming whitespace and collapsing multiple spaces.
 */
export function normalizeSearchQuery(query: string): string {
  return query.replace(/\s+/g, " ").trim();
}

/**
 * Check if a search query is valid for commitment (length >= 2 after normalization).
 */
export function isValidCommittedSearch(query: string): boolean {
  return normalizeSearchQuery(query).length >= 2;
}

/**
 * Parse a search query string, extracting known operators into filters
 * and leaving the rest as free text. `brackets`: a `[...]` right after an
 * operator's colon is one value, blanks and all (the Files search's date
 * ranges).
 */
export function parseSearchQuery(input: string, operators: ReadonlySet<string> = KNOWN_OPERATORS, brackets = false): ParsedSearchQuery {
  const tokens = tokenize(input, brackets);
  const filters: ParsedFilter[] = [];
  const textParts: string[] = [];

  for (const { token, raw } of tokens) {
    const negated = token.startsWith("-");
    const bare = negated ? token.slice(1) : token;
    const colonIdx = bare.indexOf(":");
    if (colonIdx > 0) {
      const op = bare.slice(0, colonIdx).toLowerCase();
      const val = bare.slice(colonIdx + 1);
      if (operators.has(op) && val.length > 0) {
        filters.push({ operator: op, value: val, raw, negated });
        continue;
      }
    }
    textParts.push(raw);
  }

  return {
    text: textParts.join(" "),
    filters,
  };
}

/** Operators that only choose which mail is shown: a folder, a tag, a flag. */
const VIEW_OPERATORS: ReadonlySet<string> = new Set(["is", "in", "folder", "label", "tag"]);

/**
 * Whether a query only picks mail out by folder, tag or flag, with no words to
 * find (Gmail's views: `is:starred` for g s, `in:all` for g a, `label:work`):
 * its results are listed with the message list's own rows, as a folder is, not
 * as search hits with matches to show.
 */
export function isViewQuery(query: string): boolean {
  const { text, filters } = parseSearchQuery(normalizeSearchQuery(query));
  return text === "" && filters.length > 0 && filters.every((f) => VIEW_OPERATORS.has(f.operator.toLowerCase()));
}

/**
 * Remove a specific filter from a query string by its raw token.
 */
export function removeFilterFromQuery(
  query: string,
  filterRaw: string,
): string {
  // Replace the raw token and clean up extra whitespace
  const result = query.replace(filterRaw, "").replace(/\s+/g, " ").trim();
  return result;
}

/**
 * Gmail's system labels Rave has, as the operator they stand for: the server
 * takes `label:unread` as `is:unread` and `label:sent` as the Sent folder
 * (whatever the account calls it), unless a tag has that name. Gmail's
 * categories (`label:social`, ...) stay tags.
 */
const SYSTEM_LABELS: ReadonlyMap<string, { operator: "is" | "in"; value: string }> = new Map<string, { operator: "is" | "in"; value: string }>([
  ["inbox", { operator: "in", value: "inbox" }],
  ["unread", { operator: "is", value: "unread" }],
  ["read", { operator: "is", value: "read" }],
  ["starred", { operator: "is", value: "starred" }],
  ["flagged", { operator: "is", value: "flagged" }],
  ["sent", { operator: "in", value: "sent" }],
  ["draft", { operator: "in", value: "drafts" }],
  ["drafts", { operator: "in", value: "drafts" }],
  ["spam", { operator: "in", value: "spam" }],
  ["junk", { operator: "in", value: "spam" }],
  ["trash", { operator: "in", value: "trash" }],
]);

/** The system labels offered after `label:` (besides the tags), as Gmail spells them. */
export const SUGGESTED_SYSTEM_LABELS: readonly string[] = ["inbox", "unread", "starred", "sent", "drafts", "spam", "trash"];

/**
 * The operator a `label:` filter stands for when it names a system label no
 * tag of `tagNames` (lower case) has; null for any other filter.
 */
export function systemLabelFilter(filter: ParsedFilter, tagNames: ReadonlySet<string>): ParsedFilter | null {
  if (filter.operator !== "label") return null;
  const lower = filter.value.toLowerCase();
  const target = SYSTEM_LABELS.get(lower);
  if (!target || tagNames.has(lower)) return null;
  return { ...filter, ...target };
}

/**
 * Get a human-readable label for a filter, in the language shown. The
 * operator names stay as typed (they are syntax); "not" and the is: states
 * are translated. With the user's tag names (lower case), a `label:` that
 * names a system label shows as what it stands for (`label:unread` as
 * unread); without, as a tag.
 */
export function getFilterLabel(filter: ParsedFilter, tagNames?: ReadonlySet<string>): string {
  const system = tagNames ? systemLabelFilter(filter, tagNames) : null;
  if (system) return getFilterLabel(system);
  const t = translate("search");
  const label = filter.operator === "is" ? t("isValue", { value: filter.value }) : plainFilterLabel(filter);
  return filter.negated && filter.operator !== "date" && filter.operator !== "after" && filter.operator !== "before"
    ? t("notFilter", { label })
    : label;
}

function plainFilterLabel(filter: ParsedFilter): string {
  switch (filter.operator) {
    case "from":
      return `from: ${filter.value}`;
    case "to":
      return `to: ${filter.value}`;
    case "cc":
      return `cc: ${filter.value}`;
    case "subject":
      return `subject: ${filter.value}`;
    case "in": {
      // A combined view (lib/combinedFolders.ts): its name, All Sent.
      const combined = /^all-(sent|drafts|archive)$/i.exec(filter.value);
      if (combined) return translate("folderTree.combined")(combined[1].toLowerCase() as "sent" | "drafts" | "archive");
      return `folder: ${filter.value}`;
    }
    case "folder":
      return `folder: ${filter.value}`;
    case "date":
      return `date: ${filter.value}`;
    case "after":
      return `after: ${filter.value}`;
    case "before":
      return `before: ${filter.value}`;
    case "has":
      return `has: ${filter.value}`;
    case "tag":
    case "label":
      return `tag: ${filter.value}`;
    case "filename":
      return `filename: ${filter.value}`;
    default:
      return `${filter.operator}: ${filter.value}`;
  }
}
