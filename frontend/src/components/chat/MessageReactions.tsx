"use client";

import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { createPortal } from "react-dom";
import dynamic from "next/dynamic";
import { SmilePlus } from "lucide-react";
import { allowedReactions, reactionAllowed, reactorList, reactorNames } from "@/lib/chatActions";
import { useLongPress } from "@/hooks/useLongPress";
import { Dialog } from "@/components/ui/Dialog";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { ChatMessage, ChatReaction, RoomFeatures } from "@/types/chat";
import { ChatAvatar, chatAvatarUrl } from "./ChatAvatar";

const EmojiPicker = dynamic(() => import("@/components/mail/EmojiPicker").then((m) => m.EmojiPicker), { ssr: false });

/** A custom emoji's picture, or the emoji itself. */
export function ReactionKey({ r, className }: { r: Pick<ChatReaction, "key" | "image" | "shortcode">; className?: string }) {
  const src = chatAvatarUrl(r.image, 48);
  // eslint-disable-next-line @next/next/no-img-element -- served by the API, not a static asset
  if (src) return <img src={src} alt={r.shortcode ?? ""} className={cn("inline-block size-4 object-contain", className)} draggable={false} />;
  return <span className={className}>{r.key}</span>;
}

/**
 * The emoji to react with: the mail composer's picker (recently used first), or where the
 * network takes only some reactions, just those.
 */
export function ReactionPicker({
  features,
  anchor,
  onPick,
  onClose,
}: {
  features: RoomFeatures | null | undefined;
  anchor: RefObject<HTMLElement | null>;
  onPick: (key: string) => void;
  onClose: () => void;
}) {
  const allowed = allowedReactions(features);
  if (!allowed) return <EmojiPicker anchor={anchor} prefer="above" onPick={onPick} onClose={onClose} />;
  return <AllowedReactions keys={allowed} anchor={anchor} onPick={onPick} onClose={onClose} />;
}

function AllowedReactions({
  keys,
  anchor,
  onPick,
  onClose,
}: {
  keys: string[];
  anchor: RefObject<HTMLElement | null>;
  onPick: (key: string) => void;
  onClose: () => void;
}) {
  const t = useTranslations("chat");
  const root = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  useLayoutEffect(() => {
    const place = () => {
      const r = anchor.current?.getBoundingClientRect();
      if (!r) return;
      const width = Math.min(8, keys.length) * 36 + 12;
      setPos({ left: Math.max(8, Math.min(r.left, window.innerWidth - width - 8)), top: Math.max(8, r.top - 52) });
    };
    place();
  }, [anchor, keys.length]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    const onDown = (e: MouseEvent) => {
      const el = e.target as Node;
      if (!root.current?.contains(el) && !anchor.current?.contains(el)) onClose();
    };
    document.addEventListener("keydown", onKey);
    document.addEventListener("mousedown", onDown);
    return () => {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("mousedown", onDown);
    };
  }, [onClose, anchor]);
  if (!pos || typeof document === "undefined") return null;
  return createPortal(
    <div
      ref={root}
      role="menu"
      aria-label={t("addReaction")}
      data-testid="chat-allowed-reactions"
      style={{ left: pos.left, top: pos.top }}
      className="fixed z-[70] flex max-w-[calc(100vw-1rem)] flex-wrap gap-0.5 rounded-xl border border-border bg-popover p-1.5 shadow-lg"
    >
      {keys.map((k) => (
        <button
          key={k}
          type="button"
          role="menuitem"
          onClick={() => onPick(k)}
          className="flex size-8 items-center justify-center rounded-lg text-lg hover:bg-accent"
        >
          {k}
        </button>
      ))}
    </div>,
    document.body,
  );
}

/**
 * One reaction: its emoji and count; the user's own outlined in the accent colour; who reacted on
 * hover. A tap or click toggles the user's own; a long press (touch) or a right-click opens the
 * reactions sheet instead, without toggling and without the browser's menu or a text selection.
 */
function ReactionChip({
  r,
  onToggle,
  canToggle,
  onShowAll,
}: {
  r: ChatReaction;
  onToggle: () => void;
  canToggle: boolean;
  onShowAll: () => void;
}) {
  const t = useTranslations("chat");
  const { names, others } = reactorNames(r, t("you"));
  const who = others > 0 ? t("reactedByMore", { names: names.join(", "), count: others }) : names.join(", ");
  const what = r.shortcode ?? r.key;
  const label = t("reactedWith", { names: who, emoji: what });
  const long = useLongPress(() => onShowAll());
  // A finger is down on the chip (a long press may become the browser's context menu first).
  const touching = useRef(false);
  // The press already opened the sheet by the browser's context menu: its click is not a tap.
  const pressed = useRef(false);
  return (
    <span className="group/chip relative">
      <button
        type="button"
        {...long.handlers}
        onPointerDown={(e) => {
          // Touch and pen only: a mouse has its right button.
          if (e.pointerType === "mouse") return;
          touching.current = true;
          pressed.current = false;
          long.handlers.onPointerDown(e);
        }}
        onPointerUp={() => {
          touching.current = false;
          long.handlers.onPointerUp();
        }}
        onPointerCancel={() => {
          touching.current = false;
          long.handlers.onPointerCancel();
        }}
        onClick={() => {
          touching.current = false;
          // The click that ends a long press is not a tap.
          if (long.triggered.current || pressed.current) {
            long.resetTriggered();
            pressed.current = false;
            return;
          }
          if (canToggle) onToggle();
        }}
        onContextMenu={(e) => {
          // Not the browser's menu, nor the message's (the row's long press).
          e.preventDefault();
          e.stopPropagation();
          if (long.triggered.current || pressed.current) return;
          if (touching.current) {
            // The press is over as a long press: the click after it must not toggle.
            long.handlers.onPointerCancel();
            pressed.current = true;
          }
          onShowAll();
        }}
        aria-disabled={!canToggle || undefined}
        aria-pressed={r.own}
        aria-label={label}
        aria-haspopup="dialog"
        data-testid="chat-reaction"
        data-key={r.key}
        data-own={r.own}
        className={cn(
          "flex h-6 touch-manipulation select-none items-center gap-1 rounded-full border px-2 text-xs tabular-nums transition-colors [-webkit-touch-callout:none] aria-disabled:cursor-default",
          r.own
            ? "border-primary bg-primary/25 font-semibold text-primary hover:bg-primary/35"
            : "border-border bg-muted/50 text-foreground/80 hover:border-foreground/30 hover:bg-muted",
        )}
      >
        <ReactionKey r={r} className="text-sm leading-none" />
        <span className="font-medium">{r.count}</span>
      </button>
      <span
        role="tooltip"
        className="pointer-events-none absolute bottom-full left-1/2 z-30 mb-1.5 hidden w-max max-w-60 -translate-x-1/2 rounded-md bg-foreground px-2 py-1 text-center text-[11px] leading-snug text-background shadow-md group-hover/chip:block"
      >
        <span className="mb-0.5 block text-lg leading-none">
          <ReactionKey r={r} className="size-6" />
        </span>
        {label}
      </span>
    </span>
  );
}

/** People's pictures from the loaded timeline (user ID → avatar path), for the reactions sheet. */
export const ReactorAvatars = createContext<ReadonlyMap<string, string | null>>(new Map());

/**
 * Who reacted to a message, all of them: an "All" tab (each person once, with their reactions)
 * and one per emoji, as in Slack and WhatsApp. A sheet from the bottom on a phone, a dialog on
 * a computer.
 */
export function ReactionsDialog({ reactions, initialKey, onClose }: { reactions: ChatReaction[]; initialKey?: string | null; onClose: () => void }) {
  const t = useTranslations("chat");
  const avatars = useContext(ReactorAvatars);
  const [tab, setTab] = useState<string | null>(initialKey ?? null);
  // A reaction taken back while the sheet is open: back to All.
  const shown = tab !== null && reactions.some((r) => r.key === tab) ? tab : null;
  const { people, unlisted } = reactorList(reactions, t("you"), shown ?? undefined);
  const total = reactions.reduce((n, r) => n + r.count, 0);
  const tabClass = (on: boolean) =>
    cn(
      "flex h-8 shrink-0 items-center gap-1 rounded-full border px-3 text-sm tabular-nums transition-colors",
      on ? "border-primary bg-primary/15 font-semibold text-primary" : "border-border text-muted-foreground hover:bg-accent hover:text-foreground",
    );
  return (
    <Dialog title={t("reactions")} size="sm" mobile="sheet" onClose={onClose} testId="chat-reactions-sheet" bodyClassName="p-0">
      <div role="tablist" aria-label={t("reactions")} className="flex gap-1.5 overflow-x-auto px-4 pb-2 pt-1">
        <button type="button" role="tab" aria-selected={shown === null} onClick={() => setTab(null)} className={tabClass(shown === null)} data-testid="chat-reactions-tab">
          {t("reactionsAll")} <span>{total}</span>
        </button>
        {reactions.map((r) => (
          <button
            key={r.key}
            type="button"
            role="tab"
            aria-selected={shown === r.key}
            aria-label={`${r.shortcode ?? r.key} ${r.count}`}
            onClick={() => setTab(r.key)}
            className={tabClass(shown === r.key)}
            data-testid="chat-reactions-tab"
            data-key={r.key}
          >
            <ReactionKey r={r} className="text-base leading-none" /> <span>{r.count}</span>
          </button>
        ))}
      </div>
      <ul role="tabpanel" className="max-h-[60dvh] overflow-y-auto border-t border-border py-1" data-testid="chat-reactors">
        {people.map((p) => (
          <li key={p.own ? "own" : p.user_id} className="flex items-center gap-3 px-4 py-2" data-testid="chat-reactor">
            <ChatAvatar avatar={p.user_id ? avatars.get(p.user_id) : null} name={p.name} seed={p.user_id || p.name} thumb={48} className="size-8 shrink-0 text-xs" />
            <span className="min-w-0 flex-1 truncate text-sm">{p.name}</span>
            {shown === null && (
              <span className="flex shrink-0 items-center gap-1 text-base" aria-hidden>
                {p.keys.map((k) => {
                  const r = reactions.find((x) => x.key === k);
                  return r ? <ReactionKey key={k} r={r} /> : null;
                })}
              </span>
            )}
          </li>
        ))}
        {unlisted > 0 && (
          <li className="px-4 py-2 text-sm text-muted-foreground" data-testid="chat-reactors-unlisted">
            {t("reactionsUnlisted", { count: unlisted })}
          </li>
        )}
      </ul>
    </Dialog>
  );
}

/**
 * Under a message (as in Slack): its reactions as chips (emoji and count), then a round "add
 * reaction" button. A click on a chip adds or takes back the user's own; a long press or a
 * right-click shows who reacted.
 */
export function MessageReactions({
  m,
  features,
  align,
  onToggle,
  onShowAll,
}: {
  m: ChatMessage;
  features: RoomFeatures | null | undefined;
  align: "start" | "end";
  onToggle: (key: string) => void;
  /** Opens the reactions sheet, at a reaction's tab. */
  onShowAll: (key: string) => void;
}) {
  const t = useTranslations("chat");
  const [picking, setPicking] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  const reactions = m.reactions ?? [];
  if (reactions.length === 0) return null;
  const canAdd = reactionAllowed(features, "\u{1F44D}") || !!allowedReactions(features);
  return (
    <div className={cn("mt-1 flex flex-wrap items-center gap-1", align === "end" && "justify-end")} data-testid="chat-reactions">
      {reactions.map((r) => (
        <ReactionChip
          key={r.key}
          r={r}
          canToggle={r.own || reactionAllowed(features, r.key)}
          onToggle={() => onToggle(r.key)}
          onShowAll={() => onShowAll(r.key)}
        />
      ))}
      {canAdd && (
        <button
          ref={anchor}
          type="button"
          onClick={() => setPicking((p) => !p)}
          aria-label={t("addReaction")}
          title={t("addReaction")}
          data-testid="chat-reaction-add"
          className="flex h-6 w-7 items-center justify-center rounded-full border border-border bg-muted/50 text-muted-foreground transition-colors hover:border-foreground/30 hover:text-foreground"
        >
          <SmilePlus className="size-3.5" />
        </button>
      )}
      {picking && (
        <ReactionPicker
          features={features}
          anchor={anchor}
          onPick={(k) => {
            setPicking(false);
            onToggle(k);
          }}
          onClose={() => setPicking(false)}
        />
      )}
    </div>
  );
}
