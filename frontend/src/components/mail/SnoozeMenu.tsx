"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlarmClock, CalendarClock } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { ActionTooltip } from "./ActionTooltip";
import { useSnooze, useUnsnooze } from "@/hooks/useSnooze";
import {
  formatSnoozeTime,
  fromLocalInputValue,
  snoozeOptions,
  toLocalInputValue,
  tomorrowMorning,
} from "@/lib/snooze";
import { cn } from "@/lib/utils";
import { DateTimeField } from "@/components/calendar/DateTimeField";
import { translate, useTranslations } from "@/lib/i18n";
import { rememberUndo } from "@/lib/shortcuts/handlers";
import { shortcutHint, useShortcutBindings } from "@/lib/shortcuts/useShortcutBindings";

/** The quick picks and a custom date and time. */
export function SnoozePicker({ onPick }: { onPick: (at: Date) => void }) {
  const t = useTranslations("snooze");
  // Computed when the picker opens, so "Later today" is from now.
  const [now] = useState(() => new Date());
  const options = useMemo(() => snoozeOptions(now), [now]);
  const [custom, setCustom] = useState(false);
  const [value, setValue] = useState(() => toLocalInputValue(tomorrowMorning(now)));
  const picked = fromLocalInputValue(value);
  const valid = !!picked && picked > now;

  return (
    <div className="py-1" role="menu" aria-label={t("snoozeUntil")}>
      <div className="px-3 pb-1 pt-0.5 text-xs font-medium text-muted-foreground">{t("snoozeUntilEllipsis")}</div>
      {options.map((o) => (
        <button
          key={o.id}
          type="button"
          role="menuitem"
          onClick={() => onPick(o.at)}
          className="flex w-full items-center justify-between gap-6 px-3 py-1.5 text-left text-sm transition-colors hover:bg-accent active:bg-accent/70"
        >
          <span>{o.label}</span>
          <span className="text-xs text-muted-foreground">{formatSnoozeTime(o.at, now)}</span>
        </button>
      ))}
      <div className="my-1 border-t border-border" />
      {custom ? (
        <form
          className="flex flex-col gap-2 px-3 py-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            if (picked && picked.getTime() > Date.now()) onPick(picked);
          }}
        >
          <DateTimeField
            ariaLabel={t("snoozeUntilDateTime")}
            value={value}
            onChange={setValue}
            autoFocus
          />
          <Button type="submit" size="sm" disabled={!valid}>
            {t("snooze")}
          </Button>
        </form>
      ) : (
        <button
          type="button"
          role="menuitem"
          onClick={() => setCustom(true)}
          className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm transition-colors hover:bg-accent active:bg-accent/70"
        >
          <CalendarClock className="size-3.5" />
          {t("pickDateTime")}
        </button>
      )}
    </div>
  );
}

/** A Snooze button that opens the picker below it. */
export function SnoozeMenu({
  open,
  onOpenChange,
  onPick,
  disabled,
  label: labelProp,
  showLabel = "xl",
  withTooltip = true,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onPick: (at: Date) => void;
  disabled?: boolean;
  label?: string;
  /** When the button shows its text: from the xl breakpoint, or always. */
  showLabel?: "xl" | "always";
  /** Inside an ActionTooltipProvider (the reading pane's action bar). */
  withTooltip?: boolean;
}) {
  const t = useTranslations("snooze");
  const label = labelProp ?? t("snooze");
  const snoozeKey = shortcutHint(useShortcutBindings(), "snooze");
  const ref = useRef<HTMLDivElement>(null);
  const button = (
    <Button
      aria-label={label}
      aria-expanded={open}
      variant="ghost"
      size="sm"
      className="shrink-0 gap-1.5"
      disabled={disabled}
      onClick={() => onOpenChange(!open)}
    >
      <AlarmClock className="size-4" />
      <span className={cn(showLabel === "xl" && "hidden xl:inline")}>{label}</span>
    </Button>
  );

  useEffect(() => {
    if (!open) return;
    function onDown(e: MouseEvent) {
      if (ref.current && !ref.current.contains(e.target as Node)) onOpenChange(false);
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.stopPropagation();
        onOpenChange(false);
      }
    }
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open, onOpenChange]);

  return (
    <div ref={ref} className="relative">
      {withTooltip ? <ActionTooltip label={snoozeKey ? t("withShortcut", { label, key: snoozeKey }) : label}>{button}</ActionTooltip> : button}
      {open && !disabled ? (
        <div className="absolute left-0 top-full z-50 mt-1 min-w-[220px] rounded-md border border-border bg-popover shadow-md">
          <SnoozePicker
            onPick={(at) => {
              onOpenChange(false);
              onPick(at);
            }}
          />
        </div>
      ) : null}
    </div>
  );
}

/**
 * Snooze with a toast that says until when and offers Undo (which moves the
 * conversation straight back).
 */
export function useSnoozeWithUndo(): (folder: string, uids: number[], until: Date, onDone?: () => void) => void {
  const snooze = useSnooze();
  const unsnooze = useUnsnooze();
  return useCallback(
    (folder, uids, until, onDone) => {
      void snooze.mutateAsync({ folder, uids, until }).then(
        (res) => {
          onDone?.();
          const t = translate("snooze");
          const undo = () =>
            unsnooze.mutate(
              { messageIds: res.message_ids },
              { onError: (e) => toast.error(translate("snooze")("undoFailed", { error: e.message })) },
            );
          if (res.message_ids.length) rememberUndo(undo);
          toast(t("snoozedUntil", { time: formatSnoozeTime(until) }), {
            duration: 5000,
            action: res.message_ids.length ? { label: translate("common")("undo"), onClick: undo } : undefined,
          });
        },
        (e: Error) => toast.error(translate("snooze")("snoozeFailed", { error: e.message })),
      );
    },
    // The mutation objects change every render; their mutate functions do not.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [snooze.mutateAsync, unsnooze.mutate],
  );
}

/** Unsnooze conversations of the Snoozed folder now. */
export function useUnsnoozeNow(): (uids: number[]) => void {
  const unsnooze = useUnsnooze();
  return useCallback(
    (uids) => {
      unsnooze.mutate(
        { uids },
        {
          onSuccess: (res) => toast(res.moved ? translate("snooze")("unsnoozed") : translate("snooze")("nothingToUnsnooze")),
          onError: (e) => toast.error(translate("snooze")("unsnoozeFailed", { error: e.message })),
        },
      );
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [unsnooze.mutate],
  );
}
