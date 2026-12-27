import { describe, expect, it } from "vitest";
import { effectiveSwipeAction, findSpecialFolder, type SwipeFolders } from "@/lib/swipe";
import { goToFolderName } from "@/lib/folders";
import { combinedFolders, ownFolder } from "@/lib/combinedFolders";
import type { Folder } from "@/types/folder";

const f = (name: string, ...attributes: string[]) => ({ name, attributes, delimiter: "/", shared: null }) as unknown as Folder;

/**
 * Gmail as the mail server (issue #287): no archive folder, so All Mail
 * (`\All`) is the archive, in English or localized.
 */
function gmail(allMail = "[Gmail]/All Mail", trash = "[Gmail]/Trash"): Folder[] {
  return [
    f("INBOX", "\\HasNoChildren"),
    f("[Gmail]", "\\HasChildren", "\\Noselect"),
    f(allMail, "\\All", "\\HasNoChildren"),
    f("[Gmail]/Drafts", "\\Drafts", "\\HasNoChildren"),
    f("[Gmail]/Sent Mail", "\\Sent", "\\HasNoChildren"),
    f("[Gmail]/Spam", "\\Junk", "\\HasNoChildren"),
    f("[Gmail]/Starred", "\\Flagged", "\\HasNoChildren"),
    f(trash, "\\Trash", "\\HasNoChildren"),
    f("Receipts", "\\HasNoChildren"),
  ];
}

const swipeFolders = (folders: Folder[]): SwipeFolders => ({
  archive: findSpecialFolder(folders, "archive"),
  trash: findSpecialFolder(folders, "trash"),
  spam: findSpecialFolder(folders, "spam"),
  snoozed: "Snoozed",
});

describe("the archive on Gmail (issue #287)", () => {
  it("is All Mail, found by its flag in any language", () => {
    expect(findSpecialFolder(gmail(), "archive")).toBe("[Gmail]/All Mail");
    expect(findSpecialFolder(gmail("[Gmail]/Alla mail", "[Gmail]/Papperskorgen"), "archive")).toBe("[Gmail]/Alla mail");
    expect(findSpecialFolder(gmail("[Google Mail]/Tous les messages"), "archive")).toBe("[Google Mail]/Tous les messages");
  });

  it("the archive swipe archives there instead of deleting, and does nothing in All Mail", () => {
    const folders = swipeFolders(gmail());
    expect(effectiveSwipeAction("archive", "INBOX", folders)).toBe("archive");
    expect(effectiveSwipeAction("archive", "Receipts", folders)).toBe("archive");
    expect(effectiveSwipeAction("archive", "[Gmail]/All Mail", folders)).toBe("none");
  });

  it("Go to Archive opens All Mail, and All Archive gathers it", () => {
    expect(goToFolderName(gmail(), "archive")).toBe("[Gmail]/All Mail");
    expect(goToFolderName(gmail("[Gmail]/Alla mail"), "archive")).toBe("[Gmail]/Alla mail");
    expect(ownFolder(gmail(), "archive")).toBe("[Gmail]/All Mail");
    expect(combinedFolders(gmail(), "archive").map((c) => c.folder.name)).toEqual(["[Gmail]/All Mail"]);
  });

  it("a real archive wins over All Mail, as on Dovecot", () => {
    expect(findSpecialFolder([...gmail(), f("Saved", "\\Archive")], "archive")).toBe("Saved");
    expect(findSpecialFolder([...gmail(), f("Archive")], "archive")).toBe("Archive");
    expect(findSpecialFolder([...gmail(), f("Archives")], "archive")).toBe("Archives");
    const dovecot = [f("INBOX"), f("Archive", "\\Archive"), f("Virtual/All", "\\All"), f("Trash", "\\Trash")];
    expect(findSpecialFolder(dovecot, "archive")).toBe("Archive");
    expect(goToFolderName(dovecot, "archive")).toBe("Archive");
  });

  it("is none on a mailbox with neither, or only an \\All that cannot hold mail", () => {
    expect(findSpecialFolder([f("INBOX"), f("Sent", "\\Sent")], "archive")).toBeNull();
    expect(findSpecialFolder([f("INBOX"), f("All", "\\All", "\\Noselect")], "archive")).toBeNull();
    const none = swipeFolders([f("INBOX"), f("Trash", "\\Trash")]);
    expect(effectiveSwipeAction("archive", "INBOX", none)).toBe("delete");
  });

  it("a shared mailbox keeps its own archive, never the member's All Mail", () => {
    const shared = { name: "shared/team", attributes: [], delimiter: "/", shared: { mailbox_id: 3 } } as unknown as Folder;
    expect(findSpecialFolder([...gmail(), shared], "archive", "shared/team")).toBeNull();
  });
});
