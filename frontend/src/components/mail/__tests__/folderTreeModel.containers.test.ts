import { describe, expect, it } from "vitest";
import type { Folder } from "@/types/folder";
import { buildFolderTree, type TreeNode } from "@/components/mail/folderTreeModel";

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

const shape = (nodes: TreeNode[]): unknown[] =>
  nodes.map((n) => (n.children.length ? { [n.displayName]: shape(n.children) } : n.displayName));

// Stalwart lists a group's folders below two \Noselect folders, which the
// server's list leaves out.
const stalwart: Folder[] = [
  folder("INBOX"),
  folder("Drafts", { attributes: ["\\Drafts"] }),
  folder("Bills"),
  folder("Shared Folders/family@example.com/INBOX", { unread_count: 1 }),
  folder("Shared Folders/family@example.com/Drafts"),
];

describe("folders whose parent the server did not list", () => {
  it("go under container rows instead of among the user's own folders", () => {
    const tree = buildFolderTree(stalwart, { containers: true });
    expect(shape(tree)).toEqual(["INBOX", "Drafts", "Bills", { "Shared Folders": [{ "family@example.com": ["Drafts", "INBOX"] }] }]);
    const container = tree[3];
    expect(container.folder.attributes).toEqual(["\\Noselect"]);
    expect(container.children[0].children.map((n) => n.depth)).toEqual([2, 2]);
  });

  it("stay roots without containers (a shared mailbox's tree)", () => {
    expect(shape(buildFolderTree(stalwart)).filter((n) => n === "INBOX")).toHaveLength(2);
  });

  it("keep Gmail's special folders next to the Inbox", () => {
    const tree = buildFolderTree(
      [folder("INBOX"), folder("[Gmail]/Sent Mail", { attributes: ["\\Sent"] }), folder("[Gmail]/All Mail", { attributes: ["\\All"] })],
      { containers: true },
    );
    expect(tree.map((n) => n.folder.name)).toEqual(["INBOX", "[Gmail]/Sent Mail", "[Gmail]/All Mail"]);
  });
});
