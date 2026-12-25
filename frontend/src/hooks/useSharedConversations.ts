"use client";

import { useEffect, useMemo } from "react";
import { useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";

import { apiGet, apiPost } from "@/lib/api";
import { errorMessage } from "@/lib/apiErrors";
import { resolveFolderId } from "@/lib/folders";
import { translate } from "@/lib/i18n";
import { showMessage } from "@/lib/openMail";
import {
  memberName,
  presenceClientId,
  sharedKeys,
  type Present,
  type PresenceState,
  type SharedConversation,
  type SharedMember,
} from "@/lib/sharedConversations";
import { useAuthStore } from "@/stores/useAuthStore";
import { useFolders } from "@/hooks/useFolders";

/**
 * A shared mailbox's conversations among its members (board #262): the
 * queries and changes behind the chips in the list and the reading pane,
 * the Assign picker and the presence heartbeat. Kept fresh by the
 * WebSocket's SharedConversations and SharedPresence events
 * ([`applySharedMailboxEvent`]).
 */

/** The shared mailbox `folder` is in, with whether the user may assign there (Can edit); null elsewhere. */
export function useSharedFolder(folder: string | null | undefined): { mailboxId: number; canEdit: boolean; name: string } | null {
  const { data } = useFolders();
  return useMemo(() => {
    const shared = folder ? data?.folders.find((f) => f.name === folder)?.shared : undefined;
    return shared ? { mailboxId: shared.mailbox_id, canEdit: shared.rights === "send", name: shared.mailbox_name } : null;
  }, [data, folder]);
}

/** The user's login (to tell themselves from the other members). */
export function useMyLogin(): string | null {
  return useAuthStore((s) => s.accounts.find((a) => a.id === s.activeAccountId)?.email ?? null);
}

/** The mailbox's members (who a conversation can be assigned to). */
export function useSharedMembers(mailboxId: number | null, enabled = true) {
  return useQuery({
    queryKey: sharedKeys.members(mailboxId ?? 0),
    queryFn: () => apiGet<{ members: SharedMember[] }>(`/shared-mailboxes/${mailboxId}/members`).then((r) => r.members),
    enabled: mailboxId !== null && enabled,
    staleTime: 5 * 60_000,
    retry: false,
  });
}

/** The assignments and answers of these conversations (by thread key). */
export function useSharedConversationInfo(mailboxId: number | null, threads: readonly string[]) {
  const key = threads.join("\n");
  return useQuery({
    queryKey: [...sharedKeys.conversations(mailboxId ?? 0), key],
    queryFn: () =>
      apiPost<{ conversations: SharedConversation[] }>(`/shared-mailboxes/${mailboxId}/conversations`, { threads: [...threads] }).then(
        (r) => new Map(r.conversations.map((c) => [c.thread, c])),
      ),
    enabled: mailboxId !== null && threads.length > 0,
    staleTime: 60_000,
    placeholderData: (prev) => prev,
    retry: false,
  });
}

/** The open message's conversation: its thread key, and its assignment and answers. */
export function useMessageConversation(mailboxId: number | null, folder: string, uid: number) {
  const queryClient = useQueryClient();
  return useQuery({
    queryKey: [...sharedKeys.conversations(mailboxId ?? 0), "row", folder, uid],
    queryFn: async () => {
      const r = await apiPost<{ conversations: SharedConversation[]; rows: { uid: number; thread: string }[] }>(`/shared-mailboxes/${mailboxId}/conversations`, {
        folder_id: resolveFolderId(queryClient, folder),
        uids: [uid],
      });
      const thread = r.rows.find((x) => x.uid === uid)?.thread ?? null;
      return { thread, conversation: r.conversations.find((c) => c.thread === thread) };
    },
    enabled: mailboxId !== null,
    staleTime: 60_000,
    retry: false,
  });
}

/** Who has a conversation of the mailbox open, or is replying (WebSocket keeps it current). */
export function useSharedPresence(mailboxId: number | null) {
  return useQuery({
    queryKey: sharedKeys.presence(mailboxId ?? 0),
    queryFn: () => apiGet<{ people: Present[]; heartbeat_secs: number }>(`/shared-mailboxes/${mailboxId}/presence`),
    enabled: mailboxId !== null,
    staleTime: 60_000,
    retry: false,
  });
}

/**
 * While mounted with a conversation: this window has it open (`viewing`) or
 * writes a reply to it (`replying`), said again every heartbeat; gone when
 * unmounted (or by itself on the server shortly after the tab closes).
 */
export function usePresenceBeat(mailboxId: number | null, thread: string | null | undefined, state: PresenceState) {
  const queryClient = useQueryClient();
  useEffect(() => {
    if (mailboxId === null || !thread) return;
    const client = presenceClientId();
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const beat = async () => {
      let next = 15;
      try {
        const r = await apiPost<{ people: Present[]; heartbeat_secs: number }>(`/shared-mailboxes/${mailboxId}/presence`, { client, thread, state });
        queryClient.setQueryData(sharedKeys.presence(mailboxId), r);
        next = r.heartbeat_secs || next;
      } catch {
        // Not a member any more, or offline: the next beat tries again.
      }
      if (!stopped) timer = setTimeout(beat, next * 1000);
    };
    void beat();
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
      void apiPost(`/shared-mailboxes/${mailboxId}/presence/leave`, { client }).catch(() => {});
    };
  }, [mailboxId, thread, state, queryClient]);
}

/** Assign the conversations of rows of a shared folder to a member, or to nobody (`assignee` null). */
export function useAssignConversations() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ folder, uids, assignee }: { folder: string; uids: number[]; assignee: string | null }) =>
      apiPost<{ mailbox_id: number; threads: string[]; assignee: string | null }>("/shared-mailboxes/assign", {
        folder_id: resolveFolderId(queryClient, folder),
        uids,
        assignee,
      }),
    onSuccess: (r) => {
      const t = translate("sharedMail");
      toast.success(
        r.assignee
          ? t("assignedTo", { name: memberName(r.assignee), count: r.threads.length })
          : t("unassigned", { count: r.threads.length }),
      );
      refreshAssignments(queryClient, r.mailbox_id);
    },
    onError: (err) => {
      toast.error(errorMessage(err));
    },
  });
}

/** The mailbox's assignments load again, and the lists filtered by them. */
function refreshAssignments(queryClient: QueryClient, mailboxId: number): void {
  void queryClient.invalidateQueries({ queryKey: sharedKeys.conversations(mailboxId) });
  void queryClient.invalidateQueries({
    queryKey: ["messages"],
    predicate: (q) => q.queryKey[2] === "view" && typeof q.queryKey[3] === "string" && q.queryKey[3].includes("|assigned:"),
  });
}

export interface SharedConversationsEvent {
  type: "SharedConversations";
  data: {
    mailbox_id: number;
    threads: string[];
    /** Only for the member it was just assigned to by someone else. */
    assigned?: { by: string; subject: string; folder: string; uid: number; count: number };
  };
}

export interface SharedPresenceEvent {
  type: "SharedPresence";
  data: { mailbox_id: number; people: Present[] };
}

export function isSharedMailboxEvent(e: { type: string }): e is SharedConversationsEvent | SharedPresenceEvent {
  return e.type === "SharedConversations" || e.type === "SharedPresence";
}

/** A WebSocket event of a shared mailbox: the caches follow, and an assignment to the user is told. */
export function applySharedMailboxEvent(queryClient: QueryClient, e: SharedConversationsEvent | SharedPresenceEvent): void {
  if (e.type === "SharedPresence") {
    const key = sharedKeys.presence(e.data.mailbox_id);
    const prev = queryClient.getQueryData<{ people: Present[]; heartbeat_secs: number }>(key);
    queryClient.setQueryData(key, { people: e.data.people, heartbeat_secs: prev?.heartbeat_secs ?? 15 });
    return;
  }
  refreshAssignments(queryClient, e.data.mailbox_id);
  const n = e.data.assigned;
  if (!n) return;
  const t = translate("sharedMail");
  toast(n.count > 1 ? t("noticeMany", { name: memberName(n.by), count: n.count }) : t("notice", { name: memberName(n.by) }), {
    description: n.count > 1 ? undefined : n.subject || undefined,
    action: { label: t("open"), onClick: () => showMessage(n.folder, n.uid) },
  });
}
