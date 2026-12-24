import { describe, expect, it } from "vitest";
import en from "@/messages/en.json";
import { FILES_SEARCH_TIPS, parseFilesQuery } from "@/lib/filesPlace";
import { parseSearchQuery, removeFilterFromQuery } from "@/lib/search-parser";

describe("the Files search's operators", () => {
  it("makes chips of the document fields' operators too", () => {
    const parsed = parseFilesQuery('correspondent:"Example Energy" doctype:Invoice asn:42 field:Paid:yes date:2026-03 filename:offer');
    expect(parsed.filters.map((f) => f.operator)).toEqual(["correspondent", "doctype", "asn", "field", "date", "filename"]);
  });

  it("keeps a bracketed date range in one chip, as Paperless writes it", () => {
    const q = "budget created:[-1 month to now] added:[* TO 2026-01-01] modified:2026 tag:bills";
    const parsed = parseFilesQuery(q);
    expect(parsed.filters.map((f) => [f.operator, f.value])).toEqual([
      ["created", "[-1 month to now]"],
      ["added", "[* TO 2026-01-01]"],
      ["modified", "2026"],
      ["tag", "bills"],
    ]);
    expect(parsed.text).toBe("budget");
    expect(removeFilterFromQuery(q, parsed.filters[0].raw)).toBe("budget added:[* TO 2026-01-01] modified:2026 tag:bills");
    // An unclosed bracket runs to the end; the mail search keeps its own reading.
    expect(parseFilesQuery("created:[-1 week").filters[0].value).toBe("[-1 week");
    expect(parseSearchQuery("date:[a b]").text).toBe("b]");
    // Only after a date operator: elsewhere a bracket is a character.
    const name = parseFilesQuery("name:[draft tag:bills");
    expect(name.filters.map((f) => [f.operator, f.value])).toEqual([
      ["name", "[draft"],
      ["tag", "bills"],
    ]);
    expect(parseFilesQuery("modified:[2026 to 2027] x").filters.map((f) => f.value)).toEqual(["[2026 to 2027]"]);
  });

  it("explains every operator in the help, each with its text", () => {
    const ops = FILES_SEARCH_TIPS.map((t) => t.operator);
    for (const op of ["correspondent:", "doctype:", "field:", "amount>", "asn:", "date:", "created:"]) expect(ops).toContain(op);
    const tips = en.files.search.tip as Record<string, string>;
    for (const t of FILES_SEARCH_TIPS) expect(tips[t.desc], t.desc).toBeTruthy();
  });
});
