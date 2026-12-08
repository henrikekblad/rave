import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { MessageHeader } from "@/types/message";
import { MessageListItem } from "../MessageListItem";
import { SenderAvatar } from "../SenderAvatar";
import { setRelayAddresses } from "@/hooks/useRelaySenders";
import { avatarColor } from "@/lib/avatar";

const { senderImage } = vi.hoisted(() => ({ senderImage: { value: "/api/avatars/img/gh?v=1" as string | undefined } }));
vi.mock("@/hooks/useSenderImage", () => ({ useSenderImage: () => senderImage.value }));
vi.mock("@/hooks/useMessages", () => ({
  useUpdateFlags: () => ({ mutate: vi.fn() }),
  usePrefetchMessage: () => vi.fn(),
}));

afterEach(() => {
  senderImage.value = "/api/avatars/img/gh?v=1";
  act(() => setRelayAddresses([]));
});

/** The colour as the DOM writes it back. */
function css(color: string): string {
  const probe = document.createElement("span");
  probe.style.backgroundColor = color;
  return probe.style.backgroundColor;
}

function message(from_name: string, from_address: string): MessageHeader {
  return {
    uid: 7,
    folder_id: "f",
    folder_name: "INBOX",
    subject: "Review requested",
    from_address,
    from_name,
    to_addresses: "",
    date: "2026-12-01T10:00:00Z",
    flags: "",
    size: 1,
    has_attachments: false,
    snippet: "",
    reaction: null,
    tags: [],
    thread_count: 1,
    unread_count: 0,
  } as unknown as MessageHeader;
}

function props(m: MessageHeader): React.ComponentProps<typeof MessageListItem> {
  return {
    message: m,
    isSelected: false,
    density: "comfortable",
    onClick: vi.fn(),
    bulkSelectMode: false,
    isBulkSelected: false,
    onBulkToggle: vi.fn(),
    effectiveAnimationMode: "medium",
    mobile: true,
  };
}

describe("relay senders in the list", () => {
  it("a person's mail through GitHub: their letter and colour, the logo as a badge", () => {
    render(<MessageListItem {...props(message("Derek Battams", "notifications@github.com"))} />);
    const face = screen.getByTestId("sender-avatar");
    expect(face.dataset.relay).toBe("true");
    expect(face.textContent).toContain("D");
    expect(face.style.backgroundColor).toBe(css(avatarColor("Derek Battams")));
    expect(face.style.backgroundColor).not.toBe(css(avatarColor("notifications@github.com")));
    // The circle does not clip the badge sticking out of its corner.
    expect(face.className).not.toContain("overflow-hidden");
    expect(screen.queryByTestId("sender-image")).toBeNull();
    const badge = screen.getByTestId("sender-badge");
    expect(badge.className).toContain("size-[42%]");
    expect(badge.className).toContain("ring-background");
    expect((screen.getByTestId("sender-badge-image") as HTMLImageElement).getAttribute("src")).toBe("/api/avatars/img/gh?v=1");
  });

  it("suffixes come off the name: Peter Meiser via LinkedIn is P", () => {
    render(<MessageListItem {...props(message("Peter Meiser via LinkedIn", "messages-noreply@linkedin.com"))} />);
    expect(screen.getByTestId("sender-avatar").textContent).toContain("P");
    expect(screen.getByTestId("sender-avatar").style.backgroundColor).toBe(css(avatarColor("Peter Meiser")));
  });

  it("no badge while the service has no image, and none after it fails to load", () => {
    senderImage.value = undefined;
    const { unmount } = render(<MessageListItem {...props(message("Derek Battams", "notifications@github.com"))} />);
    expect(screen.getByTestId("sender-avatar").dataset.relay).toBe("true");
    expect(screen.queryByTestId("sender-badge")).toBeNull();
    unmount();
    senderImage.value = "/api/avatars/img/gh?v=1";
    render(<MessageListItem {...props(message("Derek Battams", "notifications@github.com"))} />);
    fireEvent.error(screen.getByTestId("sender-badge-image"));
    expect(screen.queryByTestId("sender-badge")).toBeNull();
  });

  it.each(["GitHub", "github-actions[bot]", "dependabot[bot]"])("%s keeps the big logo", (name) => {
    render(<MessageListItem {...props(message(name, "notifications@github.com"))} />);
    expect(screen.getByTestId("sender-avatar").dataset.relay).toBeUndefined();
    expect(screen.getByTestId("sender-image")).toBeTruthy();
    expect(screen.queryByTestId("sender-badge")).toBeNull();
  });

  it("an address the server found with many names is a relay too", () => {
    const m = message("Anna Berg", "updates@forum.example");
    const { rerender } = render(<MessageListItem {...props(m)} />);
    expect(screen.getByTestId("sender-avatar").dataset.relay).toBeUndefined();
    act(() => setRelayAddresses(["updates@forum.example"]));
    rerender(<MessageListItem {...props(m)} />);
    expect(screen.getByTestId("sender-avatar").dataset.relay).toBe("true");
    expect(screen.getByTestId("sender-badge")).toBeTruthy();
  });

  it("selecting still flips: letter and badge in front, the check behind", () => {
    const p = { ...props(message("Derek Battams", "notifications@github.com")), bulkSelectMode: true };
    const { rerender } = render(<MessageListItem {...p} />);
    const flipper = screen.getByTestId("avatar-flipper");
    expect(flipper.dataset.flipped).toBe("false");
    rerender(<MessageListItem {...p} isBulkSelected />);
    expect(screen.getByTestId("avatar-flipper")).toBe(flipper);
    expect(flipper.dataset.flipped).toBe("true");
    expect(flipper.className).toContain("[transform:rotateY(180deg)]");
    // The badge belongs to the front face, which hides its back.
    const face = screen.getByTestId("sender-avatar");
    expect(face.className).toContain("[backface-visibility:hidden]");
    expect(face.contains(screen.getByTestId("sender-badge"))).toBe(true);
    expect(screen.getByTestId("avatar-check").querySelector("svg")).toBeTruthy();
  });
});

describe("relay senders in the conversation and the reading pane", () => {
  it("SenderAvatar shows the letter with the badge", () => {
    render(<SenderAvatar name="Y. Vos" address="notifications@github.com" className="size-8" />);
    const face = screen.getByTestId("sender-avatar");
    expect(face.dataset.relay).toBe("true");
    expect(face.textContent).toContain("Y");
    expect(face.style.backgroundColor).toBe(css(avatarColor("Y. Vos")));
    expect(screen.getByTestId("sender-badge")).toBeTruthy();
  });

  it("an ordinary sender is unchanged", () => {
    render(<SenderAvatar name="Shop" address="news@shop.example" className="size-8" />);
    const face = screen.getByTestId("sender-avatar");
    expect(face.dataset.relay).toBeUndefined();
    expect(face.className).toContain("overflow-hidden");
    expect(face.style.backgroundColor).toBe(css(avatarColor("news@shop.example")));
    expect(screen.getByTestId("sender-image")).toBeTruthy();
  });
});
