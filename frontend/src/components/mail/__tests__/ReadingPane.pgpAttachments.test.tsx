import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DecryptedAttachments } from "../ReadingPane";

let made: Blob[] = [];
beforeEach(() => {
  made = [];
  URL.createObjectURL = vi.fn((b: Blob) => {
    made.push(b);
    return `blob:test/${made.length}`;
  });
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => vi.restoreAllMocks());

describe("the files of a decrypted message", () => {
  it("are links to save them, with their names and types, freed when gone", () => {
    const files = [
      { filename: "Grüße aus Köln.eml", contentType: "message/rfc822", data: new TextEncoder().encode("Subject: x\r\n\r\nHi") },
      { filename: "Bericht.pdf", contentType: "application/pdf", data: new Uint8Array([37, 80, 68, 70]) },
    ];
    const { unmount } = render(<DecryptedAttachments files={files} />);
    const links = screen.getAllByRole("link");
    expect(links.map((a) => [a.getAttribute("download"), a.getAttribute("href")])).toEqual([
      ["Grüße aus Köln.eml", "blob:test/1"],
      ["Bericht.pdf", "blob:test/2"],
    ]);
    expect(made.map((b) => [b.type, b.size])).toEqual([
      ["message/rfc822", 16],
      ["application/pdf", 4],
    ]);
    unmount();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:test/1");
    expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:test/2");
  });
});
