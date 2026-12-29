import { describe, expect, it } from "vitest";
import { effectiveSwipeAction, findSpecialFolder, type SwipeFolders } from "@/lib/swipe";
import { goToFolderName } from "@/lib/folders";
import { combinedFolders, ownFolder } from "@/lib/combinedFolders";
import type { Folder } from "@/types/folder";

type Role = "archive" | "trash" | "spam";
const f = (name: string, ...attributes: string[]) => ({ name, attributes, delimiter: "/", shared: null }) as unknown as Folder;
/** A folder the server names the archive, trash or spam folder (`role`, GET /api/folders). */
const as = (role: Role, folder: Folder): Folder => ({ ...folder, role });

/**
 * Gmail as the mail server (issue #287): no archive folder, so the server
 * names All Mail (`\All`) the archive, in English or localized.
 */
function gmail(allMail = "[Gmail]/All Mail", trash = "[Gmail]/Trash"): Folder[] {
  return [
    f("INBOX", "\\HasNoChildren"),
    f("[Gmail]", "\\HasChildren", "\\Noselect"),
    as("archive", f(allMail, "\\All", "\\HasNoChildren")),
    f("[Gmail]/Drafts", "\\Drafts", "\\HasNoChildren"),
    f("[Gmail]/Sent Mail", "\\Sent", "\\HasNoChildren"),
    as("spam", f("[Gmail]/Spam", "\\Junk", "\\HasNoChildren")),
    f("[Gmail]/Starred", "\\Flagged", "\\HasNoChildren"),
    as("trash", f(trash, "\\Trash", "\\HasNoChildren")),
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
  it("is All Mail when the server names it, in any language", () => {
    expect(findSpecialFolder(gmail(), "archive")).toBe("[Gmail]/All Mail");
    expect(findSpecialFolder(gmail("[Gmail]/Alla mail", "[Gmail]/Papperskorgen"), "archive")).toBe("[Gmail]/Alla mail");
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

  it("is none where the server names no archive: a virtual \\All (Dovecot) refuses mail, so the swipe deletes", () => {
    const dovecot = [f("INBOX"), f("Virtual/All", "\\All"), as("trash", f("Trash", "\\Trash"))];
    expect(findSpecialFolder(dovecot, "archive")).toBeNull();
    expect(goToFolderName(dovecot, "archive")).toBe("Archive");
    expect(effectiveSwipeAction("archive", "INBOX", swipeFolders(dovecot))).toBe("delete");
  });

  it("a shared mailbox keeps its own archive, never the member's All Mail", () => {
    const shared = { name: "shared/team", attributes: [], delimiter: "/", shared: { mailbox_id: 3 } } as unknown as Folder;
    expect(findSpecialFolder([...gmail(), shared], "archive", "shared/team")).toBeNull();
  });
});
