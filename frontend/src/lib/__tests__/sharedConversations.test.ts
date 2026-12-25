import { describe, expect, it } from "vitest";

import { listScopeParams, messageListKey } from "@/lib/messageLists";
import { answeredBy, isMe, memberName, othersOn, presenceClientId, threadKeysOf, type Present } from "@/lib/sharedConversations";

describe("shared mailbox conversations (pure parts)", () => {
  it("names members by the part before the @", () => {
    expect(memberName("alice@example.com")).toBe("alice");
    expect(memberName("nobody")).toBe("nobody");
    expect(isMe("Alice@Example.com", "alice@example.com")).toBe(true);
    expect(isMe("alice@example.com", null)).toBe(false);
  });

  it("lists the others in a conversation, writers first", () => {
    const people: Present[] = [
      { login: "carol@example.com", thread: "<t>", state: "viewing" },
      { login: "alice@example.com", thread: "<t>", state: "replying" },
      { login: "bob@example.com", thread: "<t>", state: "replying" },
      { login: "dave@example.com", thread: "<u>", state: "viewing" },
    ];
    expect(othersOn(people, "<t>", "ALICE@example.com").map((p) => p.login)).toEqual(["bob@example.com", "carol@example.com"]);
    expect(othersOn(people, null, "alice@example.com")).toEqual([]);
    expect(othersOn(undefined, "<t>", "alice@example.com")).toEqual([]);
  });

  it("gives each member who answered once, newest first", () => {
    const a = (member: string, at: number) => ({ thread_id: "<t>", in_reply_to: `<m${at}>`, member, answered_at: at });
    expect(answeredBy({ thread: "<t>", answers: [a("bob@example.com", 3), a("alice@example.com", 2), a("bob@example.com", 1)] })).toEqual(["bob@example.com", "alice@example.com"]);
    expect(answeredBy(undefined)).toEqual([]);
  });

  it("keys a page by its thread keys, sorted and once", () => {
    expect(threadKeysOf([{ thread_key: "<b>" }, { thread_key: "<a>" }, { thread_key: "<b>" }, {}])).toEqual(["<a>", "<b>"]);
  });

  it("keeps one presence id per tab", () => {
    const id = presenceClientId();
    expect(id).toMatch(/^[A-Za-z0-9_-]{1,64}$/);
    expect(presenceClientId()).toBe(id);
  });

  it("puts Assigned to me / Unassigned in the list's key and query", () => {
    expect(messageListKey("shared/team@example.com", { assigned: "me" })).toEqual(["messages", "shared/team@example.com", "view", "||" + "|assigned:me"]);
    expect(messageListKey("shared/team@example.com", { assigned: null })).toEqual(["messages", "shared/team@example.com"]);
    expect(messageListKey("INBOX", { filters: ["unread"], tab: "social", assigned: "none" })).toEqual(["messages", "INBOX", "view", "||unread|social|assigned:none"]);
    expect(listScopeParams({ assigned: "none", filters: ["flagged"] })).toBe("&flagged=1&assigned=none");
    expect(listScopeParams({ assigned: null })).toBe("");
  });
});
