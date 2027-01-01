import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Folder } from "@/types/folder";
import type { MessageHeader, ThreadMessage } from "@/types/message";
import { outgoingFolders } from "@/lib/outgoingFolders";
import { ConversationSubRow } from "../ConversationSubRow";
import { MessageListItem } from "../MessageListItem";

// In Sent and Drafts the sender is always the user: rows there say whom the message is to.

vi.mock("@/hooks/useMessages", () => ({
  usePrefetchMessage: () => () => {},
  useUpdateFlags: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/hooks/useSenderImage", () => ({ useSenderImage: () => null }));
vi.mock("@/hooks/useRelaySenders", () => ({ useRelayPerson: () => null }));
vi.mock("../SharedConversation", () => ({ SharedRowChips: () => null }));
vi.mock("../MailSource", () => ({ AccountDot: () => null, MailSourceIcon: () => null }));

const bob = { name: "Bob", address: "bob@example.com" };
const carol = { name: null, address: "carol@example.com" };

const message = (to: unknown[] | "") =>
  ({
    uid: 1,
    folder_name: "Sent",
    subject: "Hello",
    from_name: "Alice",
    from_address: "alice@example.com",
    to_addresses: to === "" ? "" : JSON.stringify(to),
    date: "2026-03-14T00:00:00Z",
    flags: "\\Seen",
    size: 0,
    has_attachments: false,
    snippet: "",
    reaction: null,
    tags: [],
    thread_count: 1,
    unread_count: 0,
  }) as unknown as MessageHeader;

function row(to: unknown[] | "", props: Partial<React.ComponentProps<typeof MessageListItem>> = {}) {
  return render(
    <MessageListItem
      message={message(to)}
      isSelected={false}
      density="comfortable"
      onClick={vi.fn()}
      bulkSelectMode={false}
      isBulkSelected={false}
      onBulkToggle={vi.fn()}
      effectiveAnimationMode="off"
      showAvatar
      {...props}
    />,
  );
}

describe("recipients in Sent and Drafts", () => {
  it.each([
    ["comfortable", { density: "comfortable" }],
    ["compact", { density: "compact" }],
    ["phone", { mobile: true }],
  ] as const)("the %s row shows the recipient and their circle", (_, layout) => {
    row([bob], { outgoing: "sent", ...layout });
    expect(screen.getByText("To: Bob")).toBeTruthy();
    expect(screen.queryByText("Alice")).toBeNull();
    expect(screen.getByTestId("sender-avatar").textContent).toBe("B");
  });

  it("counts further recipients, names them in the tooltip, and uses the address without a name", () => {
    row([carol, bob], { outgoing: "sent" });
    expect(screen.getByText("To: carol@example.com +1 more").title).toBe("carol@example.com, Bob");
  });

  it("other folders keep the sender", () => {
    row([bob]);
    expect(screen.getByText("Alice")).toBeTruthy();
  });

  it("without a To, a draft says so and a sent message keeps its sender", () => {
    const draft = row([], { outgoing: "drafts" });
    expect(screen.getByText("(no recipient)")).toBeTruthy();
    draft.unmount();
    row("", { outgoing: "sent" });
    expect(screen.getByText("Alice")).toBeTruthy();
  });

  it("a conversation's line does the same", () => {
    render(
      <ConversationSubRow
        message={message([bob]) as unknown as ThreadMessage}
        outgoing="sent"
        activeFolder="Sent"
        isSelected={false}
        isCursor={false}
        density="comfortable"
        mobile={false}
        onOpen={vi.fn()}
      />,
    );
    expect(screen.getByText("To: Bob")).toBeTruthy();
  });
});

describe("outgoingFolders", () => {
  const folder = (name: string, over: Partial<Folder> = {}) => ({ name, delimiter: "/", attributes: [], ...over }) as unknown as Folder;

  it("has Sent and Drafts by special use or name, the folders under them and the shared mailboxes'", () => {
    const team = (kind: string) => ({ shared: { mailbox_id: 7, mailbox_name: "Team", kind, rights: "send" } }) as Partial<Folder>;
    const found = outgoingFolders([
      folder("INBOX"),
      folder("Verzonden", { attributes: ["\\Sent"] }),
      folder("Verzonden/2019"),
      folder("Drafts"),
      folder("Sentimental"),
      folder("shared/team@example.com/Sent", team("sent")),
      folder("shared/team@example.com", team("inbox")),
    ]);
    expect([...found]).toEqual([
      ["Verzonden", "sent"],
      ["Verzonden/2019", "sent"],
      ["shared/team@example.com/Sent", "sent"],
      ["Drafts", "drafts"],
    ]);
  });
});
