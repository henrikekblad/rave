"use client";

import { useRef, type KeyboardEvent } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button } from "@/components/ui/button";
import { formatCalendarDate, formatDateRange, formatWeekday } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { Slot } from "@/types/booking";

interface Props {
  /** The week's days, in order, with their slots. */
  week: { day: string; date: Date; slots: Slot[] }[];
  /** The day whose times are shown. */
  shown: string | null;
  zone: string;
  /** Go to the week before / after; null where there is none. */
  earlier: (() => void) | null;
  later: (() => void) | null;
  onPick: (day: string) => void;
}

/**
 * A booking page's week (#343): the arrows with the week they show, the time
 * zone, and a strip of the seven days where those with free times are marked
 * and can be picked (Tab and Enter, or the arrow keys along the strip).
 */
export function BookingDayPicker({ week, shown, zone, earlier, later, onPick }: Props) {
  const t = useTranslations("booking.public");
  const strip = useRef<HTMLDivElement>(null);
  const label = week.length > 0 ? formatDateRange(week[0].date, week[week.length - 1].date, "dayMonthLong") : "";

  // Left and right move between the days that can be picked.
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    const buttons = Array.from(strip.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? []);
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    const next = buttons[at + (e.key === "ArrowRight" ? 1 : -1)];
    if (!next) return;
    e.preventDefault();
    next.focus();
  };

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-2">
        <Button variant="ghost" size="sm" disabled={!earlier} onClick={() => earlier?.()} aria-label={t("earlier")}>
          <ChevronLeft className="size-4" />
        </Button>
        <div className="min-w-0 text-center">
          <p className="text-sm font-medium" aria-live="polite" data-testid="booking-week">
            {label}
          </p>
          <p className="text-xs text-muted-foreground" data-testid="booking-zone">
            {t("zoneNote", { zone })}
          </p>
        </div>
        <Button variant="ghost" size="sm" disabled={!later} onClick={() => later?.()} aria-label={t("later")}>
          <ChevronRight className="size-4" />
        </Button>
      </div>
      <div ref={strip} role="group" aria-label={t("chooseDay")} className="grid grid-cols-7 gap-1" onKeyDown={onKeyDown} data-testid="booking-week-days">
        {week.map((d) => {
          const free = d.slots.filter((s) => s.left > 0).length;
          const has = d.slots.length > 0;
          const selected = d.day === shown;
          return (
            <button
              key={d.day}
              type="button"
              disabled={!has}
              aria-pressed={selected}
              aria-label={`${formatCalendarDate(d.date, "weekdayDayMonthLong")}: ${has ? t("freeTimes", { count: free }) : t("noTimes")}`}
              onClick={() => onPick(d.day)}
              data-testid="booking-day"
              data-day={d.day}
              className={cn(
                "flex min-h-14 min-w-0 flex-col items-center justify-center gap-0.5 rounded-md border text-sm tabular-nums focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                has ? "border-border font-medium hover:bg-accent" : "cursor-not-allowed border-transparent text-muted-foreground/60",
                selected && "border-primary bg-primary text-primary-foreground hover:bg-primary",
              )}
            >
              <span className={cn("text-[11px] font-normal", !selected && "text-muted-foreground")}>{formatWeekday(d.date.getDay(), "short")}</span>
              <span className="text-base leading-none">{d.date.getDate()}</span>
              <span aria-hidden className={cn("size-1 rounded-full", has && free > 0 ? (selected ? "bg-primary-foreground" : "bg-primary") : "bg-transparent")} />
            </button>
          );
        })}
      </div>
    </div>
  );
}
