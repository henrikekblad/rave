import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderWithIntl } from "@/test/intl";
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

const EML = "From: anna@provider.example\r\nTo: bob@own.example\r\nSubject: =?utf-8?Q?Gr=C3=BC=C3=9Fe?= aus K\u00f6ln\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHallo Bob";

describe("the files of a decrypted message", () => {
  const files = () => [
    { filename: "Grüße aus Köln.eml", contentType: "message/rfc822", data: new TextEncoder().encode(EML) },
    { filename: "Bericht.pdf", contentType: "application/pdf", data: new Uint8Array([37, 80, 68, 70]) },
  ];

  it("are listed with their names and sizes, in this browser only, freed when gone", () => {
    const { unmount } = renderWithIntl(<DecryptedAttachments files={files()} />);
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual([
      `Grüße aus Köln.eml(${new TextEncoder().encode(EML).length} B)`,
      "Bericht.pdf(4 B)",
    ]);
    expect(made.map((b) => b.type)).toEqual(["message/rfc822", "application/pdf"]);
    unmount();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:test/1");
    expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:test/2");
  });

  it("that run script as a page (HTML, XML) are downloads in this origin, an SVG shown from a data: URL", () => {
    const bytes = (t: string) => new TextEncoder().encode(t);
    renderWithIntl(
      <DecryptedAttachments
        files={[
          { filename: "page.html", contentType: "text/html; charset=utf-8", data: bytes("<script>1</script>") },
          { filename: "feed.xml", contentType: "application/atom+xml", data: bytes("<feed/>") },
          { filename: "logo.svg", contentType: "image/svg+xml", data: bytes("<svg/>") },
          { filename: "notes.txt", contentType: "text/plain", data: bytes("hi") },
        ]}
      />,
    );
    expect(made.map((b) => b.type)).toEqual(["application/octet-stream", "application/octet-stream", "text/plain"]);
    fireEvent.click(screen.getByRole("button", { name: /logo\.svg/ }));
    // The preview and its thumbnail.
    const imgs = screen.getAllByRole("img", { name: "logo.svg" }) as HTMLImageElement[];
    expect(imgs.length).toBeGreaterThan(0);
    for (const img of imgs) expect(img.src).toBe(`data:image/svg+xml;base64,${btoa("<svg/>")}`);
  });

  it("open in the attachment preview; a forwarded message shows its headers and text", async () => {
    vi.stubGlobal("fetch", vi.fn(async (url: string) => new Response(url === "blob:test/1" ? EML : "", { status: 200 })));
    renderWithIntl(
      <QueryClientProvider client={new QueryClient()}>
        <DecryptedAttachments files={files()} />
      </QueryClientProvider>,
    );
    fireEvent.click(screen.getByRole("button", { name: /Grüße aus Köln\.eml/ }));
    const preview = await screen.findByTestId("message-preview");
    expect(fetch).toHaveBeenCalledWith("blob:test/1", expect.anything());
    expect(preview.textContent).toContain("anna@provider.example");
    expect(preview.textContent).toContain("Grüße aus Köln");
    // Its two files to page through.
    expect(screen.getByText(/1 of 2/)).toBeTruthy();
    vi.unstubAllGlobals();
  });
});

const EML_WITH_FILE = [
  "From: anna@provider.example",
  "Subject: Bericht",
  'Content-Type: multipart/mixed; boundary="M"',
  "",
  "--M",
  "Content-Type: text/plain",
  "",
  "Anbei",
  "--M",
  'Content-Disposition: attachment; filename="notiz.txt"',
  "Content-Type: text/plain",
  "",
  "Inhalt der Notiz",
  "--M--",
].join("\r\n");

describe("a file of an attached message", () => {
  it("opens in a preview over the message's, which stays when it closes", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async (url: string) => new Response(url === "blob:test/1" ? EML_WITH_FILE : "Inhalt der Notiz", { status: 200 })),
    );
    renderWithIntl(
      <QueryClientProvider client={new QueryClient()}>
        <DecryptedAttachments files={[{ filename: "Bericht.eml", contentType: "message/rfc822", data: new TextEncoder().encode(EML_WITH_FILE) }]} />
      </QueryClientProvider>,
    );
    fireEvent.click(screen.getByRole("button", { name: /Bericht\.eml/ }));
    const preview = await screen.findByTestId("message-preview");
    fireEvent.click(within(preview).getByRole("button", { name: /notiz\.txt/ }));
    expect(await screen.findByText("Inhalt der Notiz", { selector: "pre" })).toBeTruthy();
    // Escape closes the file's preview only. As a browser has it: the
    // dialog's own listener (on the document) first, the page rendered, then
    // the same key on the window.
    const atDocument = (e: KeyboardEvent) => e.stopPropagation();
    document.addEventListener("keydown", atDocument, { capture: true, once: true });
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    await waitFor(() => expect(screen.queryByText("Inhalt der Notiz", { selector: "pre" })).toBeNull());
    fireEvent.keyDown(window, { key: "Escape" });
    await act(async () => {});
    expect(screen.getByTestId("message-preview")).toBeTruthy();
    // The next Escape closes the message's preview.
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("message-preview")).toBeNull());
    vi.unstubAllGlobals();
  });
});

describe("keys in a preview", () => {
  it("scroll what it shows (a file of an attached message), not the list", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async (url: string) => new Response(url === "blob:test/1" ? EML_WITH_FILE : "Inhalt der Notiz", { status: 200 })),
    );
    renderWithIntl(
      <QueryClientProvider client={new QueryClient()}>
        <DecryptedAttachments files={[{ filename: "Bericht.eml", contentType: "message/rfc822", data: new TextEncoder().encode(EML_WITH_FILE) }]} />
      </QueryClientProvider>,
    );
    fireEvent.click(screen.getByRole("button", { name: /Bericht\.eml/ }));
    fireEvent.click(within(await screen.findByTestId("message-preview")).getByRole("button", { name: /notiz\.txt/ }));
    const text = await screen.findByText("Inhalt der Notiz", { selector: "pre" });
    // A long text: 1000 px of it, 200 shown.
    Object.defineProperty(text, "scrollHeight", { value: 1000 });
    Object.defineProperty(text, "clientHeight", { value: 200 });
    const scrollTo = vi.fn();
    text.scrollTo = scrollTo as typeof text.scrollTo;
    const down = new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true });
    act(() => {
      window.dispatchEvent(down);
    });
    expect(scrollTo).toHaveBeenLastCalledWith({ top: 40 });
    expect(down.defaultPrevented).toBe(true);
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "End", bubbles: true, cancelable: true }));
    });
    expect(scrollTo).toHaveBeenLastCalledWith({ top: 1000 });
    vi.unstubAllGlobals();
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
