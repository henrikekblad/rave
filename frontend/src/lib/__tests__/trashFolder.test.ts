import { describe, expect, it } from "vitest";
import { goToFolderName, isTrashFolder } from "@/lib/folders";
import type { Folder } from "@/types/folder";

const f = (name: string, ...attributes: string[]) => ({ name, attributes, delimiter: "/", shared: null }) as unknown as Folder;

/** Gmail as the mail server (issue #55): no folder is called Trash, Sent or Drafts. */
const GMAIL = [
  f("INBOX"),
  f("[Gmail]", "\\Noselect"),
  f("[Gmail]/All Mail", "\\All"),
  f("[Gmail]/Drafts", "\\Drafts"),
  f("[Gmail]/Sent Mail", "\\Sent"),
  f("[Gmail]/Spam", "\\Junk"),
  f("[Gmail]/Starred", "\\Flagged"),
  f("[Gmail]/Papperskorgen", "\\Trash"),
  f("Receipts"),
];

describe("isTrashFolder", () => {
  it("knows Gmail's trash by its flag, in any language", () => {
    expect(isTrashFolder(GMAIL, "[Gmail]/Papperskorgen")).toBe(true);
    for (const name of ["INBOX", "[Gmail]/All Mail", "[Gmail]/Spam", "Receipts", "Trash"]) expect(isTrashFolder(GMAIL, name), name).toBe(false);
  });

  it("is a plain Trash where the server has one, and false before the folder list has loaded", () => {
    expect(isTrashFolder([f("INBOX"), f("Trash")], "Trash")).toBe(true);
    expect(isTrashFolder(undefined, "Trash")).toBe(false);
  });
});

describe("goToFolderName", () => {
  it("opens Gmail's own Sent, Drafts and trash", () => {
    expect(goToFolderName(GMAIL, "sent")).toBe("[Gmail]/Sent Mail");
    expect(goToFolderName(GMAIL, "drafts")).toBe("[Gmail]/Drafts");
    expect(goToFolderName(GMAIL, "trash")).toBe("[Gmail]/Papperskorgen");
  });

  it("falls back to the plain name", () => {
    expect(goToFolderName([f("INBOX")], "archive")).toBe("Archive");
    expect(goToFolderName(undefined, "trash")).toBe("Trash");
  });
});
