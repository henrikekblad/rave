import { describe, expect, it } from "vitest";
import { oneFullStop } from "../format";

describe("oneFullStop", () => {
  it("keeps one full stop after a short time that ends in one", () => {
    expect(oneFullStop("9.908 Nachrichten, zuletzt kopiert vor 33 Min..")).toBe("9.908 Nachrichten, zuletzt kopiert vor 33 Min.");
  });

  it("leaves other sentences alone", () => {
    expect(oneFullStop("9,908 messages, last copied 33 min ago.")).toBe("9,908 messages, last copied 33 min ago.");
  });
});
