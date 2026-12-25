"use client";

import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { create } from "zustand";
import { Eye, PenLine, Reply, UserCheck, UserMinus, UserPlus } from "lucide-react";

import { Dialog } from "@/components/ui/Dialog";
import { Button } from "@/components/ui/button";
import {
  useAssignConversations,
  useMessageConversation,
  useMyLogin,
  usePresenceBeat,
  useSharedConversationInfo,
  useSharedFolder,
  useSharedMembers,
  useSharedPresence,
} from "@/hooks/useSharedConversations";
import { useTranslations } from "@/lib/i18n";
import {
  ASSIGNED_FILTERS,
  answeredBy,
  inSharedNamespace,
  isMe,
  memberName,
  othersOn,
  threadKeysOf,
  type Present,
  type SharedConversation as Conversation,
} from "@/lib/sharedConversations";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";

/*
 * A shared mailbox's conversations among its members (board #262): the
 * chips on list rows and over the reading pane (assigned to, answered by,
 * who is reading or replying now), the Assign picker, and the list's
 * Assigned to me / Unassigned filter. Everything here draws nothing outside
 * a shared mailbox's folders.
 */

// --- The list's rows ----------------------------------------------------------

interface RowsInfo {
  me: string | null;
  conversations: Map<string, Conversation> | undefined;
  people: Present[] | undefined;
}

const RowsContext = createContext<RowsInfo | null>(null);

/**
 * Around a folder's list: the rows' assignments and answers (one request per
 * page of rows) and who is present, for [`SharedRowChips`].
 */
export function SharedRowsProvider({ folder, rows, children }: { folder: string; rows: readonly { thread_key?: string }[]; children: ReactNode }) {
  // The user's own folders ask nothing.
  if (!inSharedNamespace(folder)) return <>{children}</>;
  return (
    <SharedRowsOf folder={folder} rows={rows}>
      {children}
    </SharedRowsOf>
  );
}

function SharedRowsOf({ folder, rows, children }: { folder: string; rows: readonly { thread_key?: string }[]; children: ReactNode }) {
  const shared = useSharedFolder(folder);
  if (!shared) return <>{children}</>;
  return (
    <SharedRowsQueries mailboxId={shared.mailboxId} rows={rows}>
      {children}
    </SharedRowsQueries>
  );
}

function SharedRowsQueries({ mailboxId, rows, children }: { mailboxId: number; rows: readonly { thread_key?: string }[]; children: ReactNode }) {
  const threads = useMemo(() => threadKeysOf(rows).slice(0, 500), [rows]);
  const { data: conversations } = useSharedConversationInfo(mailboxId, threads);
  const { data: presence } = useSharedPresence(mailboxId);
  const me = useMyLogin();
  const value = useMemo<RowsInfo>(() => ({ me, conversations, people: presence?.people }), [me, conversations, presence]);
  return <RowsContext.Provider value={value}>{children}</RowsContext.Provider>;
}

const CHIP = "inline-flex shrink-0 items-center gap-1 rounded-full px-1.5 py-0.5 text-[10px] font-medium leading-none";

/** A row's chips: who has it open or is replying, who it is assigned to, who answered. */
export function SharedRowChips({ threadKey }: { threadKey?: string }) {
  const info = useContext(RowsContext);
  const t = useTranslations("sharedMail");
  if (!info || !threadKey) return null;
  const conv = info.conversations?.get(threadKey);
  const others = othersOn(info.people, threadKey, info.me);
  const answered = answeredBy(conv);
  if (!conv?.assigned && answered.length === 0 && others.length === 0) return null;
  return (
    <span className="flex shrink-0 items-center gap-1" data-testid="shared-row-chips">
      {others.length > 0 && <PresenceMark people={others} compact />}
      {conv?.assigned && (
        <span
          className={cn(CHIP, isMe(conv.assigned.assignee, info.me) ? "bg-primary/15 text-primary" : "bg-muted text-muted-foreground")}
          title={t("assignedToTitle", { name: conv.assigned.assignee, by: conv.assigned.assigned_by })}
          data-testid="assigned-chip"
        >
          <UserCheck className="size-3" aria-hidden />
          {isMe(conv.assigned.assignee, info.me) ? t("me") : memberName(conv.assigned.assignee)}
        </span>
      )}
      {answered.length > 0 && (
        <span className={cn(CHIP, "bg-emerald-500/10 text-emerald-700 dark:text-emerald-400")} title={t("answeredByTitle", { names: answered.join(", ") })} data-testid="answered-chip">
          <Reply className="size-3" aria-hidden />
          {memberName(answered[0])}
          {answered.length > 1 && ` +${answered.length - 1}`}
        </span>
      )}
    </span>
  );
}

/** Who else is in the conversation: an eye (reading) or a pen (writing a reply), with their names in the tooltip. */
function PresenceMark({ people, compact = false }: { people: Present[]; compact?: boolean }) {
  const t = useTranslations("sharedMail");
  const replying = people.filter((p) => p.state === "replying");
  const label = presenceText((key, values) => t(key, values), people);
  const Icon = replying.length > 0 ? PenLine : Eye;
  return (
    <span
      role="status"
      title={label}
      aria-label={compact ? label : undefined}
      data-testid="presence-mark"
      data-state={replying.length > 0 ? "replying" : "viewing"}
      className={cn(
        CHIP,
        replying.length > 0 ? "bg-amber-500/15 text-amber-700 dark:text-amber-400" : "bg-sky-500/10 text-sky-700 dark:text-sky-400",
      )}
    >
      <Icon className="size-3" aria-hidden />
      {compact ? memberName(people[0].login) + (people.length > 1 ? ` +${people.length - 1}` : "") : label}
    </span>
  );
}

/** A `sharedMail` translator (kept loose: use-intl's own type is too deep to name here). */
type T = (key: "replying" | "viewing", values: { names: string; count: number }) => string;

/** "Bob is writing a reply", "Bob and Carol are reading this", … */
export function presenceText(t: T, people: Present[]): string {
  const replying = people.filter((p) => p.state === "replying").map((p) => memberName(p.login));
  const viewing = people.filter((p) => p.state === "viewing").map((p) => memberName(p.login));
  const parts: string[] = [];
  if (replying.length > 0) parts.push(t("replying", { names: replying.join(", "), count: replying.length }));
  if (viewing.length > 0) parts.push(t("viewing", { names: viewing.join(", "), count: viewing.length }));
  return parts.join(" · ");
}

// --- The reading pane -----------------------------------------------------------

/**
 * Over the open message of a shared folder: who else is reading or replying
 * (and this window counts as reading it while open), who it is assigned to,
 * who answered, and Assign. Nothing in the user's own folders.
 */
export function SharedConversationBar({ folder, uid }: { folder: string; uid: number }) {
  return inSharedNamespace(folder) ? <SharedBarOf folder={folder} uid={uid} /> : null;
}

function SharedBarOf({ folder, uid }: { folder: string; uid: number }) {
  const shared = useSharedFolder(folder);
  return shared ? <SharedBar folder={folder} uid={uid} shared={shared} /> : null;
}

function SharedBar({ folder, uid, shared }: { folder: string; uid: number; shared: { mailboxId: number; canEdit: boolean } }) {
  const mailboxId = shared.mailboxId;
  const { data } = useMessageConversation(mailboxId, folder, uid);
  const threadKey = data?.thread ?? null;
  usePresenceBeat(mailboxId, threadKey, "viewing");
  const { data: presence } = useSharedPresence(mailboxId);
  const me = useMyLogin();
  const t = useTranslations("sharedMail");
  const open = useAssignPicker((s) => s.open);
  if (!threadKey) return null;
  const conv = data?.conversation;
  const others = othersOn(presence?.people, threadKey, me);
  const answered = answeredBy(conv);
  return (
    <div className="flex flex-wrap items-center gap-2 border-b border-border px-4 py-1.5 text-xs" data-testid="shared-conversation-bar">
      {others.length > 0 && <PresenceMark people={others} />}
      {conv?.assigned ? (
        <span className="inline-flex items-center gap-1 text-muted-foreground" data-testid="assigned-to">
          <UserCheck className="size-3.5" aria-hidden />
          {isMe(conv.assigned.assignee, me) ? t("assignedToYou") : t("assignedTo", { name: memberName(conv.assigned.assignee), count: 1 })}
        </span>
      ) : (
        <span className="text-muted-foreground">{t("nobody")}</span>
      )}
      {answered.length > 0 && (
        <span className="inline-flex items-center gap-1 text-emerald-700 dark:text-emerald-400" data-testid="answered-by">
          <Reply className="size-3.5" aria-hidden />
          {t("answeredBy", { names: answered.map(memberName).join(", ") })}
        </span>
      )}
      {shared.canEdit && (
        <Button variant="ghost" size="sm" className="ml-auto h-6 gap-1 px-2 text-xs" onClick={() => open(folder, [uid])}>
          <UserPlus className="size-3.5" aria-hidden />
          {t("assign")}
        </Button>
      )}
    </div>
  );
}

/** While a reply to a shared folder's message is being written: the others see it (the composer mounts this). */
export function ReplyingPresence({ folder, uid }: { folder: string; uid: number }) {
  return inSharedNamespace(folder) ? <ReplyingOf folder={folder} uid={uid} /> : null;
}

function ReplyingOf({ folder, uid }: { folder: string; uid: number }) {
  const shared = useSharedFolder(folder);
  return shared ? <ReplyingBeat mailboxId={shared.mailboxId} folder={folder} uid={uid} /> : null;
}

function ReplyingBeat({ mailboxId, folder, uid }: { mailboxId: number; folder: string; uid: number }) {
  const { data } = useMessageConversation(mailboxId, folder, uid);
  usePresenceBeat(mailboxId, data?.thread, "replying");
  return null;
}

/**
 * In the composer: a reply started on a shared mailbox's open message shows
 * the others "writing a reply" while the composer is open.
 */
export function ComposeReplyPresence({ open, inReplyTo }: { open: boolean; inReplyTo: string | null }) {
  // The message open when the reply was started (not whatever is opened while writing).
  const [origin, setOrigin] = useState<{ folder: string; uid: number } | null>(null);
  useEffect(() => {
    const ui = useUiStore.getState();
    // eslint-disable-next-line react-hooks/set-state-in-effect -- taken once per reply, when the composer opens
    setOrigin(open && inReplyTo && ui.selectedMessageUid !== null ? { folder: ui.activeFolder, uid: ui.selectedMessageUid } : null);
  }, [open, inReplyTo]);
  if (!origin) return null;
  return <ReplyingPresence folder={origin.folder} uid={origin.uid} />;
}

// --- Assign -------------------------------------------------------------------------

interface AssignPickerState {
  target: { folder: string; uids: number[] } | null;
  open: (folder: string, uids: number[]) => void;
  close: () => void;
}

/** The Assign picker's target, opened from the ⋯ menus, the selection's bar and the keyboard. */
export const useAssignPicker = create<AssignPickerState>((set) => ({
  target: null,
  open: (folder, uids) => set({ target: uids.length > 0 ? { folder, uids } : null }),
  close: () => set({ target: null }),
}));

/** Open the Assign picker for rows of a shared folder the user may change; false elsewhere. */
export function openAssignPicker(folder: string, uids: number[], canEdit: boolean): boolean {
  if (!canEdit || uids.length === 0) return false;
  useAssignPicker.getState().open(folder, uids);
  return true;
}

/** The picker (mounted once with the mail view): Assign to me, a member, or nobody. */
export function AssignPickerHost() {
  const target = useAssignPicker((s) => s.target);
  const close = useAssignPicker((s) => s.close);
  if (!target) return null;
  return <AssignPicker folder={target.folder} uids={target.uids} onClose={close} />;
}

function AssignPicker({ folder, uids, onClose }: { folder: string; uids: number[]; onClose: () => void }) {
  const t = useTranslations("sharedMail");
  const shared = useSharedFolder(folder);
  const { data: members, isLoading } = useSharedMembers(shared?.mailboxId ?? null);
  const me = useMyLogin();
  const assign = useAssignConversations();
  const editors = (members ?? []).filter((m) => m.role === "send");
  const pick = (assignee: string | null) => {
    assign.mutate({ folder, uids, assignee }, { onSettled: onClose });
  };
  const item = "flex w-full items-center gap-2 rounded-md px-3 py-2 text-left text-sm hover:bg-accent focus-visible:bg-accent focus-visible:outline-none disabled:opacity-50";
  return (
    <Dialog title={t("assignTitle", { count: uids.length })} onClose={onClose} size="sm" testId="assign-picker">
      <div role="menu" aria-label={t("assignTitle", { count: uids.length })} className="flex flex-col gap-0.5">
        {me && editors.some((m) => isMe(m.login, me)) && (
          <button type="button" role="menuitem" className={item} disabled={assign.isPending} onClick={() => pick(me.toLowerCase())}>
            <UserCheck className="size-4" aria-hidden />
            {t("assignToMe")}
          </button>
        )}
        {isLoading && <p className="px-3 py-2 text-sm text-muted-foreground">{t("loading")}</p>}
        {editors
          .filter((m) => !isMe(m.login, me))
          .map((m) => (
            <button key={m.login} type="button" role="menuitem" className={item} disabled={assign.isPending} onClick={() => pick(m.login)} title={m.login}>
              <UserPlus className="size-4" aria-hidden />
              <span className="flex-1 truncate">{memberName(m.login)}</span>
              <span className="truncate text-xs text-muted-foreground">{m.login}</span>
            </button>
          ))}
        <div role="separator" className="my-1 border-t border-border" />
        <button type="button" role="menuitem" className={item} disabled={assign.isPending} onClick={() => pick(null)}>
          <UserMinus className="size-4" aria-hidden />
          {t("unassign")}
        </button>
      </div>
    </Dialog>
  );
}

// --- The list's filter ----------------------------------------------------------------

/** Assigned to me / Unassigned over a shared folder's list (nothing elsewhere). */
export function AssignedFilterChips({ folder }: { folder: string }) {
  return inSharedNamespace(folder) ? <AssignedFilterOf folder={folder} /> : null;
}

function AssignedFilterOf({ folder }: { folder: string }) {
  const t = useTranslations("sharedMail");
  const shared = useSharedFolder(folder);
  const assigned = useUiStore((s) => s.listAssigned);
  const setAssigned = useUiStore((s) => s.setListAssigned);
  if (!shared) return null;
  return (
    <div role="group" aria-label={t("filterLabel")} className="flex shrink-0 items-center gap-1.5 border-b border-border px-3 py-1.5 md:px-4" data-testid="assigned-filter">
      {ASSIGNED_FILTERS.map((f) => {
        const on = assigned === f;
        return (
          <button
            key={f}
            type="button"
            aria-pressed={on}
            data-filter={f}
            onClick={() => setAssigned(on ? null : f)}
            className={cn(
              "inline-flex shrink-0 items-center gap-1 rounded-full border px-2.5 py-0.5 text-xs font-medium transition-colors",
              on ? "border-primary bg-primary/10 text-primary" : "border-border text-muted-foreground hover:bg-accent hover:text-foreground",
            )}
          >
            {f === "me" ? <UserCheck className="size-3" aria-hidden /> : <UserMinus className="size-3" aria-hidden />}
            {f === "me" ? t("filterMine") : t("filterNobody")}
          </button>
        );
      })}
    </div>
  );
}
