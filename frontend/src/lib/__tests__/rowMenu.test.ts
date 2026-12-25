import { describe, expect, it } from "vitest";
import { deletesForever, rowMenuActions } from "../rowMenu";
import type { SwipeFolders } from "../swipe";

const folders: SwipeFolders = { archive: "Archive", trash: "Trash", spam: "Spam", snoozed: "Snoozed" };
const base = { unread: false, flagged: false, folders };

describe("rowMenuActions", () => {
  it("offers everything in the inbox, read/unread and star following the row", () => {
    expect(rowMenuActions({ ...base, folder: "INBOX" })).toEqual([
      "reply", "replyAll", "forward", "archive", "delete", "move", "tag", "snooze", "unread", "star", "spam", "select",
    ]);
    expect(rowMenuActions({ ...base, folder: "INBOX", unread: true, flagged: true })).toEqual([
      "reply", "replyAll", "forward", "archive", "delete", "move", "tag", "snooze", "read", "unstar", "spam", "select",
    ]);
  });

  it("puts Reply, Reply all and Forward first, also in Trash and Spam (#171)", () => {
    for (const folder of ["INBOX", "Archive", "Trash", "Spam", "Snoozed"]) {
      expect(rowMenuActions({ ...base, folder }).slice(0, 3)).toEqual(["reply", "replyAll", "forward"]);
    }
  });

  it("offers Move to tab after Move where the list has inbox tabs", () => {
    expect(rowMenuActions({ ...base, folder: "INBOX", tabs: true })).toEqual([
      "reply", "replyAll", "forward", "archive", "delete", "move", "inboxTab", "tag", "snooze", "unread", "star", "spam", "select",
    ]);
    expect(rowMenuActions({ ...base, folder: "INBOX", tabs: true, readOnly: true })).not.toContain("inboxTab");
  });

  it("has no archive in Archive, nor without an archive folder", () => {
    expect(rowMenuActions({ ...base, folder: "Archive" })).not.toContain("archive");
    expect(rowMenuActions({ ...base, folder: "INBOX", folders: { ...folders, archive: null } })).not.toContain("archive");
  });

  it("offers Not spam instead of spam in Spam, and neither without a spam folder", () => {
    const inSpam = rowMenuActions({ ...base, folder: "Spam" });
    expect(inSpam).toContain("notSpam");
    expect(inSpam).not.toContain("spam");
    const none = rowMenuActions({ ...base, folder: "INBOX", folders: { ...folders, spam: null } });
    expect(none).not.toContain("spam");
    expect(none).not.toContain("notSpam");
  });

  it("does not snooze in Trash, and unsnoozes in Snoozed", () => {
    expect(rowMenuActions({ ...base, folder: "Trash" })).not.toContain("snooze");
    const snoozed = rowMenuActions({ ...base, folder: "Snoozed" });
    expect(snoozed).toContain("unsnooze");
    expect(snoozed).toContain("snooze");
    expect(rowMenuActions({ ...base, folder: "INBOX" })).not.toContain("unsnooze");
  });

  it("leaves only read/unread and Select in a read-only shared folder", () => {
    expect(rowMenuActions({ ...base, folder: "Shared/team/INBOX", readOnly: true })).toEqual(["reply", "replyAll", "forward", "unread", "select"]);
  });

  it("offers Assign in a shared folder the user can edit, after Tags", () => {
    const actions = rowMenuActions({ ...base, folder: "shared/team@example.com", shared: true });
    expect(actions.indexOf("assign")).toBe(actions.indexOf("tag") + 1);
    expect(rowMenuActions({ ...base, folder: "shared/team@example.com", shared: true, readOnly: true })).not.toContain("assign");
    expect(rowMenuActions({ ...base, folder: "INBOX" })).not.toContain("assign");
  });

  it("has no Select on a line of a conversation", () => {
    expect(rowMenuActions({ ...base, folder: "INBOX", single: true })).not.toContain("select");
  });

  it("does not snooze drafts or report them as spam", () => {
    const drafts = rowMenuActions({ ...base, folder: "Drafts", drafts: true });
    expect(drafts).not.toContain("snooze");
    expect(drafts).not.toContain("spam");
    expect(drafts).toContain("delete");
    expect(drafts).not.toContain("reply");
    expect(drafts).not.toContain("replyAll");
    expect(drafts).not.toContain("forward");
  });
});

describe("deletesForever", () => {
  it("is true in Trash or without a trash folder", () => {
    expect(deletesForever("INBOX", folders)).toBe(false);
    expect(deletesForever("Trash", folders)).toBe(true);
    expect(deletesForever("INBOX", { ...folders, trash: null })).toBe(true);
  });
});
