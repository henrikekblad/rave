"use client";

import type { ReactNode } from "react";
import { ExternalLink, Loader2 } from "lucide-react";
import type { FilterAction, FilterCondition } from "@/types/filter";
import type { AnyMatchingSet, MatchingCount } from "@/hooks/useBulkJobs";
import { conditionClause, ruleSearchQuery, ruleSentence, searchLink } from "@/lib/filterPreview";
import { errorMessage } from "@/lib/apiErrors";
import { formatList } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";

/**
 * The filter editor's preview (#266): the rule in plain words, and how many
 * messages already there it matches (counted on Rave's cache, see
 * `POST /api/bulk-jobs/count`), with a link to them in the search. A
 * condition the cache cannot judge is named instead of showing a number.
 */
export function FilterRulePreview({
  conditions,
  matchMode,
  actions,
  stopProcessing,
  enabled,
  tagNames,
  countSet,
  matching,
  counting,
  error,
  searchScope = "",
  showScope,
}: {
  conditions: FilterCondition[];
  matchMode: "all" | "any";
  actions: FilterAction[];
  stopProcessing: boolean;
  enabled: boolean;
  tagNames: ReadonlyMap<string, string>;
  /** The messages counted (the rule as it was when typing stopped); null while a condition still needs its value. */
  countSet: AnyMatchingSet | null;
  /** The count of `countSet`, once it is in. */
  matching: MatchingCount | undefined;
  /** A count is on its way (or typing has not stopped). */
  counting: boolean;
  error: unknown;
  /** A search's folders and dates (its `in:`, `after:`, ...), which the count is within too. */
  searchScope?: string;
  /** Say where the count looks (the "Also apply" choice says it otherwise). */
  showScope: boolean;
}) {
  const t = useTranslations("settings.filters");
  const sentence = ruleSentence({ conditions, matchMode, actions, stopProcessing, enabled }, tagNames);
  // The conditions the count was for: they may lag behind the editor while typing.
  const counted = countSet && "asFilter" in countSet ? (countSet.rule?.conditions ?? conditions) : conditions;
  const uncountable = (matching?.uncountable ?? []).map((i) => counted[i]).filter((c): c is FilterCondition => !!c);
  const query = ruleSearchQuery(conditions, matchMode, searchScope);

  let line: ReactNode = null;
  if (conditions.length === 0) {
    line = null;
  } else if (!countSet) {
    line = <span>{t("preview.incomplete")}</span>;
  } else if (counting) {
    line = (
      <span className="inline-flex items-center gap-1.5">
        <Loader2 className="size-3.5 animate-spin" aria-hidden />
        {t("preview.counting")}
      </span>
    );
  } else if (error) {
    line = <span>{t("preview.countFailed", { reason: errorMessage(error) })}</span>;
  } else if (uncountable.length > 0) {
    const clauses = uncountable.map(conditionClause).filter((c): c is string => c !== null);
    line = <span data-testid="filter-uncountable">{t("preview.uncountable", { count: clauses.length, conditions: formatList(clauses) })}</span>;
  } else if (matching) {
    const n = matching.count;
    const text = matching.capped
      ? t("preview.countCapped", { count: n })
      : matching.at_least
        ? t("preview.countAtLeast", { count: n })
        : t("preview.count", { count: n });
    line = (
      <>
        <span>{text}</span>
        {query && n > 0 && (
          <a
            href={searchLink(query)}
            target="_blank"
            rel="noopener noreferrer"
            title={t("preview.searchLinkHint")}
            data-testid="filter-preview-search"
            className="ml-2 inline-flex items-center gap-1 text-primary hover:underline"
          >
            {t("preview.searchLink")}
            <ExternalLink className="size-3" aria-hidden />
          </a>
        )}
      </>
    );
  }

  return (
    <section data-testid="filter-preview" className="space-y-1 rounded-md border border-border bg-muted/40 px-3 py-2">
      <h3 className="text-xs font-medium text-muted-foreground">{t("preview.title")}</h3>
      <p className="text-sm" data-testid="filter-summary">{sentence}</p>
      {line && (
        <p className="text-xs text-muted-foreground" data-testid="filter-count" aria-live="polite">
          {line}
        </p>
      )}
      {line && matching?.at_least && !counting && !error && uncountable.length === 0 && (
        <p className="text-xs text-muted-foreground">{t("preview.atLeastHint")}</p>
      )}
      {line && showScope && <p className="text-xs text-muted-foreground">{t("preview.countScope")}</p>}
    </section>
  );
}
