import { describe, expect, it } from "vitest";

import { shareListRows, type MessageListData } from "@/lib/messageLists";
import type { MessageSummary } from "@/types/generated/MessageSummary";

let minted = 0;
/** A row as the server sends it: a new folder token in every response. */
function row(uid: number, extra: Partial<MessageSummary> = {}): MessageSummary {
  return {
    uid,
    folder_id: `token-${++minted}`,
    folder_name: "INBOX",
    subject: `Subject ${uid}`,
    from_address: "alice@example.com",
    from_name: "Alice",
    to_addresses: "bob@example.com",
    date: "2027-03-01T09:00:00Z",
    flags: "",
    size: 100,
    has_attachments: false,
    snippet: "",
    reaction: null,
    tags: [],
    thread_count: 1,
    unread_count: 0,
    fetched_from: null,
    ...extra,
  };
}

function list(rows: MessageSummary[]): MessageListData {
  return {
    pages: [{ messages: rows, total_count: rows.length, page: 0, per_page: 50, syncing: false, folder_unread: 0 }],
    pageParams: [0],
  };
}

describe("shareListRows", () => {
  it("keeps unchanged rows, with their older tokens, across a refresh that mints new ones", () => {
    const old = list([row(3), row(2), row(1)]);
    // New mail on top, uid 2 read meanwhile; every token is new.
    const fresh = list([row(4), row(3), row(2, { flags: "\\Seen" }), row(1)]);
    const shared = shareListRows(old, fresh) as MessageListData;
    const [o, s] = [old.pages[0].messages, shared.pages[0].messages];
    expect(s.map((m) => m.uid)).toEqual([4, 3, 2, 1]);
    expect(s[1]).toBe(o[0]);
    expect(s[3]).toBe(o[2]);
    // A changed row is a new object; it may carry the older token, which is as good.
    expect(s[2]).not.toBe(o[1]);
    expect(s[2].flags).toBe("\\Seen");
    expect(s[2].folder_id).toBe(o[1].folder_id);
    expect(s[0]).toBe(fresh.pages[0].messages[0]);
  });

  it("returns the cached list itself when only the tokens changed", () => {
    const old = list([row(2), row(1)]);
    const fresh = list([row(2), row(1)]);
    expect(shareListRows(old, fresh)).toBe(old);
  });

  it("matches rows by folder and UID, not by UID alone", () => {
    const old = list([row(1, { folder_name: "Archive" })]);
    const fresh = list([row(1)]);
    const shared = shareListRows(old, fresh) as MessageListData;
    expect(shared.pages[0].messages[0]).toBe(fresh.pages[0].messages[0]);
  });

  it("takes the fresh data as it is without a cached list", () => {
    const fresh = list([row(1)]);
    expect(shareListRows(undefined, fresh)).toBe(fresh);
  });
});
