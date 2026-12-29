"use client";

import { capitalizeFirst, formatCalendarDate, formatWeekday } from "@/lib/i18n/format";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { formatDateISO, formatMonthYear, getMonthGrid, isoWeek } from "./calendarUtils";

type MiniMonthProps = {
  /** Any day of the month shown. */
  month: Date;
  weekStartsOn: number;
  showWeekNumbers: boolean;
  /** The days the calendar shows beside it (YYYY-MM-DD, both included): marked. */
  range: { start: string; end: string };
  /** Days with an event (YYYY-MM-DD): bold. */
  busyDays: ReadonlySet<string>;
  onPickDay: (day: Date) => void;
  /** A week number: shows that week (its first day). */
  onPickWeek: (firstDay: Date) => void;
};

/**
 * One month of the calendar's side panel: as many weeks as the month has,
 * the period the calendar shows marked, today circled, days with events bold.
 */
export function MiniMonth({ month, weekStartsOn, showWeekNumbers, range, busyDays, onPickDay, onPickWeek }: MiniMonthProps) {
  const t = useTranslations("calendar");
  const year = month.getFullYear();
  const m = month.getMonth();
  const grid = getMonthGrid(year, m, weekStartsOn);
  // The grid always has six weeks; a mini month shows only the ones with its own days.
  const weeks: Date[][] = [];
  for (let i = 0; i < grid.length; i += 7) {
    const week = grid.slice(i, i + 7);
    if (week.some((d) => d.getMonth() === m)) weeks.push(week);
  }
  const today = formatDateISO(new Date());
  const title = formatMonthYear(month);

  return (
    <section aria-label={title} data-testid="mini-month">
      <h3 className="px-1 pb-1 text-sm font-semibold text-foreground">{title}</h3>
      <table className="w-full table-fixed border-collapse text-center text-xs">
        <thead>
          <tr className="text-muted-foreground">
            {showWeekNumbers && <th className="w-6" aria-hidden />}
            {Array.from({ length: 7 }, (_, i) => (
              <th key={i} scope="col" className="pb-0.5 font-normal" title={capitalizeFirst(formatWeekday(i + weekStartsOn, "long"))}>
                {capitalizeFirst(formatWeekday(i + weekStartsOn, "narrow"))}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {weeks.map((week) => {
            const week0 = week[0];
            return (
              <tr key={formatDateISO(week0)}>
                {showWeekNumbers && (
                  <td>
                    <button
                      type="button"
                      onClick={() => onPickWeek(week0)}
                      title={t("sidePanel.showWeek", { week: isoWeek(week0) })}
                      aria-label={t("sidePanel.showWeek", { week: isoWeek(week0) })}
                      className="size-6 rounded text-[10px] text-muted-foreground hover:bg-accent hover:text-foreground"
                    >
                      {isoWeek(week0)}
                    </button>
                  </td>
                )}
                {week.map((day) => {
                  const iso = formatDateISO(day);
                  const own = day.getMonth() === m;
                  const shown = iso >= range.start && iso <= range.end;
                  const isToday = iso === today;
                  return (
                    <td key={iso} className={cn("p-0", shown && own && "bg-primary/15")} data-shown={shown && own ? "" : undefined}>
                      {own ? (
                        <button
                          type="button"
                          onClick={() => onPickDay(day)}
                          aria-label={capitalizeFirst(formatCalendarDate(day, "full"))}
                          aria-current={isToday ? "date" : undefined}
                          className={cn(
                            "mx-auto flex size-6 items-center justify-center rounded-full transition-colors hover:bg-accent",
                            busyDays.has(iso) ? "font-bold text-foreground" : "text-muted-foreground",
                            isToday && "bg-primary font-bold text-primary-foreground hover:bg-primary/90",
                          )}
                        >
                          {day.getDate()}
                        </button>
                      ) : (
                        <span aria-hidden className="block size-6" />
                      )}
                    </td>
                  );
                })}
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}
