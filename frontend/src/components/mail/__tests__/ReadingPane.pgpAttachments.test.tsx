import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DecryptedAttachments, hasDecryptedBody } from "../ReadingPane";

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

describe("whether a decrypted message has a body to show", () => {
  it("not for empty HTML (forwarded as attachment, no text of its own)", () => {
    expect(hasDecryptedBody({ text: "", html: "" })).toBe(false);
    expect(hasDecryptedBody({ text: " \r\n", html: "<p></p><p>&nbsp;</p>" })).toBe(false);
    expect(hasDecryptedBody({ text: "", html: null })).toBe(false);
  });
  it("for text, words in the HTML, or an image alone", () => {
    expect(hasDecryptedBody({ text: "Hallo", html: null })).toBe(true);
    expect(hasDecryptedBody({ text: "", html: "<p>Hallo</p>" })).toBe(true);
    expect(hasDecryptedBody({ text: "", html: '<img src="data:image/png;base64,AA">' })).toBe(true);
  });
});
