import { describe, expect, it } from "vitest";
import en from "@/messages/en.json";
import { FILES_SEARCH_TIPS, parseFilesQuery } from "@/lib/filesPlace";

describe("the Files search's operators", () => {
  it("makes chips of the document fields' operators too", () => {
    const parsed = parseFilesQuery('correspondent:"Example Energy" doctype:Invoice asn:42 field:Paid:yes date:2026-03 filename:offer');
    expect(parsed.filters.map((f) => f.operator)).toEqual(["correspondent", "doctype", "asn", "field", "date", "filename"]);
  });

  it("explains every operator in the help, each with its text", () => {
    const ops = FILES_SEARCH_TIPS.map((t) => t.operator);
    for (const op of ["correspondent:", "doctype:", "field:", "amount>", "asn:", "date:"]) expect(ops).toContain(op);
    const tips = en.files.search.tip as Record<string, string>;
    for (const t of FILES_SEARCH_TIPS) expect(tips[t.desc], t.desc).toBeTruthy();
  });
});
