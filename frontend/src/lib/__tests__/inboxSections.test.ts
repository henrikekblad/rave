import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { inboxViewOf, listSections, sectionKey, showsSections, type InboxView } from "@/lib/inboxSections";
import { firstSectionWins, listScopeParams, messageListKey, newestRow, refreshSectionsAfter, sectionScope } from "@/lib/messageLists";
import { useUiStore } from "@/stores/useUiStore";
import type { MessageHeader } from "@/types/message";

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

describe("inbox sections' lists after a change", () => {
  const row = (uid: number, date: string) => ({ uid, folder_name: "INBOX", date }) as unknown as MessageHeader;

  it("shows a message only in the first section that has it", () => {
    const [a, b] = [row(1, "2027-01-02T00:00:00Z"), row(2, "2027-01-01T00:00:00Z")];
    // The first section fetched again after 1 was read; Everything else not yet.
    const out = firstSectionWins([[a], [b, a]]);
    expect(out.map((l) => l.map((m) => m.uid))).toEqual([[1], [2]]);
    const same = [[a], [b]];
    expect(firstSectionWins(same)[1]).toBe(same[1]);
  });

  it("finds the newest row by date, not the first section's first", () => {
    expect(newestRow([row(9, "2027-01-01T00:00:00Z"), row(10, "2027-01-03T00:00:00Z"), row(8, "2027-01-02T00:00:00Z")])?.uid).toBe(10);
    expect(newestRow([])).toBeUndefined();
  });

  function withView(view: InboxView | null) {
    useUiStore.setState({ activeFolder: "INBOX", activeYear: null, activeTagId: null, inboxView: view });
    const client = new QueryClient();
    const spy = vi.spyOn(client, "invalidateQueries");
    return { client, spy };
  }

  it("fetches the sections again when a change moves a message between them", () => {
    let { client, spy } = withView({ type: "unread", sections: [] });
    refreshSectionsAfter(client, "INBOX", { flags: ["\\Flagged"] });
    expect(spy).not.toHaveBeenCalled();
    refreshSectionsAfter(client, "INBOX", { flags: ["\\Seen"] });
    expect(spy).toHaveBeenCalledTimes(1);
    const filter = spy.mock.calls[0][0] as unknown as { queryKey: unknown[]; predicate: (q: { queryKey: unknown[] }) => boolean };
    expect(filter.queryKey).toEqual(["messages", "INBOX", "view"]);
    expect(filter.predicate({ queryKey: messageListKey("INBOX", sectionScope({}, listSections({ type: "unread", sections: [] })[1])) as unknown[] })).toBe(true);
    expect(filter.predicate({ queryKey: messageListKey("INBOX", { source: "direct" }) as unknown[] })).toBe(false);

    ({ client, spy } = withView({ type: "starred", sections: [] }));
    refreshSectionsAfter(client, "INBOX", { flags: ["\\Flagged"] });
    expect(spy).toHaveBeenCalledTimes(1);

    ({ client, spy } = withView({ type: "sections", sections: [{ kind: "tag", id: "t1", name: "" }, { kind: "account", id: "direct", name: "" }] }));
    refreshSectionsAfter(client, "INBOX", { flags: ["\\Seen"] });
    expect(spy).not.toHaveBeenCalled();
    refreshSectionsAfter(client, "INBOX", { tag: true });
    expect(spy).toHaveBeenCalledTimes(1);

    ({ client, spy } = withView({ type: "sections", sections: [{ kind: "search", id: "3", name: "" }] }));
    refreshSectionsAfter(client, "INBOX", { flags: ["\\Seen"] });
    expect(spy).toHaveBeenCalledTimes(1);
    // Another folder, or the inbox as one list: nothing.
    refreshSectionsAfter(client, "Archive", { flags: ["\\Seen"] });
    ({ client, spy } = withView(null));
    refreshSectionsAfter(client, "INBOX", { flags: ["\\Seen"] });
    expect(spy).not.toHaveBeenCalled();
  });
});
