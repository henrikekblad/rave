"use client";

import { memo, useMemo } from "react";
import { Paperclip } from "lucide-react";
import { formatCompactListDate, formatDateTime } from "@/lib/i18n/format";
import { cn } from "@/lib/utils";
import { LIST_CURSOR } from "@/lib/selectionTint";
import type { ThreadMessage } from "@/types/message";
import { formatFolderName } from "./FolderTree";
import { useRowMenuTrigger, type MenuPoint } from "@/hooks/useRowMenuTrigger";
import { useRowPerson } from "@/hooks/useRowPerson";
import type { OutgoingKind } from "@/lib/outgoingFolders";
import { armRowForPointer, TOUCH_ROW_CLASS } from "@/lib/touchInput";

/** Newest first, as the message list itself (and j goes down to the older ones). */
export function newestFirst(thread: ThreadMessage[]): ThreadMessage[] {
  const time = (m: ThreadMessage) => {
    const t = Date.parse(m.date);
    return Number.isNaN(t) ? 0 : t;
  };
  return [...thread].sort((a, b) => time(b) - time(a));
}

interface ConversationSubRowProps {
  message: ThreadMessage;
  /** In the list of Sent or Drafts, for a message there: the line shows whom it is to. */
  outgoing?: OutgoingKind;
  /** The list's folder: a message elsewhere (a reply in Sent) gets a folder chip. */
  activeFolder: string;
  /** The open message. */
  isSelected: boolean;
  /** The list's cursor (a message just closed). */
  isCursor: boolean;
  density: "compact" | "comfortable";
  mobile: boolean;
  suppressHover?: boolean;
  /** The folder chip on every line (search results, which span folders). */
  showFolder?: boolean;
  /**
   * Shown subdued: in search results, a message of the hit's conversation
   * that does not match the search itself. `title` says why.
   */
  subdued?: boolean;
  title?: string;
  onOpen: (message: ThreadMessage) => void;
  /** Opens the line's action menu, for this one message (long press, right-click, Shift+F10). */
  onOpenMenu?: (message: ThreadMessage, at: MenuPoint, row: HTMLElement) => void;
}

/**
 * One message of an expanded conversation, an indented line under the
 * conversation's row: sender, folder (when not the list's), preview and date.
 * A click opens it (in its own folder); it is not selectable for bulk actions,
 * not draggable and does not swipe: those act on the conversation's row. Its
 * action menu (`onOpenMenu`) acts on this message alone.
 */
export const ConversationSubRow = memo(function ConversationSubRow({
  message,
  outgoing,
  activeFolder,
  isSelected,
  isCursor,
  density,
  mobile,
  suppressHover,
  showFolder = false,
  subdued = false,
  title,
  onOpen,
  onOpenMenu,
}: ConversationSubRowProps) {
  const unread = !message.flags.includes("\\Seen");
  const otherFolder =
    showFolder || message.folder_name !== activeFolder ? formatFolderName(message.folder_name) : null;
  const person = useRowPerson(message, outgoing);
  const open = () => onOpen(message);
  const openMenu = useMemo(
    () => (onOpenMenu ? (at: MenuPoint, row: HTMLElement) => onOpenMenu(message, at, row) : undefined),
    [onOpenMenu, message],
  );
  const menu = useRowMenuTrigger(openMenu);

  return (
    <div
      role="row"
      aria-selected={isSelected}
      aria-level={2}
      tabIndex={0}
      data-testid="conversation-sub-row"
      data-subdued={subdued ? "true" : undefined}
      title={title}
      onClick={() => {
        if (!menu.swallowClick()) open();
      }}
      {...menu.props}
      // A finger's press and hold opens the menu without selecting text, on any layout (#174).
      onPointerDownCapture={(e) => armRowForPointer(e.currentTarget, e.pointerType, false)}
      aria-keyshortcuts={openMenu && !mobile ? "Shift+F10" : undefined}
      onKeyDown={(e) => {
        if (menu.onMenuKey(e)) return;
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          open();
        }
      }}
      className={cn(
        "relative flex h-full cursor-pointer items-center gap-2 border-b border-border/60 bg-muted/30 pr-3 text-left outline-none transition-colors",
        density === "compact" ? "pl-10 text-xs" : mobile ? "pl-14 text-sm" : "pl-12 text-sm",
        !suppressHover && "hover:bg-accent active:bg-accent/70",
        isSelected && "bg-primary/10 hover:bg-primary/10 active:bg-primary/15",
        isCursor && LIST_CURSOR,
        openMenu && (mobile ? "select-none [-webkit-touch-callout:none]" : TOUCH_ROW_CLASS),
      )}
    >
      {/* The conversation's line, down the left of its messages */}
      <span
        aria-hidden
        className={cn(
          "absolute inset-y-0 w-px bg-border",
          density === "compact" ? "left-6" : mobile ? "left-8" : "left-7",
          isSelected && "w-0.5 bg-primary",
        )}
      />
      <span
        aria-hidden
        className={cn("size-1.5 shrink-0 rounded-full", unread ? "bg-primary" : "bg-transparent")}
      />
      <span className="min-w-0 flex-1 truncate">
        <span
          title={person.title}
          className={cn(
            subdued ? "text-muted-foreground" : "text-foreground",
            unread && !subdued ? "font-bold" : subdued ? "font-normal" : "font-medium",
          )}
        >
          {person.label}
        </span>
        {otherFolder && (
          <span className="ml-1.5 rounded bg-muted px-1 text-[10px] text-muted-foreground">{otherFolder}</span>
        )}
        {message.snippet && (
          <span className="text-muted-foreground"> &mdash; {message.snippet}</span>
        )}
      </span>
      {message.has_attachments && <Paperclip className="size-3 shrink-0 text-muted-foreground" />}
      <span title={formatDateTime(message.date)} className="min-w-[3rem] shrink-0 text-right text-xs tabular-nums text-muted-foreground">
        {formatCompactListDate(message.date)}
      </span>
    </div>
  );
});
