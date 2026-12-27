import { describe, expect, it } from "vitest";
import {
  COMMIT_RATIO,
  DIRECTION_LOCK_PX,
  EDGE_GUARD_PX,
  effectiveSwipeAction,
  emptiableKind,
  findSpecialFolder,
  listNeighbour,
  parseReaderSwipeAction,
  swipeSidesFreeOfScrolling,
  parseSwipeAction,
  removesRow,
  swipeEnd,
  swipeMove,
  swipeStart,
  type SwipeFolders,
  type SwipeSides,
} from "../swipe";

const VIEWPORT = 400;
const BOTH: SwipeSides = { width: 400, canSwipeRight: true, canSwipeLeft: true };

/** Start at (x, y) and move through the given points. */
function drag(points: [number, number][], sides = BOTH, start: [number, number] = [200, 300]) {
  let s = swipeStart(start[0], start[1], VIEWPORT);
  for (const [x, y] of points) s = swipeMove(s, x, y, sides);
  return s;
}

describe("swipe gesture: direction lock", () => {
  it("stays undecided for the first few pixels", () => {
    const s = drag([[200 + DIRECTION_LOCK_PX - 1, 300 + 3]]);
    expect(s.phase).toBe("pending");
    expect(s.dx).toBe(0);
  });

  it("leaves a vertical movement to the list (scrolling)", () => {
    const s = drag([[204, 312], [260, 340]]);
    expect(s.phase).toBe("ignored");
    expect(s.dx).toBe(0);
    expect(swipeEnd(s)).toBeNull();
  });

  it("a diagonal that starts mostly vertical never becomes a swipe", () => {
    const s = drag([[207, 311], [380, 320]]);
    expect(s.phase).toBe("ignored");
  });

  it("takes over a horizontal movement and follows the finger", () => {
    const s = drag([[212, 302], [250, 330]]);
    expect(s.phase).toBe("swiping");
    expect(s.dx).toBe(50);
  });

  it("ignores a swipe towards a side without an action", () => {
    const sides = { ...BOTH, canSwipeLeft: false };
    expect(drag([[188, 300]], sides).phase).toBe("ignored");
    // Swiping right first, then back past the start: the row stops at 0.
    const s = drag([[230, 300], [150, 300]], sides);
    expect(s.phase).toBe("swiping");
    expect(s.dx).toBe(0);
  });

  it("leaves touches at the screen edge to the browser's back gesture", () => {
    expect(swipeStart(EDGE_GUARD_PX - 1, 300, VIEWPORT).phase).toBe("ignored");
    expect(swipeStart(VIEWPORT - EDGE_GUARD_PX + 1, 300, VIEWPORT).phase).toBe("ignored");
    expect(swipeStart(EDGE_GUARD_PX + 1, 300, VIEWPORT).phase).toBe("pending");
  });
});

describe("swipe gesture: threshold", () => {
  const threshold = 400 * COMMIT_RATIO;

  it("springs back when let go before the threshold", () => {
    const s = drag([[215, 300], [200 + threshold - 1, 300]]);
    expect(s.armed).toBe(false);
    expect(swipeEnd(s)).toBeNull();
  });

  it("performs the right action past the threshold", () => {
    const s = drag([[215, 300], [200 + threshold + 1, 300]]);
    expect(s.armed).toBe(true);
    expect(swipeEnd(s)).toBe("right");
  });

  it("performs the left action past the threshold", () => {
    const s = drag([[185, 300], [200 - threshold - 1, 300]]);
    expect(swipeEnd(s)).toBe("left");
  });

  it("disarms when the finger comes back before letting go", () => {
    const s = drag([[185, 300], [20, 300], [190, 300]]);
    expect(s.armed).toBe(false);
    expect(swipeEnd(s)).toBeNull();
  });

  it("never moves the row further than its width", () => {
    const s = drag([[215, 300], [900, 300]], { ...BOTH, width: 300 });
    expect(s.dx).toBe(300);
  });

  it("COMMIT_RATIO is about 35-40% of the row", () => {
    expect(COMMIT_RATIO).toBeGreaterThanOrEqual(0.35);
    expect(COMMIT_RATIO).toBeLessThanOrEqual(0.4);
  });
});

describe("swipe actions", () => {
  const folders: SwipeFolders = { archive: "Archive", trash: "Trash", spam: "Spam", snoozed: "Snoozed" };

  it("archive deletes instead when there is no archive folder", () => {
    expect(effectiveSwipeAction("archive", "INBOX", folders)).toBe("archive");
    expect(effectiveSwipeAction("archive", "INBOX", { ...folders, archive: null })).toBe("delete");
  });

  it("does nothing where the action would leave the message in place", () => {
    expect(effectiveSwipeAction("archive", "Archive", folders)).toBe("none");
    expect(effectiveSwipeAction("spam", "Spam", folders)).toBe("none");
    expect(effectiveSwipeAction("spam", "INBOX", { ...folders, spam: null })).toBe("none");
    expect(effectiveSwipeAction("snooze", "Trash", folders)).toBe("none");
  });

  it("keeps the other actions as they are", () => {
    for (const a of ["read", "star", "delete", "none"] as const) {
      expect(effectiveSwipeAction(a, "Trash", folders)).toBe(a);
    }
    expect(effectiveSwipeAction("snooze", "INBOX", folders)).toBe("snooze");
  });

  it("only archive, delete and spam take the row away", () => {
    expect(["archive", "delete", "spam"].every((a) => removesRow(a as never))).toBe(true);
    expect(["read", "star", "snooze", "none"].some((a) => removesRow(a as never))).toBe(false);
  });

  it("falls back to the default for unknown setting values", () => {
    expect(parseSwipeAction("star", "read")).toBe("star");
    expect(parseSwipeAction("explode", "read")).toBe("read");
    expect(parseSwipeAction(undefined, "archive")).toBe("archive");
  });
});

describe("findSpecialFolder", () => {
  it("prefers the plain name the rest of the app uses", () => {
    const list = [{ name: "INBOX" }, { name: "Archive" }, { name: "Old", attributes: ["\\Archive"] }];
    expect(findSpecialFolder(list, "archive")).toBe("Archive");
  });

  it("finds the folder by its special-use attribute", () => {
    expect(findSpecialFolder([{ name: "[Gmail]/Papperskorg", attributes: ["\\HasNoChildren", "\\Trash"] }], "trash")).toBe(
      "[Gmail]/Papperskorg",
    );
  });

  it("finds common names, and null when there is none", () => {
    expect(findSpecialFolder([{ name: "Junk" }], "spam")).toBe("Junk");
    expect(findSpecialFolder([{ name: "INBOX" }, { name: "Sent" }], "archive")).toBeNull();
  });

  it("takes the flagged trash and spam over a leftover plain name, as the server does (issue #55)", () => {
    const gmail = [
      { name: "INBOX" },
      { name: "Trash" },
      { name: "Spam" },
      { name: "[Gmail]/All Mail", attributes: ["\\All"] },
      { name: "[Gmail]/Spam", attributes: ["\\Junk"] },
      { name: "[Gmail]/Trash", attributes: ["\\Trash"] },
    ];
    expect(findSpecialFolder(gmail, "trash")).toBe("[Gmail]/Trash");
    expect(findSpecialFolder(gmail, "spam")).toBe("[Gmail]/Spam");
    // Gmail has no archive folder: All Mail (\\All) is it (issue #287).
    expect(findSpecialFolder(gmail, "archive")).toBe("[Gmail]/All Mail");
    expect(findSpecialFolder([{ name: "INBOX" }, { name: "Deleted Items" }], "trash")).toBe("Deleted Items");
  });
});

describe("reader swipes", () => {
  it("parses settings with a fallback", () => {
    expect(parseReaderSwipeAction("previous", "next")).toBe("previous");
    expect(parseReaderSwipeAction("archive", "back")).toBe("back");
  });

  it("finds the neighbours in list order, null at the ends", () => {
    const list = [1, 2, 3];
    expect(listNeighbour(list, (n) => n === 2, "next")).toBe(3);
    expect(listNeighbour(list, (n) => n === 2, "previous")).toBe(1);
    expect(listNeighbour(list, (n) => n === 3, "next")).toBeNull();
    expect(listNeighbour(list, (n) => n === 1, "previous")).toBeNull();
    expect(listNeighbour(list, (n) => n === 9, "next")).toBeNull();
  });

  it("a side that cannot commit moves but never arms (end of the list)", () => {
    const sides = { ...BOTH, canCommitRight: false };
    const s = drag([[215, 300], [390, 300]], sides);
    expect(s.phase).toBe("swiping");
    expect(s.dx).toBeGreaterThan(150);
    expect(s.armed).toBe(false);
    expect(swipeEnd(s)).toBeNull();
    expect(swipeEnd(drag([[185, 300], [20, 300]], sides))).toBe("left");
  });

  it("leaves sideways scrolling content alone until it is at its edge", () => {
    const narrow = { scrollLeft: 0, scrollWidth: 300, clientWidth: 300 };
    expect(swipeSidesFreeOfScrolling([narrow])).toEqual({ right: true, left: true });
    // A wide mail at its left edge: the finger moving right may swipe, moving left scrolls.
    expect(swipeSidesFreeOfScrolling([{ scrollLeft: 0, scrollWidth: 900, clientWidth: 300 }])).toEqual({ right: true, left: false });
    expect(swipeSidesFreeOfScrolling([{ scrollLeft: 250, scrollWidth: 900, clientWidth: 300 }])).toEqual({ right: false, left: false });
    expect(swipeSidesFreeOfScrolling([{ scrollLeft: 600, scrollWidth: 900, clientWidth: 300 }])).toEqual({ right: false, left: true });
    // Every box under the finger counts.
    expect(swipeSidesFreeOfScrolling([narrow, { scrollLeft: 600, scrollWidth: 900, clientWidth: 300 }])).toEqual({ right: false, left: true });
  });
});

describe("emptiableKind", () => {
  it("knows the trash and the spam folder by attribute or name, nothing else", () => {
    expect(emptiableKind({ name: "Gelöscht", attributes: ["\\Trash"] })).toBe("trash");
    expect(emptiableKind({ name: "Spamverdacht", attributes: ["\\Junk"] })).toBe("spam");
    expect(emptiableKind({ name: "Trash" })).toBe("trash");
    expect(emptiableKind({ name: "Junk" })).toBe("spam");
    expect(emptiableKind({ name: "INBOX" })).toBeNull();
    expect(emptiableKind({ name: "Archive", attributes: ["\\Archive"] })).toBeNull();
  });

  it("takes whole names only, not a leaf", () => {
    expect(emptiableKind({ name: "Work/Trash" })).toBeNull();
    expect(emptiableKind({ name: "INBOX.Junk" })).toBeNull();
    expect(emptiableKind({ name: "[Gmail]/Trash" })).toBe("trash");
  });

  it("leaves a plain Trash alone when another folder is flagged \\Trash", () => {
    const folders = [{ name: "Trash" }, { name: "Gelöscht", attributes: ["\\Trash"] }, { name: "Spam" }];
    expect(emptiableKind(folders[0], folders)).toBeNull();
    expect(emptiableKind(folders[1], folders)).toBe("trash");
    expect(emptiableKind(folders[2], folders)).toBe("spam");
  });
});
