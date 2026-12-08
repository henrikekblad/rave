"use client";

import { formatListDate } from "@/lib/i18n/format";
import { memo, useState, useCallback, useMemo, useRef } from "react";
import { motion } from "framer-motion";
import { Star, Paperclip } from "lucide-react";
import { cn } from "@/lib/utils";
import { usePrefetchMessage, useUpdateFlags } from "@/hooks/useMessages";
import { createScaleFadeVariants } from "@/lib/motion/variants";
import type { AnimationMode } from "@/lib/motion/config";
import { TagDots } from "./TagDots";
import { MailSourceIcon } from "./MailSource";
import type { MessageHeader } from "@/types/message";
import { AvatarSelectToggle } from "./SenderAvatar";
import { formatSnoozeTime } from "@/lib/snooze";
import { formatSendTime } from "@/lib/sendLater";
import { effectiveSwipeAction, type RowSwipe, type SwipeAction } from "@/lib/swipe";
import { SwipeableRow } from "./SwipeableRow";
import { useTranslations } from "@/lib/i18n";


interface MessageListItemProps {
  message: MessageHeader;
  isSelected: boolean;
  density: "compact" | "comfortable";
  onClick: (e: React.MouseEvent) => void;
  bulkSelectMode: boolean;
  isBulkSelected: boolean;
  /** Select or deselect this row; `shift` asks for the range from the last one. */
  onBulkToggle: (message: MessageHeader, shift: boolean) => void;
  suppressHover?: boolean;
  effectiveAnimationMode: AnimationMode;
  /** Phone layout: letter avatar and three lines (sender, subject, preview). */
  mobile?: boolean;
  /** In the Snoozed folder: when the conversation comes back (shown instead of the date). */
  snoozedUntil?: Date;
  /** A draft scheduled with "Send later": when it goes (shown instead of the date). */
  scheduledFor?: Date;
  /** Phone layout: swiping the row right or left (off in bulk selection). */
  swipe?: RowSwipe;
  /** The sender's image or letter circle at the start of the row
   *  (Settings → Reading: on phones by default, off in wider layouts). */
  showAvatar?: boolean;
}

const formatDate = (dateStr: string) => formatListDate(dateStr);

const CHECK_PATH = "M2.5 6l2.5 2.5 4.5-5";

/**
 * The row's selection checkbox at its left edge (rows without sender circles),
 * always there as in Gmail: a click toggles the row, Shift-click selects the
 * range from the last toggled row, and neither opens the message.
 */
function RowCheckbox({
  selected,
  onToggle,
  title,
}: {
  selected: boolean;
  onToggle: (shift: boolean) => void;
  title?: string;
}) {
  const t = useTranslations("mailList");
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={selected}
      aria-label={selected ? t("deselect") : t("select")}
      title={title}
      data-testid="row-checkbox"
      onClick={(e) => {
        e.stopPropagation();
        onToggle(e.shiftKey);
      }}
      // Shift-click would otherwise select the text between the two rows.
      onMouseDown={(e) => {
        if (e.shiftKey) e.preventDefault();
      }}
      // The row opens the message on Enter/Space; the checkbox's own click toggles.
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") e.stopPropagation();
      }}
      draggable={false}
      className="-m-1 flex size-6 shrink-0 items-center justify-center rounded outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <span
        className={cn(
          "flex size-4 items-center justify-center rounded border transition-colors",
          selected
            ? "border-primary bg-primary text-primary-foreground"
            : "border-muted-foreground/40 bg-transparent group-hover/row:border-muted-foreground/70 hover:border-primary!",
        )}
      >
        {selected && (
          <svg className="size-3" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <path d={CHECK_PATH} />
          </svg>
        )}
      </span>
    </button>
  );
}


export const MessageListItem = memo(function MessageListItem({
  message,
  isSelected,
  density,
  onClick,
  bulkSelectMode,
  isBulkSelected,
  onBulkToggle,
  suppressHover,
  effectiveAnimationMode,
  mobile = false,
  snoozedUntil,
  scheduledFor,
  swipe,
  showAvatar = mobile,
}: MessageListItemProps) {
  // Also re-renders this memoized row when the language changes.
  const t = useTranslations("mailList");
  const isUnread = message.unread_count > 0;
  const isFlagged = message.flags.includes("\\Flagged");
  const isThread = message.thread_count > 1;
  const sender = message.from_name || message.from_address;
  const formattedDate = scheduledFor
    ? t("scheduledFor", { time: formatSendTime(scheduledFor) })
    : snoozedUntil ? t("snoozedUntil", { time: formatSnoozeTime(snoozedUntil) }) : formatDate(message.date);
  const subject = message.subject || t("noSubject");
  const updateFlags = useUpdateFlags();
  const prefetch = usePrefetchMessage();
  // Hovering for a moment (or touching the row) loads the message ahead of the click.
  const hoverTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const prefetchHandlers = {
    onMouseEnter: () => {
      hoverTimer.current = setTimeout(() => prefetch(message.folder_name, message.uid), 120);
    },
    onMouseLeave: () => {
      if (hoverTimer.current) clearTimeout(hoverTimer.current);
    },
    onTouchStart: () => prefetch(message.folder_name, message.uid),
  };

  const toggleStar = (e: React.MouseEvent) => {
    e.stopPropagation();
    updateFlags.mutate({
      folder: message.folder_name,
      uid: message.uid,
      flags: ["\\Flagged"],
      add: !isFlagged,
    });
  };

  const toggleBulk = useCallback((shift: boolean) => onBulkToggle(message, shift), [onBulkToggle, message]);
  // Without circles every row has a checkbox at its left edge; with circles the
  // circle is the selection toggle.
  const showCheckbox = !showAvatar;
  // How to select more than one, on hover (no tooltips on a phone).
  const selectHint = mobile ? undefined : t("selectHint");

  const toggleRead = (e: React.MouseEvent) => {
    e.stopPropagation();
    updateFlags.mutate({
      folder: message.folder_name,
      uid: message.uid,
      flags: ["\\Seen"],
      add: isUnread, // if unread, add \Seen; if read, remove \Seen
    });
  };

  const [isDragging, setIsDragging] = useState(false);
  const selectionVariants = useMemo(() => createScaleFadeVariants(effectiveAnimationMode), [effectiveAnimationMode]);
  const serializedSelectionVariants = useMemo(() => JSON.stringify(selectionVariants), [selectionVariants]);
  const shouldAnimateSelection =
    isSelected &&
    (effectiveAnimationMode === "medium" || effectiveAnimationMode === "rich");

  const handleDragStart = useCallback(
    (e: React.DragEvent) => {
      e.dataTransfer.setData(
        "application/json",
        JSON.stringify({
          uid: message.uid,
          folder: message.folder_name,
          subject: message.subject,
        }),
      );
      e.dataTransfer.effectAllowed = "move";
      setIsDragging(true);
    },
    [message.uid, message.folder_name, message.subject],
  );

  const handleDragEnd = useCallback(() => {
    setIsDragging(false);
  }, []);

  const onSwipeAction = useCallback(
    (action: SwipeAction) => swipe?.onAction(action, message),
    [swipe, message],
  );
  // In selection mode the row does not swipe, but it stays wrapped: dropping the
  // wrapper would remount the row, and the circle would show its check without
  // flipping (the first selection) or its letter without flipping back (the last).
  const withSwipe = (row: React.ReactElement) => {
    if (!mobile || !swipe) return row;
    return (
      <SwipeableRow
        right={bulkSelectMode ? "none" : effectiveSwipeAction(swipe.right, message.folder_name, swipe.folders)}
        left={bulkSelectMode ? "none" : effectiveSwipeAction(swipe.left, message.folder_name, swipe.folders)}
        unread={isUnread}
        flagged={isFlagged}
        reducedMotion={swipe.reducedMotion}
        onAction={onSwipeAction}
      >
        {row}
      </SwipeableRow>
    );
  };

  if (density === "compact") {
    const compactRow = withSwipe(
      <div
        role="row"
        aria-selected={isSelected}
        tabIndex={0}
        onClick={onClick}
      {...prefetchHandlers}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onClick(e as unknown as React.MouseEvent);
          }
        }}
        draggable
        onDragStart={handleDragStart}
        onDragEnd={handleDragEnd}
        className={cn(
          "group/row flex h-9 cursor-pointer items-center gap-2 border-b border-border px-3 text-sm outline-none transition-colors",
          !suppressHover && "hover:bg-accent active:bg-accent/70",
          isUnread ? "bg-background font-semibold" : "bg-transparent font-normal",
          isSelected && "bg-primary/10 hover:bg-primary/10 active:bg-primary/15",
          isDragging && "opacity-50",
        )}
      >
        {/* Selection checkbox (rows without circles) */}
        {showCheckbox && (
          <RowCheckbox selected={isBulkSelected} onToggle={toggleBulk} title={selectHint} />
        )}

        {/* Unread indicator dot */}
        <button
          type="button"
          aria-label={isUnread ? t("markAsRead") : t("markAsUnread")}
          onClick={toggleRead}
          className="flex size-4 shrink-0 items-center justify-center rounded-full hover:bg-muted-foreground/20"
        >
          <span
            className={cn(
              "size-2 rounded-full",
              isUnread ? "bg-primary" : "bg-border",
            )}
          />
        </button>

        {/* Star */}
        <button
          type="button"
          aria-label={isFlagged ? t("unstar") : t("star")}
          onClick={toggleStar}
          className="flex size-4 shrink-0 items-center justify-center rounded-sm hover:bg-muted-foreground/20"
        >
          {isFlagged ? (
            <Star className="size-3.5 fill-primary text-primary" />
          ) : (
            <Star className="size-3.5 text-muted-foreground/40" />
          )}
        </button>

        {showAvatar && (
          <AvatarSelectToggle
            name={message.from_name}
            address={message.from_address}
            selected={isBulkSelected}
            onToggle={toggleBulk}
            animationMode={effectiveAnimationMode}
            title={selectHint}
            className="size-6 text-[11px]"
            checkClassName="size-3.5"
          />
        )}

        {/* Sender */}
        <span className={cn("w-32 shrink-0 truncate font-normal", isFlagged ? "text-primary" : "text-muted-foreground")}>{sender}</span>

        {/* Separator */}
        <span className="shrink-0 text-muted-foreground/50">&middot;</span>

        {/* Subject */}
        <span className={cn("min-w-0 flex-1 truncate", isFlagged && "text-primary")}>{subject}</span>

        {/* Thread count badge */}
        {isThread && (
          <span className="shrink-0 rounded-full bg-muted px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
            {message.thread_count}
          </span>
        )}

        {/* Tag color dots */}
        <TagDots tags={message.tags} />

        {/* Reaction emoji */}
        {message.reaction && (
          <span className="shrink-0 text-base leading-none" title={t("reaction")}>
            {message.reaction}
          </span>
        )}

        {/* The account it came through */}
        <MailSourceIcon fetchedFrom={message.fetched_from} />

        {/* Attachment icon */}
        {message.has_attachments && (
          <Paperclip className="size-3.5 shrink-0 text-muted-foreground" />
        )}

        {/* Date */}
        <span className={cn("shrink-0 text-xs", isFlagged ? "text-primary" : "text-muted-foreground")}>
          {formattedDate}
        </span>
      </div>,
    );

    if (!shouldAnimateSelection) {
      return compactRow;
    }

    return (
      <motion.div
        data-testid="message-list-item-selection-transition"
        data-motion-props={serializedSelectionVariants}
        initial={selectionVariants.initial}
        animate={selectionVariants.animate}
        exit={selectionVariants.exit}
      >
        {compactRow}
      </motion.div>
    );
  }

  // Phone layout: avatar, then sender / subject / preview.
  if (mobile) {
    const mobileRow = withSwipe(
      <div
        role="row"
        aria-selected={isSelected}
        tabIndex={0}
        onClick={onClick}
      {...prefetchHandlers}
        className={cn(
          "group/row flex h-[84px] cursor-pointer items-start gap-3 border-b border-border px-3 py-2.5 outline-none transition-colors",
          !suppressHover && "active:bg-accent/70",
          isSelected && "bg-primary/10",
        )}
      >
        {/* Avatar: tap to select for bulk actions (without circles, a small box does that) */}
        {showAvatar ? (
          <AvatarSelectToggle
            name={message.from_name}
            address={message.from_address}
            selected={isBulkSelected}
            onToggle={toggleBulk}
            animationMode={effectiveAnimationMode}
            className="mt-0.5 size-10 text-base"
          />
        ) : (
          <button
            type="button"
            aria-label={isBulkSelected ? t("deselect") : t("select")}
            onClick={(e) => { e.stopPropagation(); onBulkToggle(message, e.shiftKey); }}
            className="-ml-1 flex size-7 shrink-0 items-center justify-center"
          >
            <span
              className={cn(
                "flex size-4 items-center justify-center rounded border transition-colors",
                isBulkSelected ? "border-primary bg-primary text-primary-foreground" : "border-muted-foreground/40",
              )}
            >
              {isBulkSelected && (
                <svg className="size-3" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <path d={CHECK_PATH} />
                </svg>
              )}
            </span>
          </button>
        )}

        <div className="min-w-0 flex-1">
          {/* Sender, attachment, unread dot, date */}
          <div className="flex items-center gap-1.5">
            <span className={cn("min-w-0 flex-1 truncate text-[15px]", isUnread ? "font-semibold text-foreground" : "text-foreground/90")}>
              {sender}
            </span>
            {isThread && (
              <span className="shrink-0 rounded-full bg-muted px-1.5 text-[10px] font-medium text-muted-foreground">
                {message.thread_count}
              </span>
            )}
            <MailSourceIcon fetchedFrom={message.fetched_from} />
            {message.has_attachments && <Paperclip className="size-3.5 shrink-0 text-muted-foreground" />}
            {isUnread && (
              <button type="button" aria-label={t("markAsRead")} onClick={toggleRead} className="flex size-4 shrink-0 items-center justify-center">
                <span className="size-2 rounded-full bg-primary" />
              </button>
            )}
            <span className={cn("shrink-0 text-xs", isUnread ? "font-medium text-primary" : "text-muted-foreground")}>
              {formattedDate}
            </span>
          </div>

          {/* Subject, tags, star */}
          <div className="flex items-center gap-1.5">
            <span className={cn("min-w-0 flex-1 truncate text-sm", isUnread ? "font-medium text-foreground" : "text-foreground/80", isFlagged && "text-primary")}>
              {subject}
            </span>
            <TagDots tags={message.tags} />
            {message.reaction && <span className="shrink-0 text-sm leading-none">{message.reaction}</span>}
            <button
              type="button"
              aria-label={isFlagged ? t("unstar") : t("star")}
              onClick={toggleStar}
              className="flex size-5 shrink-0 items-center justify-center"
            >
              <Star className={cn("size-4", isFlagged ? "fill-primary text-primary" : "text-muted-foreground/40")} />
            </button>
          </div>

          {/* Preview */}
          <p className="truncate text-[13px] text-muted-foreground">{message.snippet || "\u00a0"}</p>
        </div>
      </div>,
    );

    if (!shouldAnimateSelection) return mobileRow;
    return (
      <motion.div
        data-testid="message-list-item-selection-transition"
        data-motion-props={serializedSelectionVariants}
        initial={selectionVariants.initial}
        animate={selectionVariants.animate}
        exit={selectionVariants.exit}
      >
        {mobileRow}
      </motion.div>
    );
  }

  // Comfortable layout
  const comfortableRow = (
    <div
      role="row"
      aria-selected={isSelected}
      tabIndex={0}
      onClick={onClick}
      {...prefetchHandlers}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onClick(e as unknown as React.MouseEvent);
        }
      }}
      draggable
      onDragStart={handleDragStart}
      onDragEnd={handleDragEnd}
      className={cn(
        "group/row flex h-16 cursor-pointer items-center gap-3 border-b border-border px-3 py-1.5 outline-none transition-colors",
        !suppressHover && "hover:bg-accent active:bg-accent/70",
        isUnread ? "bg-background" : "bg-transparent",
        isSelected && "bg-primary/10 hover:bg-primary/10 active:bg-primary/15",
        isDragging && "opacity-50",
      )}
    >
      {showAvatar && (
        <AvatarSelectToggle
          name={message.from_name}
          address={message.from_address}
          selected={isBulkSelected}
          onToggle={toggleBulk}
          animationMode={effectiveAnimationMode}
          title={selectHint}
          className="size-9 text-sm"
          checkClassName="size-4"
        />
      )}
      {showCheckbox && <RowCheckbox selected={isBulkSelected} onToggle={toggleBulk} title={selectHint} />}
      <div className="min-w-0 flex-1">
      {/* Top row: sender + date + star */}
      <div className="flex items-center gap-2 pl-6">
        {/* Sender name */}
        <span className={cn("min-w-0 flex-1 truncate text-xs font-normal", isFlagged ? "text-primary" : "text-muted-foreground")}>{sender}</span>

        {/* Date */}
        <span className={cn("shrink-0 text-xs font-normal", isFlagged ? "text-primary" : "text-muted-foreground")}>
          {formattedDate}
        </span>

        {/* Star */}
        <button
          type="button"
          aria-label={isFlagged ? t("unstar") : t("star")}
          onClick={toggleStar}
          className="flex size-4 shrink-0 items-center justify-center rounded-sm hover:bg-muted-foreground/20"
        >
          {isFlagged ? (
            <Star className="size-3.5 fill-primary text-primary" />
          ) : (
            <Star className="size-3.5 text-muted-foreground/40" />
          )}
        </button>
      </div>

      {/* Bottom row: checkbox/dot + subject + snippet */}
      <div className="flex items-center gap-2">
        {/* Unread indicator dot */}
        <button
          type="button"
          aria-label={isUnread ? t("markAsRead") : t("markAsUnread")}
          onClick={toggleRead}
          className="flex size-4 shrink-0 items-center justify-center rounded-full hover:bg-muted-foreground/20"
        >
          <span
            className={cn(
              "size-2 rounded-full",
              isUnread ? "bg-primary" : "bg-border",
            )}
          />
        </button>

        <span className="min-w-0 flex-1 truncate text-sm">
          <span className={cn(isUnread ? "font-medium" : "font-normal", isFlagged ? "text-primary" : "text-foreground")}>
            {subject}
          </span>
          {message.snippet && (
            <span className="font-normal text-muted-foreground">
              {" "}
              &mdash; {message.snippet}
            </span>
          )}
        </span>

        {/* Thread count badge */}
        {isThread && (
          <span className="shrink-0 rounded-full bg-muted px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
            {message.thread_count}
          </span>
        )}

        {/* Tag color dots */}
        <TagDots tags={message.tags} />

        {/* Reaction emoji */}
        {message.reaction && (
          <span className="shrink-0 text-base leading-none" title={t("reaction")}>
            {message.reaction}
          </span>
        )}

        {/* The account it came through */}
        <MailSourceIcon fetchedFrom={message.fetched_from} />

        {/* Attachment icon */}
        {message.has_attachments && (
          <Paperclip className="size-3.5 shrink-0 text-muted-foreground" />
        )}
      </div>
      </div>
    </div>
  );

  if (!shouldAnimateSelection) {
    return comfortableRow;
  }

  return (
    <motion.div
      data-testid="message-list-item-selection-transition"
      data-motion-props={serializedSelectionVariants}
      initial={selectionVariants.initial}
      animate={selectionVariants.animate}
      exit={selectionVariants.exit}
    >
      {comfortableRow}
    </motion.div>
  );
});
