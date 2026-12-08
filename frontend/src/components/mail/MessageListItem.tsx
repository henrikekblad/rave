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
import type { MessageHeader } from "@/types/message";
import { avatarColor, avatarInitial } from "@/lib/avatar";
import { useSenderPhoto } from "@/hooks/useContactPhotos";
import { PhotoFill } from "@/components/shared/PhotoFill";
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
  onBulkToggle: (uid: number) => void;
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
}

const formatDate = (dateStr: string) => formatListDate(dateStr);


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
  const senderPhoto = useSenderPhoto(message.from_address);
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
  const withSwipe = (row: React.ReactElement) => {
    if (!mobile || !swipe || bulkSelectMode) return row;
    return (
      <SwipeableRow
        right={effectiveSwipeAction(swipe.right, message.folder_name, swipe.folders)}
        left={effectiveSwipeAction(swipe.left, message.folder_name, swipe.folders)}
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
          "flex h-9 cursor-pointer items-center gap-2 border-b border-border px-3 text-sm outline-none transition-colors",
          !suppressHover && "hover:bg-accent active:bg-accent/70",
          isUnread ? "bg-background font-semibold" : "bg-transparent font-normal",
          isSelected && "bg-primary/10 hover:bg-primary/10 active:bg-primary/15",
          isDragging && "opacity-50",
        )}
      >
        {/* Bulk checkbox or unread indicator dot */}
        {bulkSelectMode ? (
          <button
            type="button"
            aria-label={isBulkSelected ? t("deselect") : t("select")}
            onClick={(e) => { e.stopPropagation(); onBulkToggle(message.uid); }}
            className={cn(
              "flex size-4 shrink-0 items-center justify-center rounded border transition-colors",
              isBulkSelected
                ? "border-primary bg-primary text-primary-foreground"
                : "border-muted-foreground/40 bg-transparent hover:border-primary",
            )}
          >
            {isBulkSelected && (
              <svg className="size-3" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                <path d="M2.5 6l2.5 2.5 4.5-5" />
              </svg>
            )}
          </button>
        ) : (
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
        )}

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
          "flex h-[84px] cursor-pointer items-start gap-3 border-b border-border px-3 py-2.5 outline-none transition-colors",
          !suppressHover && "active:bg-accent/70",
          isSelected && "bg-primary/10",
        )}
      >
        {/* Avatar: tap to select for bulk actions */}
        <button
          type="button"
          aria-label={isBulkSelected ? t("deselect") : t("select")}
          onClick={(e) => { e.stopPropagation(); onBulkToggle(message.uid); }}
          className="relative mt-0.5 flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-full text-base font-medium text-white"
          style={{ backgroundColor: isBulkSelected ? "var(--primary)" : avatarColor(message.from_address || sender) }}
        >
          {isBulkSelected ? (
            <svg className="size-5" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
              <path d="M2.5 6l2.5 2.5 4.5-5" />
            </svg>
          ) : (
            <>
              {avatarInitial(message.from_name, message.from_address)}
              <PhotoFill src={senderPhoto} />
            </>
          )}
        </button>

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
        "flex h-16 cursor-pointer flex-col justify-center border-b border-border px-3 py-1.5 outline-none transition-colors",
        !suppressHover && "hover:bg-accent active:bg-accent/70",
        isUnread ? "bg-background" : "bg-transparent",
        isSelected && "bg-primary/10 hover:bg-primary/10 active:bg-primary/15",
        isDragging && "opacity-50",
      )}
    >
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
        {/* Bulk checkbox or unread indicator dot */}
        {bulkSelectMode ? (
          <button
            type="button"
            aria-label={isBulkSelected ? t("deselect") : t("select")}
            onClick={(e) => { e.stopPropagation(); onBulkToggle(message.uid); }}
            className={cn(
              "flex size-4 shrink-0 items-center justify-center rounded border transition-colors",
              isBulkSelected
                ? "border-primary bg-primary text-primary-foreground"
                : "border-muted-foreground/40 bg-transparent hover:border-primary",
            )}
          >
            {isBulkSelected && (
              <svg className="size-3" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                <path d="M2.5 6l2.5 2.5 4.5-5" />
              </svg>
            )}
          </button>
        ) : (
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
        )}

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

        {/* Attachment icon */}
        {message.has_attachments && (
          <Paperclip className="size-3.5 shrink-0 text-muted-foreground" />
        )}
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
