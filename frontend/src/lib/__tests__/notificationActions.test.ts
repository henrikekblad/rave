import { describe, expect, it } from "vitest";
import {
  browserNotificationActions,
  parseNotificationActions,
  serializeNotificationActions,
  setNotificationActionSlot,
} from "../notificationActions";

describe("notification buttons (#170)", () => {
  it("default to Reply, Mark as read and Archive when unset, and keep an empty choice empty", () => {
    expect(parseNotificationActions(undefined)).toEqual(["reply", "read", "archive"]);
    expect(parseNotificationActions(null)).toEqual(["reply", "read", "archive"]);
    expect(parseNotificationActions("")).toEqual([]);
  });

  it("drop unknown and repeated ones, and keep at most three in order", () => {
    expect(parseNotificationActions("delete, star,read,delete")).toEqual(["delete", "read"]);
    expect(parseNotificationActions("delete,read,archive,reply")).toEqual(["delete", "read", "archive"]);
    expect(serializeNotificationActions(["delete", "read"])).toBe("delete,read");
  });

  it("set a place: another place's action swaps, none closes up", () => {
    expect(setNotificationActionSlot(["reply", "read", "archive"], 2, "delete")).toEqual(["reply", "read", "delete"]);
    expect(setNotificationActionSlot(["reply", "read", "archive"], 0, "archive")).toEqual(["archive", "read", "reply"]);
    expect(setNotificationActionSlot(["reply", "read", "archive"], 1, null)).toEqual(["reply", "archive"]);
    expect(setNotificationActionSlot(["reply"], 2, "delete")).toEqual(["reply", "delete"]);
  });

  it("browsers get the first two that are not Reply", () => {
    expect(browserNotificationActions(["reply", "read", "archive"])).toEqual(["read", "archive"]);
    expect(browserNotificationActions(["delete", "archive", "read"])).toEqual(["delete", "archive"]);
    expect(browserNotificationActions(["reply"])).toEqual([]);
  });
});
