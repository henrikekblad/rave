/**
 * The filter editor's preview (#266): the rule restated in plain words
 * ("New mail where the sender's domain is example.com and it has an
 * attachment: move it to Bills and mark it as read."), and the search that
 * shows the messages it matches now.
 *
 * The sentence is put together from translated pieces: a clause per
 * condition, a phrase per action, joined as the language joins a list
 * (`Intl.ListFormat`: "a, b and c", "a, b oder c").
 */
import type { FilterAction, FilterCondition } from "@/types/filter";
import { decodeImapUtf7 } from "@/lib/imapUtf7";
import { translate } from "@/lib/i18n";
import { formatList, formatNumber } from "@/lib/i18n/format";
import { SAVE_FILES } from "@/lib/filterSaveFiles";

const FIELD_KEYS: Record<string, string> = {
  from: "from",
  to: "to",
  cc: "cc",
  subject: "subject",
  body: "body",
  subject_or_body: "subjectOrBody",
};

const OP_KEYS: Record<string, string> = {
  contains: "contains",
  not_contains: "notContains",
  equals: "equals",
  not_equals: "notEquals",
  starts_with: "startsWith",
  ends_with: "endsWith",
  matches_regex: "matchesRegex",
  domain_contains: "domainContains",
  domain_equals: "domainEquals",
};

/** A size as the editor shows it: whole MB when it is that, else kB (of 1024 bytes). */
function sizeText(bytes: string): string {
  const n = parseInt(bytes, 10) || 0;
  if (n >= 1_000_000 && n % 1_000_000 === 0) return `${formatNumber(n / 1_000_000)} MB`;
  return `${formatNumber(Math.round(n / 1024) || 1)} kB`;
}

/**
 * One condition as a clause ("the subject contains “invoice”", "it has an
 * attachment"); null for a field or comparison it has no words for.
 */
export function conditionClause(c: FilterCondition): string | null {
  const t = translate("settings.filters.preview");
  if (c.field === "has_attachment") return t("hasAttachment");
  if (c.field === "is_reply") return t("isReply");
  if (c.field === "marked_spam") return t("markedSpam");
  if (c.field === "size") {
    if (c.op !== "greater_than" && c.op !== "less_than") return null;
    return t(c.op === "greater_than" ? "larger" : "smaller", { size: sizeText(c.value) });
  }
  const field = FIELD_KEYS[c.field];
  const op = OP_KEYS[c.op];
  if (!field || !op) return null;
  const value = c.value.trim() || t("missing");
  return t(`op.${op}` as "op.contains", { field: t(`field.${field}` as "field.from"), value });
}

/** One action as a phrase ("move it to Bills"); null for one it has no words for. */
export function actionPhrase(a: FilterAction, tagNames: ReadonlyMap<string, string> = new Map()): string | null {
  const t = translate("settings.filters.preview");
  const value = a.action_value?.trim() ?? "";
  switch (a.action_type) {
    case "move": return t("move", { folder: value ? decodeImapUtf7(value) : t("missing") });
    case "mark_read": return t("markRead");
    case "mark_starred": return t("markStarred");
    case "delete": return t("delete");
    case "tag": return t("tag", { tag: value ? (tagNames.get(value) ?? value) : t("missing") });
    case "forward": return t("forward", { address: value || t("missing") });
    case SAVE_FILES: return t("saveFiles");
    case "notify_webhook": return t("notifyWebhook");
    default: return null;
  }
}

/** The conditions as one clause, joined with "and" or "or" as the rule matches them. */
export function conditionsClause(conditions: FilterCondition[], matchMode: "all" | "any"): string {
  const parts = conditions.map(conditionClause).filter((p): p is string => p !== null);
  return formatList(parts, matchMode === "any" ? "disjunction" : "conjunction");
}

export interface RuleForSummary {
  conditions: FilterCondition[];
  matchMode: "all" | "any";
  actions: FilterAction[];
  stopProcessing: boolean;
  enabled: boolean;
}

/**
 * The rule in plain words, in the language shown: what mail it takes, what
 * it does with it, whether later rules still see it, and whether it is off.
 * A rule without conditions takes all new mail (a Sieve script's `if true`).
 */
export function ruleSentence(rule: RuleForSummary, tagNames: ReadonlyMap<string, string> = new Map()): string {
  const t = translate("settings.filters.preview");
  const did = rule.actions.map((a) => actionPhrase(a, tagNames)).filter((p): p is string => p !== null);
  const actions = did.length > 0 ? formatList(did) : t("nothing");
  const conditions = conditionsClause(rule.conditions, rule.matchMode);
  const sentences = [conditions ? t("rule", { conditions, actions }) : t("ruleEvery", { actions })];
  if (rule.stopProcessing) sentences.push(t("stop"));
  if (!rule.enabled) sentences.push(t("off"));
  return sentences.join(" ");
}

/** A search operator's value, quoted when it has spaces; null when it cannot be written. */
function searchValue(value: string): string | null {
  const v = value.trim();
  if (!v || v.includes('"')) return null;
  return /\s/.test(v) ? `"${v}"` : v;
}

const SEARCH_HEADERS: Record<string, string> = { from: "from", to: "to", cc: "cc", subject: "subject" };

/** One condition as a search operator (the reverse of `searchToFilter`), or null when a search has none for it. */
function conditionSearch(c: FilterCondition): string | null {
  if (c.field === "has_attachment") return "has:attachment";
  const header = SEARCH_HEADERS[c.field];
  if (header) {
    const value = searchValue(c.value);
    if (value === null) return null;
    if (c.op === "contains") return `${header}:${value}`;
    if (c.op === "not_contains") return `-${header}:${value}`;
    // An address's domain: `from:@example.com` (the search looks for it within the address).
    if ((c.op === "domain_equals" || c.op === "domain_contains") && header !== "subject" && !/\s/.test(c.value.trim())) {
      return `${header}:@${c.value.trim().replace(/^@/, "")}`;
    }
    return null;
  }
  // A search's free text looks at the subject and the text, as this condition does.
  if (c.field === "subject_or_body" && c.op === "contains") return searchValue(c.value);
  return null;
}

/**
 * The mail search showing the messages a rule matches now, as near as a
 * search can say it: its conditions as operators, in the inbox (the filter
 * sees new mail there) unless `scope` names folders (a search's `in:`).
 * Null when one of the conditions has no search operator (an exact or
 * pattern comparison, the size, a reply, the spam mark, the text alone) or
 * when any one of several conditions is enough (a search wants them all).
 */
export function ruleSearchQuery(conditions: FilterCondition[], matchMode: "all" | "any", scope = ""): string | null {
  if (conditions.length === 0 || (matchMode === "any" && conditions.length > 1)) return null;
  const parts: string[] = [];
  for (const c of conditions) {
    const part = conditionSearch(c);
    if (part === null) return null;
    parts.push(part);
  }
  const where = scope.trim();
  const folder = /(^|\s)(in|folder):/i.test(where) ? "" : "in:INBOX";
  return [folder, where, ...parts].filter(Boolean).join(" ");
}

/** The address of the mail list showing that search, for a link (a new tab keeps the editor open). */
export function searchLink(query: string): string {
  return `#/mail/INBOX?q=${encodeURIComponent(query)}`;
}
