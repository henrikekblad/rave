import { describe, expect, it } from "vitest";
import type { Folder } from "@/types/folder";
import { combinedCount, combinedFolders, combinedKindOf, combinedQuery, combinedSourceLabel } from "@/lib/combinedFolders";
import { MAILBOX_SOURCE } from "@/lib/accountColours";
import type { MailSourcesState } from "@/hooks/useMailSources";

function folder(name: string, over: Partial<Folder> = {}): Folder {
  return {
    id: `id-${name}` as Folder["id"],
    name,
    delimiter: "/",
    attributes: [],
    is_subscribed: true,
    total_count: 0,
    unread_count: 0,
    recent_messages: [],
    ...over,
  };
}

const team = (leaf: string, kind?: string, over: Partial<Folder> = {}) =>
  folder(leaf ? `shared/team@example.com/${leaf}` : "shared/team@example.com", {
    shared: { mailbox_id: 7, mailbox_name: "Team", kind, rights: "send" },
    ...over,
  });

const FOLDERS: Folder[] = [
  folder("INBOX"),
  folder("Archive", { attributes: ["\\Archive"], unread_count: 2, role: "archive" }),
  folder("Archive/2023", { unread_count: 1 }),
  folder("Drafts", { attributes: ["\\Drafts"], total_count: 3 }),
  folder("Skickat", { attributes: ["\\Sent"] }),
  folder("Skickat/2019", { unread_count: 1 }),
  folder("Skickat/Old", { attributes: ["\\Noselect"] }),
  folder("Sentimental"),
  team("", "inbox"),
  team("Sent", "sent", { unread_count: 4 }),
  team("Drafts", "drafts", { total_count: 1 }),
];

describe("combined views (#267)", () => {
  it("are the searches in:all-sent, in:all-drafts and in:all-archive", () => {
    expect(combinedQuery("sent")).toBe("in:all-sent");
    expect(combinedKindOf(" IN:All-Drafts ")).toBe("drafts");
    // Narrowed by a quick filter it is still that view; with words it is a search.
    expect(combinedKindOf("in:all-archive is:unread")).toBe("archive");
    expect(combinedKindOf("in:all-archive invoice")).toBeNull();
    expect(combinedKindOf("-in:all-sent")).toBeNull();
    expect(combinedKindOf("in:sent")).toBeNull();
  });

  it("gather the own folder of the kind, each shared mailbox's, and the folders under them", () => {
    const names = (kind: "sent" | "drafts" | "archive") => combinedFolders(FOLDERS, kind).map((e) => e.folder.name);
    expect(names("sent")).toEqual(["Skickat", "Skickat/2019", "shared/team@example.com/Sent"]);
    expect(names("drafts")).toEqual(["Drafts", "shared/team@example.com/Drafts"]);
    expect(names("archive")).toEqual(["Archive", "Archive/2023"]);
  });

  it("count unread mail, and for drafts the drafts waiting", () => {
    expect(combinedCount(combinedFolders(FOLDERS, "sent"), "sent")).toBe(5);
    expect(combinedCount(combinedFolders(FOLDERS, "drafts"), "drafts")).toBe(4);
    expect(combinedCount(combinedFolders(FOLDERS, "archive"), "archive")).toBe(3);
  });

  it("name each row's account or mailbox, and the folder under the one of its kind", () => {
    const sources: MailSourcesState = {
      shown: false,
      accounts: new Map([["Work", { label: "Work", full: "Work (alice@work.example.com)", provider: "generic" }]]),
      dots: {
        mailbox: { label: "alice@example.com", colour: null },
        deliverFolders: new Set(),
        byAddress: new Map([["alice@work.example.com", "Work"], ["alice@example.com", MAILBOX_SOURCE]]),
      },
    };
    const sent = combinedFolders(FOLDERS, "sent");
    const label = (row: Parameters<typeof combinedSourceLabel>[0], kind: "sent" | "archive" = "sent", entries = sent) =>
      combinedSourceLabel(row, kind, entries, sources, "alice@example.com");
    expect(label({ folder_name: "shared/team@example.com/Sent", from_address: "team@example.com" })).toBe("Team");
    expect(label({ folder_name: "Skickat", from_address: "ALICE@work.example.com" })).toBe("Work");
    expect(label({ folder_name: "Skickat", from_address: "alice@example.com" })).toBe("alice@example.com");
    expect(label({ folder_name: "Skickat/2019", from_address: "alice@work.example.com" })).toBe("Work · 2019");
    // The archive: the account the mail came to.
    const archive = combinedFolders(FOLDERS, "archive");
    expect(label({ folder_name: "Archive", from_address: "bob@example.com", fetched_from: "Work" }, "archive", archive)).toBe("Work");
    expect(label({ folder_name: "Archive/2023", from_address: "bob@example.com" }, "archive", archive)).toBe("alice@example.com · 2023");
  });
});
