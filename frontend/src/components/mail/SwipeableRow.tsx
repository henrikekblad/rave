"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { AlarmClock, Archive, Mail, MailOpen, MoreHorizontal, ShieldAlert, Star, StarOff, Trash2 } from "lucide-react";
import { useSwipeGesture } from "@/hooks/useSwipeGesture";
import { removesRow, type SwipeAction } from "@/lib/swipe";
import { cn } from "@/lib/utils";
import { translate } from "@/lib/i18n";

/** How long the row takes to slide out or spring back (ms). */
const SETTLE_MS = 200;

function actionLook(action: SwipeAction, unread: boolean, flagged: boolean) {
  const t = translate("mailList");
  switch (action) {
    case "archive":
      return { label: t("archive"), icon: Archive, color: "bg-emerald-600" };
    case "delete":
      return { label: t("delete"), icon: Trash2, color: "bg-red-600" };
    case "read":
      return unread
        ? { label: t("markAsRead"), icon: MailOpen, color: "bg-sky-600" }
        : { label: t("markAsUnread"), icon: Mail, color: "bg-sky-600" };
    case "star":
      return flagged
        ? { label: t("unstar"), icon: StarOff, color: "bg-amber-500" }
        : { label: t("star"), icon: Star, color: "bg-amber-500" };
    case "spam":
      return { label: t("spam"), icon: ShieldAlert, color: "bg-orange-600" };
    case "snooze":
      return { label: t("snooze"), icon: AlarmClock, color: "bg-violet-600" };
    case "menu":
      return { label: translate("rowMenu")("moreActions"), icon: MoreHorizontal, color: "bg-slate-600" };
    default:
      return null;
  }
}

/**
 * A list row that can be swiped right or left with a finger (any layout,
 * #174; a mouse never moves it). The row follows the
 * finger over a coloured strip with the action's icon and label; past the
 * threshold letting go performs the action, otherwise the row springs back.
 * Actions that take the message away slide the row out first.
 */
export function SwipeableRow({
  right,
  left,
  unread,
  flagged,
  reducedMotion,
  onAction,
  children,
}: {
  /** Effective actions ("none" = that side does not move). */
  right: SwipeAction;
  left: SwipeAction;
  unread: boolean;
  flagged: boolean;
  reducedMotion: boolean;
  /** Resolves when the action has been carried out (or has failed). */
  onAction: (action: SwipeAction) => Promise<unknown> | void;
  children: React.ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // After letting go: where the row rests (slid out, or back at 0).
  const [settled, setSettled] = useState(0);
  // Which side's strip shows; kept while the row springs back.
  const [side, setSide] = useState<"right" | "left" | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const commit = useCallback(
    (s: "right" | "left") => {
      const action = s === "right" ? right : left;
      if (!removesRow(action)) {
        void onAction(action);
        return;
      }
      const width = ref.current?.offsetWidth ?? 400;
      setSettled(s === "right" ? width : -width);
      const run = () => {
        // The list drops the row; if it is still here (the move failed), bring it back.
        void Promise.resolve(onAction(action)).finally(() => {
          setTimeout(() => {
            if (!mounted.current) return;
            setSettled(0);
            setSide(null);
          }, SETTLE_MS);
        });
      };
      if (reducedMotion) run();
      else setTimeout(run, SETTLE_MS);
    },
    [right, left, onAction, reducedMotion],
  );

  const gesture = useSwipeGesture(ref, {
    enabled: right !== "none" || left !== "none",
    canSwipeRight: right !== "none",
    canSwipeLeft: left !== "none",
    onCommit: commit,
  });

  const offset = gesture.dragging ? gesture.dx : settled;
  const currentSide = offset > 0 ? "right" : offset < 0 ? "left" : null;
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- remember the side for the spring back
    if (currentSide) setSide(currentSide);
    else if (reducedMotion) setSide(null);
  }, [currentSide, reducedMotion]);

  const shownSide = currentSide ?? side;
  const look = shownSide ? actionLook(shownSide === "right" ? right : left, unread, flagged) : null;
  const armed = gesture.dragging ? gesture.armed : settled !== 0;
  const Icon = look?.icon;

  return (
    <div ref={ref} className="relative overflow-hidden" style={{ touchAction: "pan-y pinch-zoom" }}>
      {look && Icon && (
        <div
          aria-hidden
          data-testid="swipe-background"
          data-armed={armed ? "true" : "false"}
          className={cn(
            "absolute inset-0 flex items-center gap-2 px-5 text-sm font-medium",
            shownSide === "right" ? "justify-start" : "justify-end",
            armed ? cn(look.color, "text-white") : "bg-muted text-muted-foreground",
            !reducedMotion && "transition-colors duration-150",
          )}
        >
          <Icon className={cn("size-5 shrink-0", !reducedMotion && "transition-transform duration-150", armed && !reducedMotion && "scale-110")} />
          <span>{look.label}</span>
        </div>
      )}
      <div
        className="relative bg-background"
        style={{
          transform: offset ? `translateX(${offset}px)` : undefined,
          transition: gesture.dragging || reducedMotion ? "none" : `transform ${SETTLE_MS}ms ease-out`,
        }}
        onTransitionEnd={(e) => {
          if (e.target === e.currentTarget && offset === 0) setSide(null);
        }}
      >
        {children}
      </div>
    </div>
  );
}
