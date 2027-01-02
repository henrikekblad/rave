/**
 * Language pairs and the way from one language to another.
 *
 * Bergamot's models all have English on one side (backend
 * `translate::models`): sv → de goes sv → en → de, two models in a row.
 * LibreTranslate goes through English itself, so only its own pairs count.
 */

/** The pivot language of Mozilla's models. */
export const PIVOT = "en";

export interface LanguagePair {
  from: string;
  to: string;
}

/** A model's key, as the worker knows it. */
export function pairKey(from: string, to: string): string {
  return `${from}>${to}`;
}

/**
 * The pairs to go through from `from` to `to`: one, or two through English
 * (`pivot`); null when there is no way (or nothing to translate).
 */
export function translationPath(pairs: readonly LanguagePair[], from: string, to: string, pivot: boolean): LanguagePair[] | null {
  if (!from || !to || from === to) return null;
  const has = (a: string, b: string) => pairs.some((p) => p.from === a && p.to === b);
  if (has(from, to)) return [{ from, to }];
  if (pivot && from !== PIVOT && to !== PIVOT && has(from, PIVOT) && has(PIVOT, to)) {
    return [
      { from, to: PIVOT },
      { from: PIVOT, to },
    ];
  }
  return null;
}

/** The languages that can be translated into `to` (directly or through English), sorted. */
export function sourceLanguages(pairs: readonly LanguagePair[], to: string, pivot: boolean): string[] {
  const all = new Set(pairs.map((p) => p.from));
  return [...all].filter((from) => translationPath(pairs, from, to, pivot) !== null).sort();
}

/**
 * A language's name in the interface's language (`sv` is "Swedish" in
 * English, "svenska" in Swedish), the code when the browser has none.
 * `capitalize` for a name that stands alone (a list), not in a sentence.
 */
export function languageName(code: string, locale: string, capitalize = false): string {
  try {
    const name = new Intl.DisplayNames([locale], { type: "language" }).of(code);
    if (!name || name === code) return code;
    return capitalize ? name.charAt(0).toLocaleUpperCase(locale) + name.slice(1) : name;
  } catch {
    return code;
  }
}

/** The never-translate list from its setting ("de,sv"). */
export function parseNever(value: string | undefined | null): string[] {
  return (value ?? "").split(",").map((s) => s.trim()).filter(Boolean);
}

/** The setting with `code` added or removed (sorted, no repeats, as the server keeps it). */
export function neverWith(value: string | undefined | null, code: string, never: boolean): string {
  const set = new Set(parseNever(value));
  if (never) set.add(code);
  else set.delete(code);
  return [...set].sort().join(",");
}
