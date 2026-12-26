import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { atMinutes, gridDrag, minutesInto } from "../eventMove";
import { getEventPosition } from "../calendarUtils";

// Summer time starts 29 March 2026 (02:00 → 03:00) and ends 25 October 2026
// (03:00 → 02:00): the grid measures elapsed minutes from midnight.
const previousTz = process.env.TZ;
beforeAll(() => {
  process.env.TZ = "Europe/Stockholm";
});
afterAll(() => {
  process.env.TZ = previousTz;
});

const local = (y: number, mo: number, d: number, h = 0, mi = 0) => new Date(y, mo - 1, d, h, mi);
const clock = (d: Date) => `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;

describe("dragging on a day the clocks change", () => {
  for (const [name, day, hoursTo10] of [
    ["spring", local(2026, 3, 29), 9],
    ["autumn", local(2026, 10, 25), 11],
  ] as const) {
    it(`${name}: the grid's minutes and the times a drag gives agree`, () => {
      const ten = local(day.getFullYear(), day.getMonth() + 1, day.getDate(), 10);
      expect(minutesInto(day, ten)).toBe(hoursTo10 * 60);
      expect(getEventPosition(ten.toISOString(), local(day.getFullYear(), day.getMonth() + 1, day.getDate(), 11).toISOString(), day).top).toBe(hoursTo10 * 60);
      expect(clock(atMinutes(day, hoursTo10 * 60))).toBe("10:00");
    });

    it(`${name}: picked up and put down where it was, an event does not move`, () => {
      const orig = { start: local(day.getFullYear(), day.getMonth() + 1, day.getDate(), 10), end: local(day.getFullYear(), day.getMonth() + 1, day.getDate(), 11) };
      // Grabbed 15 minutes below its start, the pointer over 10:15.
      const pointer = minutesInto(day, orig.start) + 15;
      const moved = gridDrag("move", orig, day, day, pointer, 15, 15);
      expect(moved.start.getTime()).toBe(orig.start.getTime());
      expect(moved.end.getTime()).toBe(orig.end.getTime());
      // An hour later on the grid is an hour later.
      const later = gridDrag("move", orig, day, day, pointer + 60, 15, 15);
      expect(clock(later.start)).toBe("11:00");
      // The end dragged to 12:00.
      const longer = gridDrag("end", orig, day, day, minutesInto(day, local(day.getFullYear(), day.getMonth() + 1, day.getDate(), 12)), 0, 15);
      expect(clock(longer.end)).toBe("12:00");
    });
  }
});
