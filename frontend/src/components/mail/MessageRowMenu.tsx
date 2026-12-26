"use client";

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  AlarmClock,
  AlarmClockOff,
  Archive,
  Check,
  CheckSquare,
  ChevronLeft,
  FolderInput,
  Forward,
  LayoutList,
  Mail,
  MailOpen,
  Reply,
  ReplyAll,
  ShieldAlert,
  ShieldCheck,
  Star,
  StarOff,
  Tag,
  Trash2,
  UserPlus,
} from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { Sheet } from "@/components/ui/Sheet";
import { confirmDialog } from "@/components/shared/ConfirmDialog";
import { useMenuKeyboard } from "@/hooks/useMenuKeyboard";
import { conversationUids, useSwipeActions } from "@/hooks/useSwipeActions";
import { useFolders } from "@/hooks/useFolders";
import { ensureMessage } from "@/hooks/useMessages";
import { ensureReplyDraft } from "@/hooks/useCompose";
import { useReplyActions } from "@/hooks/useReplyActions";
import { extractHeader } from "@/lib/email-utils";
import { useAddTagToMessage, useMessageTags, useRemoveTagFromMessage, useTags } from "@/hooks/useTags";
import type { MenuPoint } from "@/hooks/useRowMenuTrigger";
import { deletesForever, rowMenuActions, type RowMenuAction } from "@/lib/rowMenu";
import { useTranslations } from "@/lib/i18n";
import { tagsForArea } from "@/lib/tagScope";
import { cn } from "@/lib/utils";
import type { MessageHeader, ThreadMessage } from "@/types/message";
import { formatFolderName, isDraftsFolder } from "./FolderTree";
import { SnoozePicker, useSnoozeWithUndo, useUnsnoozeNow } from "./SnoozeMenu";
import { TAB_ICONS } from "./InboxTabs";
import { useMoveToTab, useShownTabs } from "@/hooks/useInboxTabs";
import { listTab, type InboxTab } from "@/lib/inboxTabs";
import { useUiStore } from "@/stores/useUiStore";
import { openAssignPicker } from "./SharedConversation";

/** What the menu is open on, and where. */
export interface RowMenuTarget {
  /** The row (a line of a conversation as a one-message row, see `threadMessageAsRow`). */
  message: MessageHeader;
  /** A line of an expanded conversation: acts on that message only, no Select. */
  single: boolean;
  /** Where it was asked for (a pointer, or the row from the keyboard); not used in the sheet. */
  at: MenuPoint;
  /** Focus goes back here when the menu closes. */
  returnFocus: HTMLElement | null;
}

/**
 * A line of an expanded conversation as a row of its own message alone (a
 * thread count of 1), so the actions take that message and not the
 * conversation.
 */
export function threadMessageAsRow(m: ThreadMessage): MessageHeader {
  const unread = !m.flags.split(/[ ,]+/).includes("\\Seen");
  return {
    uid: m.uid,
    folder_id: m.folder_id,
    folder_name: m.folder_name,
    subject: m.subject,
    from_address: m.from_address,
    from_name: m.from_name,
    to_addresses: m.to_addresses,
    date: m.date,
    flags: m.flags,
    size: m.size,
    has_attachments: m.has_attachments,
    snippet: m.snippet,
    reaction: null,
    tags: [],
    thread_count: 1,
    unread_count: unread ? 1 : 0,
    fetched_from: null,
  };
}

type Panel = "main" | "move" | "tags" | "snooze" | "inboxTab";

const POPOVER_ITEM =
  "flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm transition-colors hover:bg-accent focus-visible:bg-accent focus-visible:outline-none active:bg-accent/70";
const SHEET_ITEM =
  "flex min-h-12 w-full items-center gap-3 px-4 text-left text-sm transition-colors hover:bg-accent focus-visible:bg-accent focus-visible:outline-none active:bg-accent/70";

/**
 * The action menu of a message row: Reply, Reply all, Forward, Archive,
 * Delete, Move to…, Tags…, Snooze…, read/unread, star, spam and Select, only
 * those that work on the row's message where it is (see rowMenuActions).
 * Reply, Reply all and Forward take the row's message (the newest of a
 * conversation here), loaded first when it was not opened. A conversation's row acts
 * on the conversation as its swipes do (archive, delete, spam, read and move
 * take its messages in the folder; star and tags the row's own message); a
 * line of an expanded conversation on that message alone. On a phone it is a
 * sheet from the bottom, elsewhere a menu at the pointer (arrow keys move,
 * Escape closes, focus goes back to the row). Move to, Tags and Snooze open
 * in the same place, with a way back.
 */
export function MessageRowMenu({
  target,
  sheet,
  onClose,
  onSelect,
}: {
  target: RowMenuTarget;
  /** A phone: a sheet from the bottom instead of a menu at the pointer. */
  sheet: boolean;
  onClose: () => void;
  /** Select: selection mode with this row selected. */
  onSelect: (message: MessageHeader) => void;
}) {
  const t = useTranslations("rowMenu");
  const tm = useTranslations("moveTo");
  const tg = useTranslations("tags");
  const ti = useTranslations("inboxTabs");
  const tc = useTranslations("common");
  const tsm = useTranslations("sharedMail");
  const { message, single } = target;
  const folder = message.folder_name;
  const [panel, setPanel] = useState<Panel>("main");

  const { foldersOf, run, moveTo, notSpam } = useSwipeActions();
  // The row's own mailbox's Archive, Trash and Junk (in a list over several folders the open one may be another's).
  const folders = foldersOf(folder);
  const { data: foldersData } = useFolders();
  const allFolders = useMemo(() => foldersData?.folders ?? [], [foldersData]);
  const sharedFolder = allFolders.find((f) => f.name === folder)?.shared;
  const readOnly = sharedFolder?.rights === "read";
  const snoozeWithUndo = useSnoozeWithUndo();
  const unsnoozeNow = useUnsnoozeNow();
  const queryClient = useQueryClient();
  const { reply, forward } = useReplyActions();
  // The tabs of the list the row is in (split inbox), and the one shown.
  const listTabs = useShownTabs();
  const inTabList = useUiStore((s) => s.activeFolder === folder && !s.searchActive && s.activeTagId === null);
  const tabs = inTabList ? listTabs : [];
  const currentTab = useUiStore((s) => listTab(s.inboxTabs, s.activeFolder, s.tabFolders, s.activeTab));
  const moveToTab = useMoveToTab();

  const unread = message.unread_count > 0;
  const flagged = message.flags.split(/[ ,]+/).includes("\\Flagged");
  const actions = rowMenuActions({ folder, unread, flagged, folders, readOnly, single, drafts: isDraftsFolder(folder), tabs: tabs.length > 0, shared: !!sharedFolder });

  const ref = useRef<HTMLDivElement>(null);
  const close = useCallback(() => {
    onClose();
    if (!sheet) target.returnFocus?.focus?.({ preventScroll: true });
  }, [onClose, sheet, target.returnFocus]);

  // Reply, Reply all, Forward: the message's details (and a reply draft saved for it), then the composer.
  const compose = async (action: "reply" | "replyAll" | "forward") => {
    try {
      const data = await ensureMessage(queryClient, folder, message.uid);
      if (action === "forward") {
        forward(data);
        return;
      }
      const messageId = extractHeader(data.raw_headers, "Message-ID");
      const existing = messageId ? await ensureReplyDraft(queryClient, messageId) : null;
      await reply(data, { all: action === "replyAll", existing });
    } catch (e) {
      toast.error(t("openFailed", { error: e instanceof Error ? e.message : String(e) }));
    }
  };

  // Move to tab: a conversation's row takes its messages in the folder, as
  // its other actions do; a line of an expanded conversation just its own.
  const moveRowToTab = async (tab: InboxTab) => {
    let uids = [message.uid];
    if (!single && message.thread_count > 1) {
      try {
        uids = conversationUids(message, await ensureMessage(queryClient, folder, message.uid));
      } catch {
        // Not loadable: the row's own message.
      }
    }
    moveToTab({ folder, uids, tab });
  };

  const perform = (action: RowMenuAction) => {
    switch (action) {
      case "move":
      case "tag":
      case "snooze":
      case "inboxTab":
        setPanel(action === "tag" ? "tags" : action);
        return;
    }
    close();
    switch (action) {
      case "reply":
      case "replyAll":
      case "forward":
        void compose(action);
        return;
      case "archive":
      case "spam":
      case "star":
      case "unstar":
      case "read":
      case "unread":
        void run(action === "unstar" ? "star" : action === "unread" ? "read" : action, message);
        return;
      case "delete":
        if (!deletesForever(folder, folders)) {
          void run("delete", message);
          return;
        }
        void confirmDialog({ message: t("confirmDeleteForever"), confirmLabel: tc("delete"), destructive: true }).then((ok) => {
          if (ok) void run("delete", message);
        });
        return;
      case "notSpam":
        void notSpam(message);
        return;
      case "unsnooze":
        unsnoozeNow([message.uid]);
        return;
      case "select":
        onSelect(message);
        return;
      case "assign":
        openAssignPicker(folder, [message.uid], true);
        return;
    }
  };

  const look: Record<RowMenuAction, { label: string; icon: ReactNode; destructive?: boolean }> = {
    reply: { label: t("reply"), icon: <Reply className="size-4" /> },
    replyAll: { label: t("replyAll"), icon: <ReplyAll className="size-4" /> },
    forward: { label: t("forward"), icon: <Forward className="size-4" /> },
    archive: { label: t("archive"), icon: <Archive className="size-4" /> },
    delete: deletesForever(folder, folders)
      ? { label: t("deleteForever"), icon: <Trash2 className="size-4" />, destructive: true }
      : { label: t("delete"), icon: <Trash2 className="size-4" /> },
    move: { label: t("move"), icon: <FolderInput className="size-4" /> },
    inboxTab: { label: ti("moveToTab"), icon: <LayoutList className="size-4" /> },
    tag: { label: t("tags"), icon: <Tag className="size-4" /> },
    assign: { label: tsm("assignEllipsis"), icon: <UserPlus className="size-4" /> },
    snooze: { label: t("snooze"), icon: <AlarmClock className="size-4" /> },
    unsnooze: { label: t("unsnooze"), icon: <AlarmClockOff className="size-4" /> },
    read: { label: t("markRead"), icon: <MailOpen className="size-4" /> },
    unread: { label: t("markUnread"), icon: <Mail className="size-4" /> },
    star: { label: t("star"), icon: <Star className="size-4" /> },
    unstar: { label: t("unstar"), icon: <StarOff className="size-4" /> },
    spam: { label: t("spam"), icon: <ShieldAlert className="size-4" /> },
    notSpam: { label: t("notSpam"), icon: <ShieldCheck className="size-4" /> },
    select: { label: t("select"), icon: <CheckSquare className="size-4" /> },
  };

  // Where it can move to: not its own folder, nor folders that hold no mail or may only be read.
  const moveTargets = allFolders.filter(
    (f) =>
      f.name !== folder &&
      !f.attributes.some((a) => a.toLowerCase() === "\\noselect") &&
      f.shared?.rights !== "read",
  );

  const { data: tagsData } = useTags();
  const { data: messageTags } = useMessageTags(panel === "tags" ? folder : null, panel === "tags" ? message.uid : null);
  const applied = new Set((messageTags?.tags ?? message.tags).map((tag) => tag.id));
  // Mail's tags (and new ones, and the message's own); the l key's list finds the rest.
  const allTags = tagsForArea(tagsData?.tags ?? [], "mail", applied);
  const addTag = useAddTagToMessage();
  const removeTag = useRemoveTagFromMessage();
  const toggleTag = (tagId: string) => {
    const vars = { tagId, messageUid: message.uid, messageFolder: folder };
    if (applied.has(tagId)) removeTag.mutate(vars);
    else addTag.mutate(vars);
  };

  const item = sheet ? SHEET_ITEM : POPOVER_ITEM;
  const subject = message.subject || t("noSubject");
  const menuLabel = t("label", { subject });

  // A sub-panel's first item takes the focus, as the menu's did.
  useEffect(() => {
    if (panel === "main") return;
    const raf = requestAnimationFrame(() =>
      ref.current?.querySelector<HTMLElement>("[data-menu-item], [role=menuitem], button")?.focus(),
    );
    return () => cancelAnimationFrame(raf);
  }, [panel]);

  const back = (
    <button type="button" data-menu-item onClick={() => setPanel("main")} className={cn(item, "text-muted-foreground")}>
      <ChevronLeft className="size-4" />
      {tc("back")}
    </button>
  );

  const body =
    panel === "main" ? (
      <div role="menu" aria-label={menuLabel} data-state="open" data-testid="row-menu-items">
        {actions.map((a) => (
          <button
            key={a}
            type="button"
            role="menuitem"
            aria-haspopup={a === "move" || a === "tag" || a === "snooze" || a === "inboxTab" ? "menu" : undefined}
            data-menu-item
            data-testid={`row-menu-${a}`}
            onClick={() => perform(a)}
            className={cn(item, look[a].destructive && "text-destructive")}
          >
            {look[a].icon}
            <span className="min-w-0 flex-1 truncate">{look[a].label}</span>
          </button>
        ))}
      </div>
    ) : panel === "move" ? (
      <div role="menu" aria-label={t("move")} data-state="open">
        {back}
        <div className="my-1 border-t border-border" />
        {moveTargets.length === 0 ? (
          <div className="px-3 py-2 text-sm text-muted-foreground">{tm("noOtherFolders")}</div>
        ) : (
          moveTargets.map((f) => (
            <button
              key={f.name}
              type="button"
              role="menuitem"
              data-menu-item
              onClick={() => {
                close();
                void moveTo(message, f.name);
              }}
              className={item}
            >
              <span className="min-w-0 flex-1 truncate">{formatFolderName(f.name)}</span>
            </button>
          ))
        )}
      </div>
    ) : panel === "inboxTab" ? (
      <div role="menu" aria-label={ti("moveToTab")} data-state="open">
        {back}
        <div className="my-1 border-t border-border" />
        {tabs.map((tab) => {
          const Icon = TAB_ICONS[tab];
          return (
            <button
              key={tab}
              type="button"
              role="menuitemradio"
              aria-checked={tab === currentTab}
              data-menu-item
              data-testid={`row-menu-tab-${tab}`}
              onClick={() => {
                close();
                if (tab !== currentTab) void moveRowToTab(tab);
              }}
              className={item}
            >
              <Icon className="size-4" />
              <span className="min-w-0 flex-1 truncate">{ti(tab)}</span>
              <Check className={cn("size-4 shrink-0 text-primary", tab !== currentTab && "invisible")} aria-hidden />
            </button>
          );
        })}
      </div>
    ) : panel === "tags" ? (
      <div role="menu" aria-label={t("tags")} data-state="open">
        {back}
        <div className="my-1 border-t border-border" />
        {allTags.length === 0 && <div className="px-3 py-2 text-sm text-muted-foreground">{tg("noTagsYet")}</div>}
        {allTags.map((tag) => (
          <button
            key={tag.id}
            type="button"
            role="menuitemcheckbox"
            aria-checked={applied.has(tag.id)}
            data-menu-item
            onClick={() => toggleTag(tag.id)}
            className={item}
          >
            <span className="size-2.5 shrink-0 rounded-full" style={{ backgroundColor: tag.color }} />
            <span className="min-w-0 flex-1 truncate">{tag.name}</span>
            <Check className={cn("size-4 shrink-0 text-primary", !applied.has(tag.id) && "invisible")} aria-hidden />
          </button>
        ))}
      </div>
    ) : (
      <div>
        {back}
        <SnoozePicker
          onPick={(at) => {
            close();
            // The server snoozes the row's whole conversation in its folder.
            snoozeWithUndo(folder, [message.uid], at);
          }}
        />
      </div>
    );

  if (sheet) {
    return (
      <Sheet title={menuLabel} onClose={onClose} testId="row-menu-sheet">
        <div ref={ref} className="flex min-h-0 flex-col">
          <div className="min-w-0 border-b border-border px-4 pb-3 pt-1">
            <p className="truncate text-sm font-medium">{subject}</p>
            <p className="truncate text-xs text-muted-foreground">{message.from_name || message.from_address}</p>
          </div>
          <div className="py-1">{body}</div>
        </div>
      </Sheet>
    );
  }
  return (
    <RowMenuPopover at={target.at} panel={panel} onClose={onClose} close={close} menuRef={ref}>
      {body}
    </RowMenuPopover>
  );
}

/**
 * The menu at the pointer (wider layouts): kept on screen by its measured
 * size, closed by Escape (focus back to the row), a click elsewhere, or the
 * window losing focus or changing size.
 */
function RowMenuPopover({
  at,
  panel,
  onClose,
  close,
  menuRef,
  children,
}: {
  at: MenuPoint;
  /** What it shows (its size is measured again when this changes). */
  panel: Panel;
  /** Closing without giving the focus back (a click elsewhere took it). */
  onClose: () => void;
  close: () => void;
  menuRef: React.RefObject<HTMLDivElement | null>;
  children: ReactNode;
}) {
  useMenuKeyboard(menuRef, true, close);
  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) onClose();
    };
    const onBlur = () => onClose();
    document.addEventListener("mousedown", onDown);
    window.addEventListener("blur", onBlur);
    window.addEventListener("resize", onBlur);
    return () => {
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("resize", onBlur);
    };
  }, [onClose, menuRef]);

  const [size, setSize] = useState({ width: 220, height: 320 });
  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return;
    const next = { width: Math.ceil(r.width), height: Math.ceil(r.height) };
    if (next.width !== size.width || next.height !== size.height) setSize(next);
  }, [menuRef, panel, size.width, size.height]);

  if (typeof document === "undefined") return null;
  return createPortal(
    <div
      ref={menuRef}
      data-testid="row-menu"
      data-state="open"
      className="fixed z-[80] max-h-[min(70vh,28rem)] min-w-[200px] max-w-[260px] overflow-y-auto rounded-md border border-border bg-popover py-1 text-popover-foreground shadow-md"
      style={{
        left: Math.max(4, Math.min(at.x, window.innerWidth - size.width - 4)),
        top: Math.max(4, Math.min(at.y, window.innerHeight - size.height - 4)),
      }}
    >
      {children}
    </div>,
    document.body,
  );
}
