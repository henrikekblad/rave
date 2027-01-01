import { describe, expect, it } from "vitest";
import { inboxViewOf, listSections, sectionKey, showsSections } from "@/lib/inboxSections";
import { listScopeParams, messageListKey, sectionScope } from "@/lib/messageLists";

describe("inbox sections (#200)", () => {
  it("Unread first and Starred first: the mail, then everything else without it", () => {
    const unread = listSections({ type: "unread", sections: [] });
    expect(unread.map((s) => [s.spec, s.except])).toEqual([["unread", []], [null, ["unread"]]]);
    expect(unread.map(sectionKey)).toEqual(["unread", "rest"]);
    const starred = listSections({ type: "starred", sections: [] });
    expect(starred.map((s) => [s.spec, s.except])).toEqual([["starred", []], [null, ["starred"]]]);
  });

  it("Sections: each leaves out those before it, and everything else all of them", () => {
    const sections = listSections({
      type: "sections",
      sections: [
        { kind: "search", id: "3", name: "" },
        { kind: "tag", id: "t1", name: "Work" },
        { kind: "account", id: "direct", name: "" },
        // The same tag again: it would always be empty.
        { kind: "tag", id: "t1", name: "Again" },
      ],
    });
    expect(sections.map((s) => [s.spec, s.except])).toEqual([
      ["search:3", []],
      ["tag:t1", ["search:3"]],
      ["source:direct", ["search:3", "tag:t1"]],
      [null, ["search:3", "tag:t1", "source:direct"]],
    ]);
  });

  it("reads the stored type: Default, and Sections without any, are one list", () => {
    expect(inboxViewOf("default", [])).toBeNull();
    expect(inboxViewOf(undefined, undefined)).toBeNull();
    expect(inboxViewOf("priority", [])).toBeNull();
    expect(inboxViewOf("sections", [])).toBeNull();
    expect(inboxViewOf("unread", undefined)).toEqual({ type: "unread", sections: [] });
    const five = Array.from({ length: 5 }, (_, i) => ({ kind: "tag" as const, id: `t${i}`, name: "" }));
    expect(inboxViewOf("sections", five)?.sections).toHaveLength(4);
  });

  it("applies to the inbox only (the unified one and an account's), not a year or a tag's list", () => {
    const view = { type: "unread" as const, sections: [] };
    expect(showsSections(view, "INBOX", null, false)).toBe(true);
    expect(showsSections(view, "Archive", null, false)).toBe(false);
    expect(showsSections(view, "INBOX", 2025, false)).toBe(false);
    expect(showsSections(view, "INBOX", null, true)).toBe(false);
    expect(showsSections(null, "INBOX", null, false)).toBe(false);
  });

  it("gives each section its own list, with the quick filters and the account of the inbox shown", () => {
    const [first, rest] = listSections({ type: "sections", sections: [{ kind: "tag", id: "t1", name: "" }] });
    const base = { source: "2", filters: ["attachments" as const] };
    expect(messageListKey("INBOX", sectionScope(base, first))).toEqual(["messages", "INBOX", "view", "|2|attachments|section:tag:t1|except:"]);
    expect(messageListKey("INBOX", sectionScope(base, rest))).toEqual(["messages", "INBOX", "view", "|2|attachments|section:|except:tag:t1"]);
    expect(listScopeParams(sectionScope(base, first))).toBe("&source=2&has_attachment=1&section=tag%3At1");
    expect(listScopeParams(sectionScope({}, rest))).toBe("&except=tag%3At1");
  });
});
