import { describe, expect, it } from "vitest";
import { columnPagerOffset, neighbourColumn, RUBBER_BAND, RUBBER_BAND_MAX } from "../boardUtils";
import type { BoardColumn } from "@/types/task";

const W = 400;

describe("columnPagerOffset", () => {
  it("follows the finger where there is a column that way", () => {
    expect(columnPagerOffset(-150, W, true, true)).toBe(-150);
    expect(columnPagerOffset(150, W, true, true)).toBe(150);
    expect(columnPagerOffset(150, W, true, false)).toBe(150);
    expect(columnPagerOffset(-150, W, false, true)).toBe(-150);
    expect(columnPagerOffset(0, W, false, false)).toBe(0);
  });

  it("holds back past the first and last column, more the further the finger goes, never a whole column", () => {
    const right = (dx: number) => columnPagerOffset(dx, W, false, true);
    const left = (dx: number) => columnPagerOffset(dx, W, true, false);
    // At first about RUBBER_BAND of the finger's travel.
    expect(right(2)).toBeCloseTo(2 * RUBBER_BAND, 1);
    expect(right(100)).toBeGreaterThan(0);
    expect(right(100)).toBeLessThan(100 * RUBBER_BAND);
    expect(right(200)).toBeGreaterThan(right(100));
    expect(right(200) - right(100)).toBeLessThan(right(100));
    expect(right(10_000)).toBeLessThan(W * RUBBER_BAND_MAX);
    expect(left(-100)).toBeCloseTo(-right(100));
  });

  it("does not move without a width", () => {
    expect(columnPagerOffset(80, 0, false, false)).toBe(0);
  });
});

describe("neighbourColumn", () => {
  const cols = [{ id: "a" }, { id: "b" }, { id: "c" }] as BoardColumn[];
  it("is the column before or after, none past the board's ends (no wrap)", () => {
    expect(neighbourColumn(cols, "b", 1)?.id).toBe("c");
    expect(neighbourColumn(cols, "b", -1)?.id).toBe("a");
    expect(neighbourColumn(cols, "c", 1)).toBeNull();
    expect(neighbourColumn(cols, "a", -1)).toBeNull();
    expect(neighbourColumn(cols, "x", 1)).toBeNull();
  });
});
