"use client";

import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import type { MotionVariants } from "@/lib/motion/variants";
import type { AnimationMode } from "@/lib/motion/config";
import type { MessageSelectionKey } from "@/lib/messageSelection";
import { mutedKey } from "@/hooks/useMute";
import type { FollowUp } from "@/hooks/useFollowUps";
import type { MenuPoint } from "@/hooks/useRowMenuTrigger";
import type { RowSwipe } from "@/lib/swipe";
import { LIST_CURSOR } from "@/lib/selectionTint";
import { useTranslations } from "@/lib/i18n";
import type { MessageHeader, ThreadMessage } from "@/types/message";
import type { OutgoingKind } from "@/lib/outgoingFolders";
import { MessageListItem } from "./MessageListItem";
import { ConversationSubRow } from "./ConversationSubRow";
import { InboxSectionEmpty, InboxSectionHeader, InboxSectionMore } from "./InboxSectionRows";
import type { SectionState } from "./useMessageListData";

/**
 * A line of the list: a message's (or conversation's) row, a message of an
 * expanded conversation under it, or the line shown while an expanded
 * conversation's messages load; with inbox sections also a section's head,
 * its "Show more" and the line of a section without mail.
 */
export type DisplayRow =
  | { kind: "message"; key: MessageSelectionKey; message: MessageHeader; expanded: boolean }
  | { kind: "sub"; key: string; parent: MessageHeader; message: ThreadMessage }
  | { kind: "loading"; key: string; parent: MessageHeader }
  | { kind: "section"; key: string; section: SectionState }
  | { kind: "more"; key: string; section: SectionState }
  | { kind: "empty"; key: string; section: SectionState };

/** What every row of the list shares (the list's state and handlers). */
export interface RowContext {
  activeFolder: string;
  /** Sent and Drafts by folder name: their rows show whom a message is to. */
  outgoing: ReadonlyMap<string, OutgoingKind>;
  /** The list is Sent or Drafts itself (not a tag's): a conversation's lines there show recipients too. */
  outgoingList: boolean;
  density: "compact" | "comfortable";
  isMobile: boolean;
  keyboardNav: boolean;
  effectiveAnimationMode: AnimationMode;
  rowMotionVariants: MotionVariants;
  showingPrevious: boolean;
  snoozedFolder: string;
  snoozeTimes: Map<number, Date>;
  mutedMessages: Map<string, string>;
  followUps: Map<string, FollowUp>;
  scheduledDrafts: Map<number, Date>;
  bulkSelectMode: boolean;
  selectedMessageUids: readonly MessageSelectionKey[];
  swipe: RowSwipe | undefined;
  showAvatars: boolean;
  accountDots: boolean;
  canExpand: boolean;
  /** The list counts conversations (a section's head says so too). */
  countsConversations: boolean;
  holdToSelect: boolean;
  rowClick: (message: MessageHeader) => (e: React.MouseEvent) => void;
  onBulkToggle: (message: MessageHeader, shift: boolean) => void;
  onToggleExpand: (message: MessageHeader) => void;
  onOpenMenu: (message: MessageHeader, at: MenuPoint, row: HTMLElement) => void;
  onHold: (message: MessageHeader) => void;
  onOpenSub: (m: ThreadMessage) => void;
  onOpenSubMenu: (m: ThreadMessage, at: MenuPoint, row: HTMLElement) => void;
}

/** One line of the virtualized list, placed at its virtual row. */
export function MessageListRow({
  row,
  ctx,
  start,
  size,
  isOpen,
  isCursor,
  changed,
  staggerDelay,
}: {
  row: DisplayRow;
  ctx: RowContext;
  start: number;
  size: number;
  isOpen: boolean;
  isCursor: boolean;
  changed: boolean;
  staggerDelay: number;
}) {
  const t = useTranslations("mailList");
  const { rowMotionVariants } = ctx;
  const animateValue = {
    ...rowMotionVariants.animate,
    transition: {
      ...(rowMotionVariants.animate as { transition?: object }).transition,
      delay: staggerDelay,
    },
  };
  const position = {
    position: "absolute",
    top: start,
    left: 0,
    width: "100%",
    height: size,
  } as const;

  if (row.kind === "section" || row.kind === "more" || row.kind === "empty") {
    const section = row.section;
    return (
      <div data-testid="inbox-section-row" data-section-row={row.kind} style={position}>
        {row.kind === "section" ? (
          <InboxSectionHeader
            sectionKey={section.key}
            section={section.section}
            total={section.total}
            collapsed={section.collapsed}
            countsConversations={ctx.countsConversations}
          />
        ) : row.kind === "more" ? (
          <InboxSectionMore loading={section.isFetchingNextPage} onMore={() => section.canFetchNextPage && section.fetchNextPage()} />
        ) : (
          <InboxSectionEmpty />
        )}
      </div>
    );
  }

  if (row.kind !== "message") {
    return (
      <AnimatedDiv
        data-testid="message-list-row-transition"
        data-sub-row={row.kind === "sub" ? `${row.message.folder_name}:${row.message.uid}` : "loading"}
        data-row-cursor={isCursor ? "true" : undefined}
        variants={rowMotionVariants}
        initial={rowMotionVariants.initial}
        animate={animateValue}
        exit={rowMotionVariants.exit}
        exposeMotionProps={false}
        style={position}
      >
        {row.kind === "sub" ? (
          <ConversationSubRow
            message={row.message}
            // Elsewhere a conversation's lines say who wrote each message, the user's replies too.
            outgoing={ctx.outgoingList ? ctx.outgoing.get(row.message.folder_name) : undefined}
            activeFolder={ctx.activeFolder}
            isSelected={isOpen}
            isCursor={isCursor}
            density={ctx.density}
            mobile={ctx.isMobile}
            suppressHover={ctx.keyboardNav}
            onOpen={ctx.onOpenSub}
            onOpenMenu={ctx.showingPrevious ? undefined : ctx.onOpenSubMenu}
          />
        ) : (
          <div className="flex h-full items-center border-b border-border/60 bg-muted/30 pl-12 text-xs text-muted-foreground">
            {t("conversationLoading")}
          </div>
        )}
      </AnimatedDiv>
    );
  }

  const message = row.message;
  const isDraftMessage = message.flags.includes("\\Draft");
  const isActiveFolder = message.folder_name === ctx.activeFolder;

  return (
    <AnimatedDiv
      data-testid="message-list-row-transition"
      data-row-uid={String(message.uid)}
      data-row-cursor={isCursor ? "true" : undefined}
      className={isCursor ? LIST_CURSOR : undefined}
      data-row-changed={changed ? "true" : "false"}
      data-row-stagger-delay={String(staggerDelay)}
      variants={rowMotionVariants}
      initial={rowMotionVariants.initial}
      animate={animateValue}
      exit={rowMotionVariants.exit}
      exposeMotionProps={false}
      data-motion-props={JSON.stringify({
        initial: rowMotionVariants.initial,
        animate: animateValue,
        exit: rowMotionVariants.exit,
      })}
      style={position}
    >
      <MessageListItem
        message={message}
        isSelected={isOpen}
        outgoing={ctx.outgoing.get(message.folder_name)}
        density={ctx.density}
        onClick={ctx.rowClick(message)}
        mobile={ctx.isMobile}
        snoozedUntil={message.folder_name === ctx.snoozedFolder ? ctx.snoozeTimes.get(message.uid) : undefined}
        muted={ctx.mutedMessages.has(mutedKey(message.folder_name, message.uid))}
        followUp={ctx.followUps.get(mutedKey(message.folder_name, message.uid))}
        scheduledFor={isDraftMessage && isActiveFolder ? ctx.scheduledDrafts.get(message.uid) : undefined}
        bulkSelectMode={ctx.bulkSelectMode}
        isBulkSelected={ctx.selectedMessageUids.includes(row.key)}
        onBulkToggle={ctx.onBulkToggle}
        suppressHover={ctx.keyboardNav}
        effectiveAnimationMode={ctx.effectiveAnimationMode}
        swipe={ctx.swipe}
        showAvatar={ctx.showAvatars}
        expanded={row.expanded}
        onToggleExpand={ctx.canExpand ? ctx.onToggleExpand : undefined}
        accountDots={ctx.accountDots}
        onOpenMenu={ctx.showingPrevious ? undefined : ctx.onOpenMenu}
        onHold={ctx.holdToSelect && !ctx.showingPrevious ? ctx.onHold : undefined}
      />
    </AnimatedDiv>
  );
}
