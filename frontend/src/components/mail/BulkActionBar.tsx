"use client";

import { useState, useRef, useCallback, useMemo } from "react";
import { AnimatePresence } from "framer-motion";
import {
  Archive,
  Mail,
  MailOpen,
  Star,
  Trash2,
  FolderInput,
  Tag,
  X,
  Loader2,
  AlarmClock,
  AlarmClockOff,
  Bell,
  BellOff,
  ShieldOff,
  ShieldCheck,
  Minus,
  FileArchive,
  MoreHorizontal,
  UserPlus,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { useUiStore } from "@/stores/useUiStore";
import { useClickOutside } from "@/hooks/useClickOutside";
import { createFadeSlideVariants, type MotionVariants } from "@/lib/motion/variants";
import { getMotionTokens } from "@/lib/motion/config";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import { ActionTooltip, ActionTooltipProvider } from "./ActionTooltip";
import { SnoozePicker } from "./SnoozeMenu";
import { useTranslations } from "@/lib/i18n";
import { formatNumber } from "@/lib/i18n/format";
import { formatFolderName } from "./FolderTree";
import { useMenuKeyboard } from "@/hooks/useMenuKeyboard";
import { menuFitClass, useMenuFit, type MenuFit } from "@/hooks/useMenuFit";
import { useBulkActions } from "./useBulkActions";
import { TagFilterMenu } from "./TagFilterMenu";
import { takeImplicitSelection } from "@/lib/shortcuts/handlers";
import { PointMenu, type PointMenuItem } from "@/components/shared/PointMenu";
import { DemoLocked, LOCKED_CLASS, useDemo } from "@/components/shared/DemoLocked";

const actionClass = cn(
  "flex size-6 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent active:bg-accent/70 hover:text-foreground",
  "disabled:pointer-events-none disabled:opacity-50",
);

/**
 * The selection's actions in wider layouts: the content of the list's header
 * row while messages are selected (MessageList swaps the folder name, count
 * and buttons for this, next to the select-all box), at the header's height,
 * so the list never moves down. Phones show the actions in the top app bar
 * instead (SelectionAppBar); only one of the two is mounted at a time, as both
 * answer the selection shortcuts through useBulkActions.
 */
export function BulkActionBar() {
  const t = useTranslations("bulk");
  const tl = useTranslations("mailList");
  const tm = useTranslations("mute");
  const tx = useTranslations("mboxExport");
  const ts = useTranslations("sharedMail");
  const tr = useTranslations("reader.actions");
  const demo = useDemo();
  const [moveMenuOpen, setMoveMenuOpen] = useState(false);
  const [tagMenuOpen, setTagMenuOpen] = useState(false);
  const [snoozeMenuOpen, setSnoozeMenuOpen] = useState(false);
  // The ⋯ menu (Gmail's .), where it opens: under its button.
  // Where the ⋯ menu opens, and the button that gets the focus back after.
  const [moreAt, setMoreAt] = useState<{ x: number; y: number; from: HTMLElement | null } | null>(null);
  const moreButtonRef = useRef<HTMLButtonElement>(null);
  const morePicked = useRef(false);
  const snoozeMenuRef = useRef<HTMLDivElement>(null);
  const moveMenuRef = useRef<HTMLDivElement>(null);
  const tagMenuRef = useRef<HTMLDivElement>(null);

  const {
    selectedUids,
    activeFolder,
    folders,
    allTags,
    isBusy,
    clearBulkSelection,
    handleMarkRead,
    handleMarkUnread,
    handleStar,
    handleDelete,
    handleMoveTo: moveTo,
    handleArchive,
    canArchive,
    handleBulkTag: addTag,
    handleBulkUntag: removeTag,
    canSpam,
    handleSpam,
    canNotJunk,
    handleNotJunk,
    allMatching,
    matchingCount,
    canSnooze,
    canUnsnooze,
    handleSnooze,
    handleUnsnooze,
    allMuted,
    handleMute,
    canAssign,
    handleAssign,
    handleExportMbox,
    releaseImplicitSelection,
  } = useBulkActions({
    openMove: useCallback(() => setMoveMenuOpen(true), []),
    openTags: useCallback(() => setTagMenuOpen(true), []),
    openSnooze: useCallback(() => setSnoozeMenuOpen(true), []),
    openMore: useCallback(() => {
      const button = moreButtonRef.current;
      const r = button?.getBoundingClientRect();
      setMoreAt(r ? { x: r.left, y: r.bottom + 4, from: button } : { x: 8, y: 48, from: null });
    }, []),
  });

  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  // Fades in over the fast duration, like the phone's selection bar; no slide,
  // as it takes the place of the header's own content.
  const fade = useMemo<MotionVariants>(() => {
    const { duration } = getMotionTokens(effectiveAnimationMode);
    const transition = { type: "tween" as const, duration: duration.fast, ease: [0.2, 0, 0, 1] as const };
    return { initial: { opacity: 0 }, animate: { opacity: 1, transition }, exit: { opacity: 0, transition } };
  }, [effectiveAnimationMode]);
  const menuVariants = useMemo(() => createFadeSlideVariants(effectiveAnimationMode, "y"), [effectiveAnimationMode]);

  // Closed without a pick: a row selected only for the key (v, l, b on the
  // list's cursor) is no longer selected.
  const closeMoveMenu = useCallback(() => {
    setMoveMenuOpen(false);
    releaseImplicitSelection();
  }, [releaseImplicitSelection]);
  const closeTagMenu = useCallback(() => {
    setTagMenuOpen(false);
    releaseImplicitSelection();
  }, [releaseImplicitSelection]);
  useClickOutside(moveMenuRef, closeMoveMenu, moveMenuOpen);
  useClickOutside(tagMenuRef, closeTagMenu, tagMenuOpen);
  const closeSnoozeMenu = useCallback(() => {
    setSnoozeMenuOpen(false);
    releaseImplicitSelection();
  }, [releaseImplicitSelection]);
  useClickOutside(snoozeMenuRef, closeSnoozeMenu, snoozeMenuOpen);
  useMenuKeyboard(moveMenuRef, moveMenuOpen, closeMoveMenu);
  useMenuKeyboard(snoozeMenuRef, snoozeMenuOpen, closeSnoozeMenu);
  // Long folder and tag lists scroll inside their menus, which fit in the window (#185).
  const moveFit = useMenuFit(moveMenuRef, moveMenuOpen, { gap: 8 });
  const tagFit = useMenuFit(tagMenuRef, tagMenuOpen, { gap: 8 });
  const snoozeFit = useMenuFit(snoozeMenuRef, snoozeMenuOpen, { gap: 8 });
  const fitClass = (fit: MenuFit | null) => menuFitClass(fit, { below: "top-full mt-2", above: "bottom-full mb-2" });

  const handleMoveTo = (folder: string) => {
    takeImplicitSelection();
    setMoveMenuOpen(false);
    moveTo(folder);
  };
  // Tags keep the selection; a row selected only for the key is let go by the action itself.
  const handleBulkTag = (tagId: string) => {
    addTag(tagId);
    setTagMenuOpen(false);
  };
  const handleBulkUntag = (tagId: string) => {
    removeTag(tagId);
    setTagMenuOpen(false);
  };

  // Closed without a pick: a row selected only for the key is let go. The
  // menu closes before its item runs, so the check waits for that.
  const closeMore = () => {
    setMoreAt(null);
    queueMicrotask(() => {
      if (!morePicked.current) releaseImplicitSelection();
      morePicked.current = false;
    });
  };
  /** An item of the ⋯ menu: with `keep` the row selected for the key stays (a menu of the bar, or an action that keeps the selection, lets it go itself). */
  const pick = (run: () => void, keep = false) => () => {
    morePicked.current = true;
    if (!keep) takeImplicitSelection();
    run();
  };
  const moreItems: PointMenuItem[] = [
    ...(canArchive ? [{ key: "archive", label: tl("archive"), icon: <Archive className="size-4" />, onSelect: pick(handleArchive) }] : []),
    // These keep the selection; they let go of a row selected only for the key themselves.
    { key: "read", label: t("markAsRead"), icon: <MailOpen className="size-4" />, onSelect: pick(handleMarkRead, true) },
    { key: "unread", label: t("markAsUnread"), icon: <Mail className="size-4" />, onSelect: pick(handleMarkUnread, true) },
    { key: "star", label: t("star"), icon: <Star className="size-4" />, onSelect: pick(handleStar, true) },
    ...(canSnooze ? [{ key: "snooze", label: t("snoozeMore"), icon: <AlarmClock className="size-4" />, onSelect: pick(() => setSnoozeMenuOpen(true), true) }] : []),
    { key: "tags", label: t("addTagMore"), icon: <Tag className="size-4" />, onSelect: pick(() => setTagMenuOpen(true), true) },
    { key: "move", label: t("moveToFolderMore"), icon: <FolderInput className="size-4" />, onSelect: pick(() => setMoveMenuOpen(true), true) },
    ...(!allMatching
      ? [{ key: "mute", label: allMuted ? tm("unmute") : tm("muteConversation"), icon: allMuted ? <Bell className="size-4" /> : <BellOff className="size-4" />, onSelect: pick(handleMute) }]
      : []),
    ...(canAssign ? [{ key: "assign", label: ts("assignEllipsis"), icon: <UserPlus className="size-4" />, onSelect: pick(() => void handleAssign()) }] : []),
    ...(canSpam ? [{ key: "spam", label: t("markAsJunk"), icon: <ShieldOff className="size-4" />, onSelect: pick(handleSpam) }] : []),
    ...(canNotJunk ? [{ key: "notJunk", label: tr("notJunk"), icon: <ShieldCheck className="size-4" />, onSelect: pick(handleNotJunk) }] : []),
    ...(!demo
      ? [{ key: "mbox", label: tx("exportSelected"), icon: <FileArchive className="size-4" />, onSelect: pick(() => {
          handleExportMbox();
          // Export keeps the selection; a row selected only for the key is let go.
          releaseImplicitSelection();
        }, true) }]
      : []),
    { key: "delete", label: t("delete"), icon: <Trash2 className="size-4" />, onSelect: pick(handleDelete), destructive: true },
  ];

  if (selectedUids.length === 0) return null;

  const actionContent = (
    <>
      {/* Selection count */}
      <span role="status" className="mr-2 truncate text-sm font-medium text-foreground">
        {allMatching
          ? t("selectedAllMatching", { count: matchingCount === null ? "…" : formatNumber(matchingCount) })
          : t("selected", { count: selectedUids.length })}
      </span>

      {isBusy && (
        <Loader2 className="mr-1 size-4 animate-spin text-muted-foreground" />
      )}

      {/* Archive */}
      {canArchive && (
        <ActionTooltip label={tl("archive")}>
          <button type="button" aria-label={tl("archive")} disabled={isBusy} onClick={handleArchive} className={actionClass}>
            <Archive className="size-4" />
          </button>
        </ActionTooltip>
      )}

      {/* Mark read */}
      <ActionTooltip label={t("markAsRead")}>
        <button
          type="button"
          aria-label={t("markAsRead")}
          disabled={isBusy}
          onClick={handleMarkRead}
          className={cn(
            actionClass,
          )}
        >
          <MailOpen className="size-4" />
        </button>
      </ActionTooltip>

      {/* Mark unread */}
      <ActionTooltip label={t("markAsUnread")}>
        <button
          type="button"
          aria-label={t("markAsUnread")}
          disabled={isBusy}
          onClick={handleMarkUnread}
          className={cn(
            actionClass,
          )}
        >
          <Mail className="size-4" />
        </button>
      </ActionTooltip>

      {/* Star */}
      <ActionTooltip label={t("star")}>
        <button
          type="button"
          aria-label={t("star")}
          disabled={isBusy}
          onClick={handleStar}
          className={cn(
            actionClass,
          )}
        >
          <Star className="size-4" />
        </button>
      </ActionTooltip>

      {/* Delete */}
      <ActionTooltip label={t("delete")}>
        <button
          type="button"
          aria-label={t("delete")}
          disabled={isBusy}
          onClick={handleDelete}
          className={cn(
            actionClass,
            "hover:text-destructive",
          )}
        >
          <Trash2 className="size-4" />
        </button>
      </ActionTooltip>

      {/* Spam */}
      {canSpam && (
        <ActionTooltip label={t("markAsJunk")}>
          <button type="button" aria-label={t("markAsJunk")} disabled={isBusy} onClick={handleSpam} className={actionClass}>
            <ShieldOff className="size-4" />
          </button>
        </ActionTooltip>
      )}

      {/* Not junk (selected mail in a spam folder, back to its inbox) */}
      {canNotJunk && (
        <ActionTooltip label={tr("notJunkHint")}>
          <button type="button" aria-label={tr("notJunk")} disabled={isBusy} onClick={handleNotJunk} className={actionClass}>
            <ShieldCheck className="size-4" />
          </button>
        </ActionTooltip>
      )}

      {/* Move to folder */}
      <div className="relative" ref={moveMenuRef}>
        <ActionTooltip label={t("moveToFolder")}>
        <button
          type="button"
          aria-label={t("moveToFolder")}
          disabled={isBusy}
          onClick={() => setMoveMenuOpen((prev) => !prev)}
          className={cn(
            actionClass,
            moveMenuOpen && "bg-accent text-foreground",
          )}
        >
          <FolderInput className="size-4" />
        </button>
        </ActionTooltip>

        <AnimatePresence>
          {moveMenuOpen && (
          <AnimatedDiv
            variants={menuVariants}
            initial="initial"
            animate="animate"
            exit="exit"
            className={cn("absolute left-0 z-50 w-56 rounded-md border border-border bg-popover py-1 shadow-md", fitClass(moveFit))}
            style={moveFit?.style}
          >
            {folders
              .filter((f) => f.name !== activeFolder)
              .map((f) => (
                <button
                  key={f.name}
                  type="button"
                  data-menu-item
                  onClick={() => handleMoveTo(f.name)}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm transition-colors hover:bg-accent active:bg-accent/70"
                >
                  {formatFolderName(f.name)}
                </button>
              ))}
            {folders.filter((f) => f.name !== activeFolder).length === 0 && (
              <span className="block px-3 py-1.5 text-sm text-muted-foreground">
                {t("noOtherFolders")}
              </span>
            )}
          </AnimatedDiv>
          )}
        </AnimatePresence>
      </div>

      {/* Snooze */}
      {canSnooze && (
        <div className="relative" ref={snoozeMenuRef}>
          <ActionTooltip label={t("snooze")}>
            <button
              type="button"
              aria-label={t("snooze")}
              disabled={isBusy}
              onClick={() => setSnoozeMenuOpen((prev) => !prev)}
              className={cn(
                actionClass,
                snoozeMenuOpen && "bg-accent text-foreground",
              )}
            >
              <AlarmClock className="size-4" />
            </button>
          </ActionTooltip>
          {snoozeMenuOpen && (
            <div className={cn("absolute left-0 z-50 min-w-[220px] rounded-md border border-border bg-popover shadow-md", fitClass(snoozeFit))} style={snoozeFit?.style}>
              <SnoozePicker
                onPick={(at) => {
                  takeImplicitSelection();
                  setSnoozeMenuOpen(false);
                  handleSnooze(at);
                }}
              />
            </div>
          )}
        </div>
      )}

      {/* Mute / unmute (the rows on screen; not over all matching) */}
      {!allMatching && (
      <ActionTooltip label={allMuted ? tm("unmute") : tm("muteConversation")}>
        <button
          type="button"
          aria-label={allMuted ? tm("unmute") : tm("muteConversation")}
          disabled={isBusy}
          onClick={handleMute}
          className={actionClass}
        >
          {allMuted ? <Bell className="size-4" /> : <BellOff className="size-4" />}
        </button>
      </ActionTooltip>
      )}

      {/* Assign (a shared mailbox's rows) */}
      {canAssign && (
        <ActionTooltip label={ts("assignEllipsis")}>
          <button type="button" aria-label={ts("assignEllipsis")} disabled={isBusy} onClick={() => void handleAssign()} className={actionClass}>
            <UserPlus className="size-4" />
          </button>
        </ActionTooltip>
      )}

      {/* Unsnooze */}
      {canUnsnooze && (
        <ActionTooltip label={t("unsnoozeTooltip")}>
          <button
            type="button"
            aria-label={t("unsnooze")}
            disabled={isBusy}
            onClick={handleUnsnooze}
            className={cn(
              actionClass,
            )}
          >
            <AlarmClockOff className="size-4" />
          </button>
        </ActionTooltip>
      )}

      {/* Tag */}
      <div className="relative" ref={tagMenuRef}>
        <ActionTooltip label={t("addTag")}>
        <button
          type="button"
          aria-label={t("addTag")}
          disabled={isBusy}
          onClick={() => setTagMenuOpen((prev) => !prev)}
          className={cn(
            actionClass,
            tagMenuOpen && "bg-accent text-foreground",
          )}
        >
          <Tag className="size-4" />
        </button>
        </ActionTooltip>

        <AnimatePresence>
          {tagMenuOpen && (
          <AnimatedDiv
            variants={menuVariants}
            initial="initial"
            animate="animate"
            exit="exit"
            className={cn("absolute left-0 z-50 w-56 rounded-md border border-border bg-popover py-1 shadow-md", fitClass(tagFit))}
            style={tagFit?.style}
          >
            <TagFilterMenu
              tags={allTags}
              area="mail"
              onPick={handleBulkTag}
              onClose={closeTagMenu}
              closesOnPick
              emptyLabel={t("noTags")}
              trailing={(tag) => (
                // Remove the tag instead
                <button
                  type="button"
                  aria-label={t("removeTagNamed", { name: tag.name })}
                  title={t("removeTagNamed", { name: tag.name })}
                  onClick={() => handleBulkUntag(tag.id)}
                  className="flex size-7 shrink-0 items-center justify-center text-muted-foreground transition-colors hover:bg-accent hover:text-foreground active:bg-accent/70"
                >
                  <Minus className="size-3.5" />
                </button>
              )}
            />
          </AnimatedDiv>
          )}
        </AnimatePresence>
      </div>

      {/* Export as mbox */}
      {demo ? (
        <DemoLocked reason="lockedJobs" note="popover" align="start">
          {(locked) => (
            <button type="button" aria-label={tx("exportSelected")} className={cn(actionClass, LOCKED_CLASS)} {...locked}>
              <FileArchive className="size-4" />
            </button>
          )}
        </DemoLocked>
      ) : (
        <ActionTooltip label={tx("exportSelected")}>
          <button type="button" aria-label={tx("exportSelected")} disabled={isBusy} onClick={handleExportMbox} className={actionClass}>
            <FileArchive className="size-4" />
          </button>
        </ActionTooltip>
      )}

      {/* More actions (Gmail's .): everything above as a list, from the keyboard too */}
      <ActionTooltip label={t("moreActions")}>
        <button
          ref={moreButtonRef}
          type="button"
          aria-label={t("moreActions")}
          aria-haspopup="menu"
          aria-expanded={moreAt !== null}
          disabled={isBusy}
          onClick={() => {
            const button = moreButtonRef.current;
            const r = button?.getBoundingClientRect();
            setMoreAt((open) => (open ? null : r ? { x: r.left, y: r.bottom + 4, from: button } : { x: 8, y: 48, from: null }));
          }}
          className={cn(actionClass, moreAt && "bg-accent text-foreground")}
        >
          <MoreHorizontal className="size-4" />
        </button>
      </ActionTooltip>
      {moreAt && (
        <PointMenu
          at={moreAt}
          items={moreItems}
          label={t("moreActions")}
          onClose={closeMore}
          returnFocus={moreAt.from}
          testId="bulk-more-menu"
        />
      )}

      {/* Spacer */}
      <div className="flex-1" />

      {/* Clear selection */}
      <ActionTooltip label={t("clearSelection")}>
        <button
          type="button"
          aria-label={t("clearSelection")}
          onClick={clearBulkSelection}
          className={actionClass}
        >
          <X className="size-4" />
        </button>
      </ActionTooltip>
    </>
  );

  return (
    <ActionTooltipProvider>
      <AnimatedDiv
        data-testid="bulk-action-bar-transition"
        variants={fade}
        initial="initial"
        animate="animate"
        className="flex h-6 min-w-0 flex-1 items-center gap-1"
      >
        {actionContent}
      </AnimatedDiv>
    </ActionTooltipProvider>
  );
}
