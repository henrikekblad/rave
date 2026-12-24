import { describe, expect, it } from "vitest";
import { listTab, parseInboxTabs, shownTabs } from "../inboxTabs";
import { listScopeParams, messageListKey } from "../messageLists";
import { DEFAULT_VIEW, hashToView, viewToHash } from "../urlState";

describe("inbox tabs", () => {
  it("reads the tab setting in tab order, Gmail's default without one", () => {
    expect(parseInboxTabs(undefined)).toEqual(["promotions", "social"]);
    expect(parseInboxTabs("forums, updates,primary,spam")).toEqual(["updates", "forums"]);
    expect(parseInboxTabs("")).toEqual([]);
  });

  it("shows Primary and the chosen tabs in the inbox and folders with tabs only", () => {
    expect(shownTabs(["social"], "INBOX", [])).toEqual(["primary", "social"]);
    expect(shownTabs(["social"], "Work", ["Work"])).toEqual(["primary", "social"]);
    expect(shownTabs(["social"], "Archive", [])).toEqual([]);
    expect(shownTabs(null, "INBOX", []), "split inbox off").toEqual([]);
    expect(shownTabs([], "INBOX", []), "only Primary: no tabs").toEqual([]);
  });

  it("lists the tab picked, else Primary", () => {
    expect(listTab(["promotions"], "INBOX", [], null)).toBe("primary");
    expect(listTab(["promotions"], "INBOX", [], "promotions")).toBe("promotions");
    expect(listTab(["promotions"], "INBOX", [], "forums"), "a tab no longer shown").toBe("primary");
    expect(listTab(null, "INBOX", [], "promotions")).toBeNull();
    expect(listTab(["promotions"], "Archive", [], null)).toBeNull();
  });

  it("asks the server for the tab, each tab its own list", () => {
    expect(listScopeParams({ tab: "social", filters: ["unread"] })).toBe("&tab=social&unread=1");
    expect(messageListKey("INBOX", { tab: "primary" })).toEqual(["messages", "INBOX", "view", "|||primary"]);
    expect(messageListKey("INBOX", { tab: null })).toEqual(["messages", "INBOX"]);
    expect(messageListKey("INBOX", { source: "3" })).toEqual(["messages", "INBOX", "view", "|3|"]);
  });

  it("keeps a tab other than Primary in the URL", () => {
    const view = { ...DEFAULT_VIEW, folder: "INBOX", tab: "updates" as const };
    expect(viewToHash(view)).toBe("#/mail/INBOX?tab=updates");
    expect(hashToView("#/mail/INBOX?tab=updates")?.tab).toBe("updates");
    expect(hashToView("#/mail/INBOX?tab=primary")?.tab).toBeNull();
    expect(hashToView("#/mail/INBOX?tab=nonsense")?.tab).toBeNull();
    expect(viewToHash({ ...view, tab: null })).toBe("#/mail/INBOX");
  });
});
