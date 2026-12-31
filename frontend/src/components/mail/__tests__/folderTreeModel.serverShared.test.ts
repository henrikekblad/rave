import { describe, expect, it } from "vitest";
import type { Folder } from "@/types/folder";
import { buildFolderTree, type TreeNode } from "@/components/mail/folderTreeModel";
import { findInbox, findSpecialFolder } from "@/lib/swipe";

const folder = (name: string, patch: Partial<Folder> = {}): Folder => ({
  id: name,
  name,
  delimiter: "/",
  attributes: [],
  is_subscribed: true,
  total_count: 0,
  unread_count: 0,
  recent_messages: [],
  ...patch,
});

const family = "Shared Folders/family@example.com";
const sales = "Shared Folders/sales@example.com";
const inTree = (root: string, name: string, kind?: string): Folder =>
  folder(`${root}/${name}`, { server_shared: { root, ...(kind ? { kind } : {}) } });

// A Stalwart group as GET /api/folders lists it (#327): no special-use flags
// on the group's folders, the server names their kind.
const folders: Folder[] = [
  folder("INBOX"),
  folder("Deleted Items", { attributes: ["\\Trash"], role: "trash" }),
  folder("Junk Mail", { attributes: ["\\Junk"], role: "spam" }),
  folder("Archive", { attributes: ["\\Archive"], role: "archive" }),
  inTree(family, "Bills"),
  inTree(family, "Deleted Items", "trash"),
  inTree(family, "Drafts", "drafts"),
  inTree(family, "INBOX", "inbox"),
  inTree(family, "Junk Mail", "junk"),
  inTree(family, "Sent Items", "sent"),
  inTree(sales, "INBOX", "inbox"),
];

const shape = (nodes: TreeNode[]): unknown[] =>
  nodes.map((n) => (n.children.length ? { [n.displayName]: shape(n.children) } : n.displayName));

describe("a server-shared group in the folder tree", () => {
  it("sorts the group's folders by their kind, as the user's own, not by name", () => {
    const tree = buildFolderTree(folders, { containers: true });
    const group = tree.find((n) => n.displayName === "Shared Folders")!.children.find((n) => n.displayName === "family@example.com")!;
    expect(shape(group.children)).toEqual(["INBOX", "Drafts", "Sent Items", "Junk Mail", "Deleted Items", "Bills"]);
  });
});

describe("special folders of a server-shared group", () => {
  it("are the group's own for mail in it, so Delete and Spam keep it in the group", () => {
    expect(findSpecialFolder(folders, "trash", `${family}/INBOX`)).toBe(`${family}/Deleted Items`);
    expect(findSpecialFolder(folders, "spam", `${family}/Bills`)).toBe(`${family}/Junk Mail`);
    expect(findInbox(folders, `${family}/Junk Mail`)).toBe(`${family}/INBOX`);
  });

  it("are none in a group without them: Delete asks and deletes for good, no Spam", () => {
    expect(findSpecialFolder(folders, "trash", `${sales}/INBOX`)).toBeNull();
    expect(findSpecialFolder(folders, "spam", `${sales}/INBOX`)).toBeNull();
  });

  it("leave the archive and the user's own folders as they were", () => {
    expect(findSpecialFolder(folders, "archive", `${family}/INBOX`)).toBe("Archive");
    expect(findSpecialFolder(folders, "trash", "INBOX")).toBe("Deleted Items");
    expect(findSpecialFolder(folders, "trash")).toBe("Deleted Items");
  });
});
