"use client";

import { useEffect, useRef } from "react";
import { keepPreviousData, useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { apiDelete, apiGet, apiPost } from "@/lib/api";
import type { ChatAccount, ChatRoom, ChatRosterPage } from "@/types/chat";
import type { ChatPerson } from "./useChatNew";

/** Joined members per page of the panel. */
export const ROSTER_PAGE = 50;

export const chatRosterKey = (room: string) => ["chat", "roster", room] as const;

/** The members panel's list (#285): who is in the room and who is invited, `q` matching, a page at a time. */
export function useChatRoster(room: string, q: string) {
  return useInfiniteQuery({
    queryKey: [...chatRosterKey(room), q],
    queryFn: ({ pageParam }) => {
      const params = new URLSearchParams({ offset: String(pageParam), limit: String(ROSTER_PAGE) });
      if (q) params.set("q", q);
      return apiGet<ChatRosterPage>(`/chat/rooms/${encodeURIComponent(room)}/roster?${params}`);
    },
    initialPageParam: 0,
    getNextPageParam: (last) => last.next_offset ?? undefined,
    staleTime: 30_000,
    placeholderData: keepPreviousData,
  });
}

/**
 * The list loads again when the room's member counts change (`ChatRoomUpdate` brings them):
 * someone joined, left, was invited or took the invite.
 */
export function useRosterFollowsRoom(room: Pick<ChatRoom, "id" | "members">) {
  const qc = useQueryClient();
  const counts = room.members ? `${room.members.joined}/${room.members.invited}` : null;
  const seen = useRef(counts);
  useEffect(() => {
    if (seen.current === counts) return;
    seen.current = counts;
    void qc.invalidateQueries({ queryKey: chatRosterKey(room.id) });
  }, [counts, room.id, qc]);
}

/** Where the invite dialog finds people: Matrix through the room's account, or the room's network. */
export type InviteSource = { kind: "matrix"; account: ChatAccount } | { kind: "network"; bridge: string; loginId: string | null };

/**
 * People to invite matching `query`: on Matrix the user directory, a typed Matrix ID and the
 * people linked to a contact; on a network its search or contacts (only those the bridge has a
 * Matrix user for: an invite needs one).
 */
export function useInvitePeople(source: InviteSource | null, query: string) {
  const key = source?.kind === "network" ? `${source.bridge}/${source.loginId ?? ""}` : (source?.account ?? "");
  return useQuery({
    queryKey: ["chat", "invite-people", source?.kind ?? null, key, query],
    queryFn: async (): Promise<ChatPerson[]> => {
      if (!source) return [];
      if (source.kind === "matrix") {
        const r = await apiPost<{ people: ChatPerson[] }>("/chat/people", { account: source.account, query, contacts: true });
        return r.people;
      }
      const body: Record<string, unknown> = { query };
      if (source.loginId) body.login_id = source.loginId;
      const r = await apiPost<{ people: ChatPerson[] }>(`/chat/bridges/${encodeURIComponent(source.bridge)}/people`, body);
      return r.people.filter((p) => !!p.mxid);
    },
    enabled: !!source && (source.kind === "network" || query.length > 0),
    staleTime: 30_000,
    placeholderData: keepPreviousData,
  });
}

/** Invite people to the room, one after the other: who could not be, with why. */
export function useInviteToRoom(room: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: async (userIds: string[]) => {
      const failed: { userId: string; error: unknown }[] = [];
      for (const userId of userIds) {
        try {
          await apiPost(`/chat/rooms/${encodeURIComponent(room)}/invites`, { user_id: userId });
        } catch (error) {
          failed.push({ userId, error });
        }
      }
      return failed;
    },
    onSettled: () => qc.invalidateQueries({ queryKey: chatRosterKey(room) }),
  });
}

/** Take an invite back. */
export function useRevokeInvite(room: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (userId: string) => apiDelete(`/chat/rooms/${encodeURIComponent(room)}/invites/${encodeURIComponent(userId)}`),
    onSettled: () => {
      void qc.invalidateQueries({ queryKey: ["chat", "profile", room] });
      return qc.invalidateQueries({ queryKey: chatRosterKey(room) });
    },
  });
}
