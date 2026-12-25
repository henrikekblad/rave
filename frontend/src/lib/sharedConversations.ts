/**
 * A shared mailbox's conversations among its members (board #262; backend
 * routes/shared_conversations.rs): who a conversation is assigned to, who
 * answered it from Rave, and who has it open or is writing a reply right
 * now. The pure parts; the queries are in hooks/useSharedConversations.
 */

import type { QueryKey } from "@tanstack/react-query";

/** A list of a shared folder limited to the conversations assigned to the user, or to nobody. */
export type AssignedFilter = "me" | "none";

export const ASSIGNED_FILTERS: readonly AssignedFilter[] = ["me", "none"];

export interface SharedAssignment {
  assignee: string;
  assigned_by: string;
  /** Unix seconds. */
  assigned_at: number;
}

/** A member's reply from Rave as the mailbox. */
export interface SharedAnswer {
  thread_id: string;
  in_reply_to: string;
  member: string;
  /** The AI agent's token name when an agent sent it. */
  agent?: string;
  answered_at: number;
}

export interface SharedConversation {
  /** The thread key (the list rows' `thread_key`). */
  thread: string;
  assigned?: SharedAssignment;
  /** Newest first. */
  answers: SharedAnswer[];
}

export type PresenceState = "viewing" | "replying";

export interface Present {
  login: string;
  thread: string;
  state: PresenceState;
}

export interface SharedMember {
  login: string;
  role: "read" | "send";
}

export const sharedKeys = {
  all: ["shared-mailbox"] as const,
  conversations: (id: number): QueryKey => ["shared-mailbox", id, "conversations"],
  members: (id: number): QueryKey => ["shared-mailbox", id, "members"],
  presence: (id: number): QueryKey => ["shared-mailbox", id, "presence"],
};

/**
 * Whether a folder can be a shared mailbox's at all (the mail server's shared
 * namespace, `shared/<owner>/…`): the user's own folders skip the lookups.
 * The folder list's `shared` says whether it is one Rave manages.
 */
export function inSharedNamespace(folder: string | null | undefined): boolean {
  return !!folder && folder.startsWith("shared/");
}

/** How a member is shown: the part of their login before the @ (the whole login in the tooltip). */
export function memberName(login: string): string {
  const at = login.indexOf("@");
  return at > 0 ? login.slice(0, at) : login;
}

/** Whether `login` is the user (logins are compared without case). */
export function isMe(login: string, me: string | null | undefined): boolean {
  return !!me && login.toLowerCase() === me.toLowerCase();
}

/** The others who have the conversation open: writers first, then by name; the user left out. */
export function othersOn(people: readonly Present[] | undefined, thread: string | null | undefined, me: string | null | undefined): Present[] {
  if (!thread || !people) return [];
  return people
    .filter((p) => p.thread === thread && !isMe(p.login, me))
    .sort((a, b) => (a.state === b.state ? a.login.localeCompare(b.login) : a.state === "replying" ? -1 : 1));
}

/** The members who answered, newest first, each once. */
export function answeredBy(conversation: SharedConversation | undefined): string[] {
  const out: string[] = [];
  for (const a of conversation?.answers ?? []) {
    if (!out.includes(a.member)) out.push(a.member);
  }
  return out;
}

/** The thread keys of a page of rows, each once and sorted (a stable query key). */
export function threadKeysOf(rows: readonly { thread_key?: string }[]): string[] {
  const keys = new Set<string>();
  for (const r of rows) if (r.thread_key) keys.add(r.thread_key);
  return [...keys].sort();
}

const CLIENT_KEY = "rave.presenceClient";

/** This tab's id for presence (kept for the tab's life). */
export function presenceClientId(): string {
  try {
    const kept = sessionStorage.getItem(CLIENT_KEY);
    if (kept && /^[A-Za-z0-9_-]{1,64}$/.test(kept)) return kept;
    const made = Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, "0")).join("");
    sessionStorage.setItem(CLIENT_KEY, made);
    return made;
  } catch {
    return "tab";
  }
}
