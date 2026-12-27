"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Check, Loader2, Search, UserPlus, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/Dialog";
import { ResizeHandle } from "@/components/shared/ResizeHandle";
import { personAvatar, type ChatPerson } from "@/hooks/useChatNew";
import { useChatRoster, useInvitePeople, useInviteToRoom, useRevokeInvite, useRosterFollowsRoom, type InviteSource } from "@/hooks/useChatRoster";
import { useDebouncedValue } from "@/hooks/useDebouncedValue";
import { useIsMobile } from "@/hooks/useIsMobile";
import { ApiRequestError } from "@/lib/apiErrors";
import { networkName, roomTitle } from "@/lib/chat";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";
import type { ChatRoom, ChatRosterPage, ChatRosterPerson } from "@/types/chat";
import { ChatAvatar } from "./ChatAvatar";
import type { ProfileTarget } from "./ChatProfilePanel";

type T = ReturnType<typeof useTranslations<"chat.members">>;

/** Closer to the end of the list than this (px) loads the next page. */
const LOAD_MORE_AT = 200;

const fieldClass = "w-full rounded-md border border-border bg-background px-2.5 py-1.5 text-sm outline-none focus:ring-2 focus:ring-primary/50";

/** The server's refusal of an invite or its revoke as a sentence (the server's message otherwise). */
export function memberError(t: T, err: unknown): string {
  const code = err instanceof ApiRequestError ? err.code : undefined;
  switch (code) {
    case "CHAT_INVITE_BAD_ID":
      return t("errorBadId");
    case "CHAT_INVITE_OWN":
      return t("errorOwn");
    case "CHAT_INVITE_MEMBER":
      return t("errorMember");
    case "CHAT_INVITE_FORBIDDEN":
      return t("errorForbidden");
    case "CHAT_INVITE_UNSUPPORTED":
      return t("errorUnsupported");
    case "CHAT_INVITE_NOT_ON_NETWORK":
      return t("errorNotOnNetwork");
    case "CHAT_INVITE_GHOST":
      return t("errorGhost");
    case "CHAT_ADDRESS_REMOTE":
      return t("errorRemote");
    case "CHAT_INVITE_NOT_INVITED":
      return t("errorNotInvited");
    default:
      return err instanceof Error ? err.message : String(err);
  }
}

/** Where the invite dialog finds people for the room, from the roster's `invite` (null: no invites here). */
export function inviteSource(room: Pick<ChatRoom, "account">, invite: ChatRosterPage["invite"] | undefined): InviteSource | null {
  if (invite?.mode === "matrix") return { kind: "matrix", account: room.account ?? "main" };
  if (invite?.mode === "network" && invite.bridge) return { kind: "network", bridge: invite.bridge, loginId: invite.login_id };
  return null;
}

/** The panel's width: as the profile panel's (they share the place and the width). */
function clampWidth(w: number): number {
  const max = typeof window === "undefined" ? 800 : window.innerWidth * 0.6;
  return Math.round(Math.max(300, Math.min(w, max)));
}

/** One person: picture and name, a click opens their profile; an invite can be taken back. */
function PersonRow({
  p,
  onOpen,
  onRevoke,
  revoking,
}: {
  p: ChatRosterPerson;
  onOpen: (p: ChatRosterPerson) => void;
  onRevoke: ((p: ChatRosterPerson) => void) | null;
  revoking: boolean;
}) {
  const t = useTranslations("chat.members");
  return (
    <li className="group flex items-center gap-1 px-2" data-testid="chat-member" data-user-id={p.user_id} data-membership={p.membership}>
      <button
        type="button"
        onClick={() => onOpen(p)}
        className="flex min-w-0 flex-1 items-center gap-2.5 rounded-md px-2 py-1.5 text-left hover:bg-accent"
        aria-label={t("openProfile", { name: p.name })}
      >
        <ChatAvatar avatar={p.avatar} name={p.name} seed={p.user_id} className="size-8 text-xs" thumb={48} />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-sm">
            {p.name}
            {p.own && <span className="ml-1 text-xs text-muted-foreground">({t("you")})</span>}
          </span>
          {p.name !== p.user_id && <span className="block truncate text-xs text-muted-foreground">{p.user_id}</span>}
        </span>
      </button>
      {onRevoke && p.can_revoke && (
        <Button
          variant="ghost"
          size="icon"
          className="size-7 shrink-0"
          aria-label={t("revokeOf", { name: p.name })}
          title={t("revoke")}
          disabled={revoking}
          onClick={() => onRevoke(p)}
          data-testid="chat-member-revoke"
        >
          {revoking ? <Loader2 className="size-3.5 animate-spin" /> : <X className="size-3.5" />}
        </Button>
      )}
    </li>
  );
}

/**
 * The room's members beside it (#285): who is in it and who is invited, with search and more on
 * scroll; a click opens the person's profile. Invite where the room's network takes invites from
 * here (and the power levels let the user), else a note that people are added in the network's
 * own app. Over the room on a phone.
 */
export function ChatMembersPanel({ room, onClose, onOpenProfile }: { room: ChatRoom; onClose: () => void; onOpenProfile: (p: ProfileTarget) => void }) {
  const t = useTranslations("chat.members");
  const mobile = useIsMobile();
  const [query, setQuery] = useState("");
  const q = useDebouncedValue(query.trim(), 250);
  const roster = useChatRoster(room.id, q);
  useRosterFollowsRoom(room);
  const revoke = useRevokeInvite(room.id);
  const [inviting, setInviting] = useState(false);
  const width = useUiStore((s) => s.chatThreadWidth);
  const setWidth = useUiStore((s) => s.setChatThreadWidth);
  const shownWidth = clampWidth(width);
  const getWidth = useCallback(() => shownWidth, [shownWidth]);
  const resize = useCallback((w: number) => setWidth(clampWidth(w)), [setWidth]);

  const pages = roster.data?.pages;
  const first = pages?.[0];
  const joined = useMemo(() => pages?.flatMap((p) => p.joined) ?? [], [pages]);
  const invited = first?.invited ?? [];
  const counts = first?.counts ?? room.members ?? { joined: 0, invited: 0 };
  const invite = first?.invite;
  const source = inviteSource(room, invite);
  const network = invite?.network ? networkName(invite.network) : null;

  const scroller = useRef<HTMLDivElement>(null);
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = roster;
  const loadMore = useCallback(() => {
    const el = scroller.current;
    if (!el || !hasNextPage || isFetchingNextPage) return;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < LOAD_MORE_AT) void fetchNextPage();
  }, [hasNextPage, isFetchingNextPage, fetchNextPage]);
  // A short first page does not scroll: the next one comes at once.
  useEffect(loadMore, [loadMore, joined.length]);

  const open = (p: ChatRosterPerson) => onOpenProfile({ userId: p.user_id, name: p.name, avatar: p.avatar });
  const takeBack = (p: ChatRosterPerson) =>
    revoke.mutate(p.user_id, {
      onSuccess: () => toast.success(t("revoked")),
      onError: (err) => toast.error(t("revokeFailed", { error: memberError(t, err) })),
    });

  return (
    <>
      {!mobile && <ResizeHandle reverse getSize={getWidth} setSize={resize} />}
      <aside
        aria-label={t("title")}
        data-testid="chat-members"
        className={cn("flex min-h-0 flex-col bg-background", mobile ? "absolute inset-0 z-20" : "shrink-0 border-l border-border")}
        style={mobile ? undefined : { width: shownWidth }}
        onKeyDown={(e) => {
          if (e.key === "Escape" && !inviting && !e.defaultPrevented) {
            e.preventDefault();
            onClose();
          }
        }}
      >
        <div className="flex items-center gap-2 border-b border-border px-3 py-2">
          <h3 className="min-w-0 flex-1 truncate text-sm font-semibold">{t("title")}</h3>
          {source && (
            <Button size="sm" variant="outline" onClick={() => setInviting(true)} data-testid="chat-members-invite">
              <UserPlus className="size-4" aria-hidden />
              {t("invite")}
            </Button>
          )}
          <Button variant="ghost" size="icon" aria-label={t("close")} title={t("close")} onClick={onClose} autoFocus={!mobile} data-testid="chat-members-close">
            <X className="size-4" />
          </Button>
        </div>
        {invite?.mode === "not_on_network" && (
          <p className="border-b border-border bg-muted/40 px-3 py-1.5 text-xs text-muted-foreground" data-testid="chat-members-network-note">
            {network ? t("notOnNetwork", { network }) : t("notOnNetworkGeneric")}
          </p>
        )}
        <div className="relative px-3 py-2">
          <Search className="absolute left-5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("search")}
            aria-label={t("search")}
            data-testid="chat-members-search"
            className={cn(fieldClass, "pl-8")}
          />
        </div>
        <div ref={scroller} onScroll={loadMore} className="min-h-0 flex-1 overflow-y-auto pb-4" data-testid="chat-members-list">
          {roster.isLoading ? (
            <div className="flex justify-center p-4">
              <Loader2 className="size-5 animate-spin text-muted-foreground" />
            </div>
          ) : roster.isError && !first ? (
            <p className="p-4 text-sm text-destructive">{t("loadFailed")}</p>
          ) : joined.length === 0 && invited.length === 0 ? (
            <p className="p-4 text-sm text-muted-foreground">{q ? t("noMatches") : t("empty")}</p>
          ) : (
            <>
              {joined.length > 0 && (
                <section aria-label={t("joined", { count: counts.joined })}>
                  <h4 className="px-4 pb-1 pt-2 text-xs font-medium text-muted-foreground">{t("joined", { count: counts.joined })}</h4>
                  <ul>
                    {joined.map((p) => (
                      <PersonRow key={p.user_id} p={p} onOpen={open} onRevoke={null} revoking={false} />
                    ))}
                  </ul>
                </section>
              )}
              {isFetchingNextPage && (
                <div className="flex justify-center py-2" role="status" aria-label={t("loadingMore")}>
                  <Loader2 className="size-4 animate-spin text-muted-foreground" />
                </div>
              )}
              {invited.length > 0 && (
                <section aria-label={t("invited", { count: counts.invited })}>
                  <h4 className="px-4 pb-1 pt-3 text-xs font-medium text-muted-foreground">{t("invited", { count: counts.invited })}</h4>
                  <ul>
                    {invited.map((p) => (
                      <PersonRow key={p.user_id} p={p} onOpen={open} onRevoke={takeBack} revoking={revoke.isPending && revoke.variables === p.user_id} />
                    ))}
                  </ul>
                </section>
              )}
            </>
          )}
        </div>
      </aside>
      {inviting && source && (
        <InviteDialog room={room} source={source} network={network} known={[...joined, ...invited].map((p) => p.user_id)} onClose={() => setInviting(false)} />
      )}
    </>
  );
}

/**
 * Find people and invite them: on Matrix by name, contact or Matrix ID; on a network its people.
 * Those the panel already lists (`known`: joined or invited) are left out.
 */
export function InviteDialog({
  room,
  source,
  network,
  known,
  onClose,
}: {
  room: ChatRoom;
  source: InviteSource;
  network: string | null;
  known: string[];
  onClose: () => void;
}) {
  const t = useTranslations("chat.members");
  const tc = useTranslations("common");
  const [query, setQuery] = useState("");
  const searched = useDebouncedValue(query.trim(), 300);
  const people = useInvitePeople(source, searched);
  const [picked, setPicked] = useState<ChatPerson[]>([]);
  const invite = useInviteToRoom(room.id);
  const [failures, setFailures] = useState<string[]>([]);
  const matrix = source.kind === "matrix";
  const avatarAccount = matrix ? source.account : "main";

  const toggle = (p: ChatPerson) => setPicked((cur) => (cur.some((x) => x.id === p.id) ? cur.filter((x) => x.id !== p.id) : [...cur, p]));
  const label = (p: ChatPerson) => p.name ?? p.mxid ?? p.id;
  const send = () => {
    const ids = picked.map((p) => p.mxid ?? p.id);
    if (ids.length === 0) return;
    setFailures([]);
    invite.mutate(ids, {
      onSuccess: (failed) => {
        const done = ids.length - failed.length;
        if (done > 0) toast.success(t("invitedToast", { count: done }));
        if (failed.length === 0) {
          onClose();
          return;
        }
        setPicked((cur) => cur.filter((p) => failed.some((f) => f.userId === (p.mxid ?? p.id))));
        setFailures(
          failed.map((f) => {
            const p = picked.find((x) => (x.mxid ?? x.id) === f.userId);
            return t("inviteFailed", { name: p ? label(p) : f.userId, error: memberError(t, f.error) });
          }),
        );
      },
    });
  };

  const results = (people.data ?? []).filter((p) => !known.includes(p.mxid ?? p.id));
  return (
    <Dialog
      title={t("inviteTitle", { room: roomTitle(room) })}
      description={matrix ? t("inviteDescriptionMatrix") : t("inviteDescriptionNetwork", { network: network ?? "" })}
      testId="chat-invite-dialog"
      onClose={onClose}
      bodyClassName="flex flex-col"
    >
      {picked.length > 0 && (
        <div className="mb-2 flex flex-wrap gap-1" data-testid="chat-invite-picked">
          {picked.map((p) => (
            <button
              key={p.id}
              type="button"
              onClick={() => toggle(p)}
              className="inline-flex items-center gap-1 rounded-full bg-accent px-2 py-0.5 text-xs"
              aria-label={t("unpick", { name: label(p) })}
            >
              {label(p)}
              <X className="size-3" />
            </button>
          ))}
        </div>
      )}
      <div className="relative">
        <Search className="absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden />
        <input
          autoFocus
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={matrix ? t("inviteSearchMatrix") : t("inviteSearchNetwork", { network: network ?? "" })}
          aria-label={t("inviteSearch")}
          data-testid="chat-invite-search"
          className={cn(fieldClass, "pl-8")}
        />
      </div>
      <div className="mt-2 min-h-24 flex-1 overflow-y-auto" role="listbox" aria-multiselectable aria-label={t("invitePeople")} data-testid="chat-invite-results">
        {people.isFetching && results.length === 0 ? (
          <div className="flex justify-center p-4">
            <Loader2 className="size-5 animate-spin text-muted-foreground" />
          </div>
        ) : people.error ? (
          <p className="p-3 text-sm text-destructive">{memberError(t, people.error)}</p>
        ) : results.length === 0 ? (
          searched || !matrix ? <p className="p-3 text-sm text-muted-foreground">{t("inviteNoResults")}</p> : null
        ) : (
          results.map((p) => {
            const on = picked.some((x) => x.id === p.id);
            const sub = matrix ? (p.name ? p.mxid : null) : (p.identifiers ?? []).map((i) => i.replace(/^tel:/, "")).join(", ");
            return (
              <button
                key={p.id}
                type="button"
                role="option"
                aria-selected={on}
                onClick={() => toggle(p)}
                className={cn("flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left hover:bg-accent", on && "bg-accent/60")}
              >
                <ChatAvatar avatar={personAvatar(p.avatar, avatarAccount)} name={label(p)} seed={p.mxid ?? p.id} className="size-8 text-xs" thumb={48} />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-sm">
                    {label(p)}
                    {p.contact && <span className="ml-1.5 text-xs text-muted-foreground">· {t("contact")}</span>}
                  </span>
                  {sub && <span className="block truncate text-xs text-muted-foreground">{sub}</span>}
                </span>
                {on && <Check className="size-4 text-primary" />}
              </button>
            );
          })
        )}
      </div>
      {failures.length > 0 && (
        <ul role="alert" className="mt-2 space-y-0.5 text-sm text-destructive" data-testid="chat-invite-error">
          {failures.map((f) => (
            <li key={f}>{f}</li>
          ))}
        </ul>
      )}
      <div className="mt-3 flex justify-end gap-2">
        <Button type="button" variant="ghost" size="sm" onClick={onClose}>
          {tc("cancel")}
        </Button>
        <Button type="button" size="sm" onClick={send} disabled={picked.length === 0 || invite.isPending} data-testid="chat-invite-send">
          {invite.isPending && <Loader2 className="size-4 animate-spin" />}
          {t("inviteSend", { count: picked.length })}
        </Button>
      </div>
    </Dialog>
  );
}
