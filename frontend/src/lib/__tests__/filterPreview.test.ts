import { afterEach, describe, expect, it } from "vitest";
import { actionPhrase, conditionClause, ruleSearchQuery, ruleSentence, searchLink } from "../filterPreview";
import { resetI18nForTests } from "@/lib/i18n/runtime";
import type { Messages } from "@/lib/i18n/messages";
import sv from "@/messages/sv.json";
import type { FilterAction, FilterCondition } from "@/types/filter";

const cond = (field: FilterCondition["field"], op: FilterCondition["op"], value = ""): FilterCondition => ({ field, op, value });
const act = (action_type: FilterAction["action_type"], action_value: string | null = null): FilterAction => ({ action_type, action_value });

const rule = (conditions: FilterCondition[], actions: FilterAction[], more: Partial<Parameters<typeof ruleSentence>[0]> = {}) => ({
  conditions,
  matchMode: "all" as const,
  actions,
  stopProcessing: false,
  enabled: true,
  ...more,
});

describe("ruleSentence", () => {
  afterEach(() => resetI18nForTests());

  it("says what the rule takes and does, joined as a list", () => {
    const bills = rule([cond("from", "domain_equals", "example.com"), cond("has_attachment", "contains")], [act("move", "Bills"), act("mark_read")]);
    expect(ruleSentence(bills)).toBe("New mail where the sender is at example.com and it has an attachment: move it to Bills and mark it as read.");
  });

  it("joins with “or” when any condition is enough, and names the tag", () => {
    const r = rule([cond("subject", "contains", "invoice"), cond("subject_or_body", "contains", "receipt"), cond("size", "greater_than", "5000000")], [act("tag", "t1")], { matchMode: "any" });
    expect(ruleSentence(r, new Map([["t1", "Receipts"]]))).toBe(
      "New mail where the subject contains “invoice”, the subject or text contains “receipt”, or it's larger than 5 MB: tag it Receipts.",
    );
  });

  it("adds that later rules are skipped and that the rule is off", () => {
    const r = rule([cond("from", "not_contains", "boss@example.com")], [act("delete")], { stopProcessing: true, enabled: false });
    expect(ruleSentence(r)).toBe(
      "New mail where the sender doesn't contain “boss@example.com”: move it to the trash. Later rules don't see it. The rule is off, so it does nothing for now.",
    );
  });

  it("shows what is still to be filled in, and a rule without conditions takes all mail", () => {
    expect(ruleSentence(rule([cond("from", "contains", " ")], [act("move")]))).toBe("New mail where the sender contains “…”: move it to ….");
    expect(ruleSentence(rule([], [act("mark_starred"), act("forward", "bob@example.com")]))).toBe("All new mail: star it and forward it to bob@example.com.");
    expect(ruleSentence(rule([cond("is_reply", "contains")], []))).toBe("New mail where it's a reply: nothing yet.");
  });

  it("is put together from the language's own pieces", () => {
    resetI18nForTests("sv", sv as unknown as Messages);
    const r = rule([cond("from", "domain_equals", "example.com"), cond("subject", "not_contains", "nyhetsbrev")], [act("move", "R&AOQ-kningar"), act("mark_read")]);
    expect(ruleSentence(r)).toBe("Ny e-post där avsändaren hör till example.com och ämnet inte innehåller ”nyhetsbrev”: flytta det till Räkningar och markera det som läst.");
  });
});

describe("conditionClause and actionPhrase", () => {
  it("have words for every field, comparison and action the editor offers", () => {
    for (const field of ["from", "to", "cc", "subject", "body", "subject_or_body"] as const) {
      for (const op of ["contains", "not_contains", "equals", "not_equals", "starts_with", "ends_with", "matches_regex"] as const) {
        expect(conditionClause(cond(field, op, "x"))).toMatch(/x/);
      }
    }
    for (const field of ["has_attachment", "is_reply", "marked_spam"] as const) expect(conditionClause(cond(field, "contains"))).toBeTruthy();
    expect(conditionClause(cond("size", "less_than", "102400"))).toBe("it's smaller than 100 kB");
    expect(conditionClause(cond("to", "domain_contains", "example"))).toBe("the To address is at a domain containing “example”");
    for (const a of ["move", "mark_read", "mark_starred", "delete", "tag", "forward", "save_files"] as const) expect(actionPhrase(act(a, "v"))).toBeTruthy();
  });
});

describe("ruleSearchQuery", () => {
  it("writes the conditions as search operators, in the inbox", () => {
    expect(
      ruleSearchQuery([cond("from", "contains", "shop@example.com"), cond("subject", "not_contains", "weekly report"), cond("has_attachment", "contains"), cond("subject_or_body", "contains", "invoice")], "all"),
    ).toBe('in:INBOX from:shop@example.com -subject:"weekly report" has:attachment invoice');
    expect(ruleSearchQuery([cond("from", "domain_equals", "example.com")], "any")).toBe("in:INBOX from:@example.com");
  });

  it("keeps a search's own folders and dates instead of the inbox", () => {
    expect(ruleSearchQuery([cond("cc", "contains", "team")], "all", "in:Archive after:2026-01-01")).toBe("in:Archive after:2026-01-01 cc:team");
    expect(ruleSearchQuery([cond("cc", "contains", "team")], "all", "after:2026-01-01")).toBe("in:INBOX after:2026-01-01 cc:team");
  });

  it("is null for what a search cannot say", () => {
    expect(ruleSearchQuery([], "all")).toBeNull();
    expect(ruleSearchQuery([cond("from", "contains", "a"), cond("to", "contains", "b")], "any")).toBeNull();
    for (const c of [cond("from", "equals", "a@example.com"), cond("subject", "matches_regex", "^x"), cond("size", "greater_than", "10"), cond("is_reply", "contains"), cond("marked_spam", "contains"), cond("body", "contains", "x"), cond("subject", "contains", 'say "hi"')]) {
      expect(ruleSearchQuery([cond("from", "contains", "a"), c], "all")).toBeNull();
    }
  });

  it("links to the mail list showing it", () => {
    expect(searchLink("in:INBOX from:a b")).toBe("#/mail/INBOX?q=in%3AINBOX%20from%3Aa%20b");
  });
});
