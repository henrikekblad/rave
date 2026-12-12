import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { applyChatEvent, CHAT_BRIDGES_KEY, CHAT_ROOMS_KEY, findChatRoom, signedOutLogins } from "@/hooks/useChat";
import { useUiStore } from "@/stores/useUiStore";
import type { ChatBridgesResponse, ChatRoom, ChatRoomsResponse, ChatWsEvent } from "@/types/chat";

const ROOM: ChatRoom = {
  id: "!bob:chat.example.com",
  name: "Bob",
  network: "whatsapp",
  is_group: false,
  direct: true,
  unread: 0,
  notifications: 0,
  ts: 1000,
  last: { sender: "@bob:chat.example.com", sender_name: "Bob", kind: "message", body: "hi", own: false },
  avatar: null,
};

const message = (over: Partial<Extract<ChatWsEvent, { type: "ChatMessage" }>["data"]>): ChatWsEvent => ({
  type: "ChatMessage",
  data: { room: ROOM.id, room_name: "Bob", sender: "@bob:chat.example.com", sender_name: "Bob", own: false, body: "x", event_id: "$x", ts: 2000, ...over },
});

function client() {
  const qc = new QueryClient();
  qc.setQueryData<ChatRoomsResponse>(CHAT_ROOMS_KEY, { rooms: [ROOM], invites: [] });
  return qc;
}
const lastOf = (qc: QueryClient) => qc.getQueryData<ChatRoomsResponse>(CHAT_ROOMS_KEY)!.rooms[0].last;

describe("applyChatEvent ChatMessage", () => {
  it("keeps a media message's kind and file name, without the file name as caption", () => {
    const qc = client();
    applyChatEvent(qc, message({ kind: "media", msgtype: "m.image", filename: "IMG_1.jpg", body: "IMG_1.jpg" }));
    expect(lastOf(qc)).toMatchObject({ kind: "media", msgtype: "m.image", filename: "IMG_1.jpg", body: null });
  });

  it("leaves the last message alone for an edit", () => {
    const qc = client();
    applyChatEvent(qc, message({ kind: "edit", body: "* hello" }));
    expect(lastOf(qc)).toEqual(ROOM.last);
  });
});

describe("applyChatEvent ChatRoomGone", () => {
  it("takes the room off the list", () => {
    const qc = client();
    applyChatEvent(qc, { type: "ChatRoomGone", data: { room: "!other:chat.example.com" } });
    expect(qc.getQueryData<ChatRoomsResponse>(CHAT_ROOMS_KEY)!.rooms).toHaveLength(1);
    useUiStore.setState({ chatRoomId: ROOM.id });
    applyChatEvent(qc, { type: "ChatRoomGone", data: { room: ROOM.id } });
    expect(qc.getQueryData<ChatRoomsResponse>(CHAT_ROOMS_KEY)!.rooms).toHaveLength(0);
    expect(useUiStore.getState().chatRoomId).toBeNull();
  });
});

describe("bridge management rooms", () => {
  const BOT_ROOM: ChatRoom = { ...ROOM, id: "!wabot:chat.example.com", name: "WhatsApp bridge bot", network: null, bridge_room: "whatsapp" };

  it("keeps a management room's updates apart from the chats, and can still find it", () => {
    const qc = client();
    applyChatEvent(qc, { type: "ChatRoomUpdate", data: { room: BOT_ROOM } });
    const data = qc.getQueryData<ChatRoomsResponse>(CHAT_ROOMS_KEY)!;
    expect(data.rooms.map((r) => r.id)).toEqual([ROOM.id]);
    expect(data.bridge_rooms?.map((r) => r.id)).toEqual([BOT_ROOM.id]);
    expect(findChatRoom(data, BOT_ROOM.id)?.bridge_room).toBe("whatsapp");
    expect(findChatRoom(data, ROOM.id)?.id).toBe(ROOM.id);
    expect(findChatRoom(data, "!nope:chat.example.com")).toBeNull();
  });

  it("a bridge notice asks for the bridges again, not the chat list", () => {
    const qc = client();
    qc.setQueryData<ChatBridgesResponse>(CHAT_BRIDGES_KEY, { user_id: "@alice:chat.example.com", bridges: [] });
    applyChatEvent(qc, message({ room: BOT_ROOM.id, body: "State update for +46 70 000 00 00: `CONNECTED`", bridge_room: "whatsapp" }));
    expect(qc.getQueryState(CHAT_BRIDGES_KEY)?.isInvalidated).toBe(true);
    expect(qc.getQueryState(CHAT_ROOMS_KEY)?.isInvalidated).toBe(false);
    expect(lastOf(qc)).toEqual(ROOM.last);
  });

  it("lists the logins that must be signed in again", () => {
    const data: ChatBridgesResponse = {
      user_id: "@alice:chat.example.com",
      bridges: [
        { id: "whatsapp", name: "WhatsApp", network: "whatsapp", login_flows: [], active_login: null, logins: [
          { id: "1", name: "One", state: "BAD_CREDENTIALS" },
          { id: "2", name: "Two", state: "CONNECTED" },
          { id: "3", name: "Three", state: "TRANSIENT_DISCONNECT" },
        ] },
        { id: "signal", name: "Signal", network: "signal", login_flows: [], active_login: null, logins: [{ id: "4", name: "Four", state: "logged_out" }] },
      ],
    };
    expect(signedOutLogins(data).map((x) => `${x.bridge.id}/${x.login.id}`)).toEqual(["whatsapp/1", "signal/4"]);
    expect(signedOutLogins(undefined)).toEqual([]);
  });
});
