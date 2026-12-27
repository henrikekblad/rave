import { fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ChatMembersPanel, inviteSource, memberError } from "../ChatMembersPanel";
import { callsTo, json, stubChatServer } from "@/test/chatServer";
import { ApiRequestError } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import type { ChatRoom, ChatRosterPage, ChatRosterPerson } from "@/types/chat";

vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));

const ROOM_ID = "!club:example.org";
const ROOM: ChatRoom = {
  id: ROOM_ID,
  name: "Book club",
  network: null,
  is_group: true,
  direct: false,
  unread: 0,
  notifications: 0,
  ts: null,
  last: null,
  avatar: null,
  account: "main",
  members: { joined: 2, invited: 1 },
};
const ENC = encodeURIComponent(ROOM_ID);

const person = (user_id: string, name: string, extra: Partial<ChatRosterPerson> = {}): ChatRosterPerson => ({
  user_id,
  name,
  avatar: null,
  own: false,
  membership: "join",
  can_revoke: false,
  ...extra,
});

const ALICE = person("@alice:example.org", "Alice Example", { own: true });
const BOB = person("@bob:example.org", "Bob Example");
const CAROL = person("@carol:example.org", "Carol Example", { membership: "invite", can_revoke: true });

function page(over: Partial<ChatRosterPage> = {}): ChatRosterPage {
  return {
    joined: [ALICE, BOB],
    invited: [CAROL],
    counts: { joined: 2, invited: 1 },
    next_offset: null,
    invite: { mode: "matrix", network: null, bridge: null, login_id: null },
    ...over,
  };
}

function setup(routes: Parameters<typeof stubChatServer>[0], room: ChatRoom = ROOM) {
  const fetchMock = stubChatServer(routes);
  const onClose = vi.fn();
  const onOpenProfile = vi.fn();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const view = render(
    <QueryClientProvider client={client}>
      <ChatMembersPanel room={room} onClose={onClose} onOpenProfile={onOpenProfile} />
    </QueryClientProvider>,
  );
  const rerender = (next: ChatRoom) =>
    view.rerender(
      <QueryClientProvider client={client}>
        <ChatMembersPanel room={next} onClose={onClose} onOpenProfile={onOpenProfile} />
      </QueryClientProvider>,
    );
  return { fetchMock, onClose, onOpenProfile, rerender };
}

const FIRST = `GET /chat/rooms/${ENC}/roster?offset=0&limit=50`;

afterEach(() => vi.unstubAllGlobals());

describe("ChatMembersPanel", () => {
  it("lists joined and invited people, opens a profile, and takes an invite back", async () => {
    const { fetchMock, onOpenProfile, onClose } = setup({
      [FIRST]: () => json(200, page()),
      [`DELETE /chat/rooms/${ENC}/invites/${encodeURIComponent(CAROL.user_id)}`]: () => json(200, { status: "revoked" }),
    });
    const panel = await screen.findByTestId("chat-members");
    await within(panel).findByText("Bob Example");
    expect(within(panel).getByText("Joined · 2")).toBeTruthy();
    expect(within(panel).getByText("Invited · 1")).toBeTruthy();
    expect(within(panel).getByText("(you)")).toBeTruthy();

    fireEvent.click(within(panel).getByRole("button", { name: "Open the profile of Bob Example" }));
    expect(onOpenProfile).toHaveBeenCalledWith({ userId: BOB.user_id, name: "Bob Example", avatar: null });

    // Only the invited one with can_revoke has the button.
    const revokes = within(panel).getAllByTestId("chat-member-revoke");
    expect(revokes).toHaveLength(1);
    fireEvent.click(revokes[0]);
    await waitFor(() => expect(callsTo(fetchMock, "DELETE", `/chat/rooms/${ENC}/invites/${encodeURIComponent(CAROL.user_id)}`)).toHaveLength(1));

    fireEvent.keyDown(panel, { key: "Escape" });
    expect(onClose).toHaveBeenCalled();
  });

  it("explains that a network's chat takes people in its own app, with no Invite", async () => {
    setup({
      [FIRST]: () => json(200, page({ invite: { mode: "not_on_network", network: "whatsapp", bridge: null, login_id: null } })),
    });
    const note = await screen.findByTestId("chat-members-network-note");
    expect(note.textContent).toBe("People are added to this chat in the WhatsApp app.");
    expect(screen.queryByTestId("chat-members-invite")).toBeNull();
  });

  it("shows no Invite when the power levels do not let the user", async () => {
    setup({ [FIRST]: () => json(200, page({ invite: { mode: "no_power", network: null, bridge: null, login_id: null } })) });
    await screen.findByText("Bob Example");
    expect(screen.queryByTestId("chat-members-invite")).toBeNull();
    expect(screen.queryByTestId("chat-members-network-note")).toBeNull();
  });

  it("invites a person found on Matrix, contacts included", async () => {
    const { fetchMock } = setup({
      [FIRST]: () => json(200, page()),
      "POST /chat/people": () =>
        json(200, { people: [{ id: "@dave:example.org", mxid: "@dave:example.org", name: "Dave Example", avatar: null, contact: true }], account: "main" }),
      [`POST /chat/rooms/${ENC}/invites`]: () => json(200, { status: "invited" }),
    });
    fireEvent.click(await screen.findByTestId("chat-members-invite"));
    const dialog = await screen.findByTestId("chat-invite-dialog");
    fireEvent.change(within(dialog).getByTestId("chat-invite-search"), { target: { value: "dave" } });
    fireEvent.click(await within(dialog).findByText("Dave Example"));
    await waitFor(() => expect(callsTo(fetchMock, "POST", "/chat/people").length).toBeGreaterThan(0));
    expect(JSON.parse(String((callsTo(fetchMock, "POST", "/chat/people")[0][1] as RequestInit).body))).toEqual({ account: "main", query: "dave", contacts: true });
    fireEvent.click(within(dialog).getByTestId("chat-invite-send"));
    await waitFor(() => expect(callsTo(fetchMock, "POST", `/chat/rooms/${ENC}/invites`)).toHaveLength(1));
    expect(JSON.parse(String((callsTo(fetchMock, "POST", `/chat/rooms/${ENC}/invites`)[0][1] as RequestInit).body))).toEqual({ user_id: "@dave:example.org" });
    await waitFor(() => expect(screen.queryByTestId("chat-invite-dialog")).toBeNull());
  });

  it("finds a network's people through the room's login, only those with a Matrix user", async () => {
    const { fetchMock } = setup(
      {
        [FIRST]: () => json(200, page({ invite: { mode: "network", network: "signal", bridge: "signal", login_id: "login-1" } })),
        "POST /chat/bridges/signal/people": () =>
          json(200, {
            people: [
              { id: "u1", mxid: "@signal_u1:example.org", name: "Erin Example", avatar: null, identifiers: ["tel:+46700000001"] },
              { id: "u2", mxid: null, name: "Frank Example", avatar: null, identifiers: [] },
              // In the room already (Bob, as the panel lists him).
              { id: "u3", mxid: "@bob:example.org", name: "Bob Example (Signal)", avatar: null, identifiers: [] },
            ],
            source: "contacts",
          }),
      },
      { ...ROOM, network: "signal" },
    );
    fireEvent.click(await screen.findByTestId("chat-members-invite"));
    const dialog = await screen.findByTestId("chat-invite-dialog");
    await within(dialog).findByText("Erin Example");
    expect(within(dialog).queryByText("Frank Example")).toBeNull();
    expect(within(dialog).queryByText("Bob Example (Signal)")).toBeNull();
    expect(JSON.parse(String((callsTo(fetchMock, "POST", "/chat/bridges/signal/people")[0][1] as RequestInit).body))).toEqual({ query: "", login_id: "login-1" });
  });

  it("loads again when the room's member counts change", async () => {
    const { fetchMock, rerender } = setup({ [FIRST]: () => json(200, page()) });
    await screen.findByText("Bob Example");
    const before = callsTo(fetchMock, "GET", `/chat/rooms/${ENC}/roster?offset=0&limit=50`).length;
    rerender({ ...ROOM, members: { joined: 3, invited: 0 } });
    await waitFor(() => expect(callsTo(fetchMock, "GET", `/chat/rooms/${ENC}/roster?offset=0&limit=50`).length).toBeGreaterThan(before));
  });

  it("loads the next page of a large room", async () => {
    const many = Array.from({ length: 50 }, (_, i) => person(`@p${i}:example.org`, `Person ${String(i).padStart(2, "0")}`));
    const { fetchMock } = setup({
      [FIRST]: () => json(200, page({ joined: many, invited: [], counts: { joined: 51, invited: 0 }, next_offset: 50 })),
      [`GET /chat/rooms/${ENC}/roster?offset=50&limit=50`]: () => json(200, page({ joined: [person("@zed:example.org", "Zed Example")], invited: [], next_offset: null })),
    });
    // jsdom has no layout: the list is "short", so the next page comes at once.
    await screen.findByText("Zed Example");
    expect(callsTo(fetchMock, "GET", `/chat/rooms/${ENC}/roster?offset=50&limit=50`)).toHaveLength(1);
  });
});

describe("invite helpers", () => {
  it("picks where invitees are found", () => {
    expect(inviteSource({ account: "external" }, page().invite)).toEqual({ kind: "matrix", account: "external" });
    expect(inviteSource({ account: "main" }, { mode: "network", network: "whatsapp", bridge: "whatsapp", login_id: null })).toEqual({
      kind: "network",
      bridge: "whatsapp",
      loginId: null,
    });
    expect(inviteSource({ account: "main" }, { mode: "not_on_network", network: "whatsapp", bridge: null, login_id: null })).toBeNull();
    expect(inviteSource({ account: "main" }, { mode: "no_power", network: null, bridge: null, login_id: null })).toBeNull();
    expect(inviteSource({ account: "main" }, undefined)).toBeNull();
  });

  it("says why an invite was refused", () => {
    const { result } = renderHook(() => useTranslations("chat.members"));
    const t = result.current;
    expect(memberError(t, new ApiRequestError({ code: "CHAT_INVITE_MEMBER", message: "Already", status: 409 }, 409))).toBe("Already in this chat or invited");
    expect(memberError(t, new ApiRequestError({ code: "CHAT_ADDRESS_REMOTE", message: "x", status: 422 }, 422))).toBe("This server's chat does not reach other Matrix servers");
    expect(memberError(t, new Error("Boom"))).toBe("Boom");
  });
});
