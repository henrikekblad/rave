import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PDFDict, PDFDocument, PDFName, PDFRawStream, PDFStream } from "@cantoo/pdf-lib";
import type { FileEntry } from "@/types/files";
import type { MessageDetail } from "@/types/message";
import PdfSignDialog from "../PdfSignDialog";

/** A 2×1 PNG. */
const PNG = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAD0lEQVR4nGNgAAIBBYP/AAIIAWBVg+MrAAAAAElFTkSuQmCC"), (c) => c.charCodeAt(0));

const h = vi.hoisted(() => ({
  get: vi.fn(),
  bytes: vi.fn(),
  putBytes: vi.fn(),
  reply: vi.fn(),
  forward: vi.fn(),
  attach: vi.fn(),
  toastSuccess: vi.fn(),
  toastError: vi.fn(),
  toastWarning: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  apiGet: h.get,
  apiBytes: h.bytes,
  apiPutBytes: h.putBytes,
}));
vi.mock("@/hooks/useReplyActions", () => ({ useReplyActions: () => ({ reply: h.reply, forward: h.forward }) }));
vi.mock("@/hooks/useForwardAsAttachment", () => ({ attachToOpenCompose: h.attach }));
vi.mock("sonner", () => ({ toast: { success: h.toastSuccess, error: h.toastError, warning: h.toastWarning, info: vi.fn() } }));
// pdf.js does not run here: two pages, each with the stamps' layer over it.
vi.mock("@/components/mail/ReadingPane/PdfPreview", () => ({
  default: ({ pageOverlay }: { pageOverlay?: (n: number) => ReactNode }) => (
    <div>
      {[1, 2].map((n) => (
        <div key={n} data-page={n} className="relative">
          {pageOverlay?.(n)}
        </div>
      ))}
    </div>
  ),
}));

async function twoPages(): Promise<Uint8Array> {
  const doc = await PDFDocument.create();
  doc.addPage([600, 800]);
  doc.addPage([600, 800]);
  return doc.save();
}

function imagesOn(doc: PDFDocument, index: number): number {
  const xobjects = doc.getPage(index).node.Resources()?.lookupMaybe(PDFName.of("XObject"), PDFDict);
  if (!xobjects) return 0;
  return xobjects.keys().filter((k) => {
    const o = xobjects.lookup(k);
    return (o instanceof PDFStream || o instanceof PDFRawStream) && o.dict.get(PDFName.of("Subtype"))?.toString() === "/Image";
  }).length;
}

const file = { id: 7, parent_id: 3, kind: "file", name: "Contract.pdf", file_type: "document", mime: "application/pdf", size: 900, etag: "abc", tags: [] } as unknown as FileEntry;

function show(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

describe("PdfSignDialog", () => {
  let pdf: Uint8Array;

  beforeEach(async () => {
    for (const f of Object.values(h)) f.mockReset();
    pdf = await twoPages();
    vi.stubGlobal("fetch", vi.fn(async () => new Response(pdf.slice())));
    URL.createObjectURL = vi.fn(() => "blob:stamp");
    URL.revokeObjectURL = vi.fn();
    // The pages are 600×800 on screen.
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 600, 800));
    h.get.mockImplementation(async (path: string) => {
      if (path === "/pdf-signatures") return { signatures: [{ id: 4, kind: "signature", source: "drawn", width: 200, height: 100, created_at: 1 }] };
      if (path === "/identities") return { identities: [] };
      throw new Error(path);
    });
    h.bytes.mockResolvedValue({ bytes: PNG.slice().buffer, etag: null });
    h.putBytes.mockResolvedValue({ status: 200, data: { ...file, etag: "def" } });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("places a kept signature on the page clicked and saves the signed PDF as a new version", async () => {
    const onClose = vi.fn();
    show(<PdfSignDialog source={{ kind: "file", file, url: "/api/files/7/content" }} onClose={onClose} />);
    expect(await screen.findByText(/a picture of your signature/)).toBeTruthy();
    const save = screen.getByTestId("sign-save-version") as HTMLButtonElement;
    expect(save.disabled).toBe(true);

    fireEvent.click(await screen.findByTestId("sign-tool-signature"));
    fireEvent.click(await screen.findByTestId("signature-kept"));
    await screen.findByTestId("sign-place-here");
    // Clicked at 300,200 on page 2: the stamp centred there.
    fireEvent.click(screen.getByTestId("sign-page-2"), { clientX: 300, clientY: 200 });
    const stamp = await screen.findByTestId("sign-stamp");
    expect(stamp.getAttribute("aria-label")).toBe("Signature on page 2");
    expect(screen.getByTestId("sign-page-1").querySelector("[data-testid=sign-stamp]")).toBeNull();

    // The keys move it (and keep it on the page).
    fireEvent.keyDown(stamp, { key: "ArrowRight", shiftKey: true });

    fireEvent.click(save);
    await waitFor(() => expect(h.putBytes).toHaveBeenCalled());
    const [path, body, headers] = h.putBytes.mock.calls[0];
    expect(path).toBe("/files/7/content?client=web&note=Signed");
    expect(headers).toEqual({ "If-Match": '"abc"' });
    const signed = await PDFDocument.load(new Uint8Array(await (body as Blob).arrayBuffer()));
    expect(imagesOn(signed, 0)).toBe(0);
    expect(imagesOn(signed, 1)).toBe(1);
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(h.toastSuccess).toHaveBeenCalledWith("Saved a signed version of Contract.pdf");
  });

  it("replies to the message with the signed copy attached", async () => {
    const message = { folder_id: "INBOX", uid: 9, attachments: [] } as unknown as MessageDetail;
    const onSent = vi.fn();
    show(
      <PdfSignDialog
        source={{ kind: "attachment", message, attachmentId: "2", filename: "Offer.pdf", url: "/api/messages/INBOX/9/attachments/2", filesOn: false }}
        onClose={vi.fn()}
        onSent={onSent}
      />,
    );
    fireEvent.click(await screen.findByTestId("sign-tool-date"));
    // Without a pointer: placed on the page shown.
    fireEvent.click(await screen.findByTestId("sign-place-here"));
    expect((await screen.findByTestId("sign-stamp")).getAttribute("data-role")).toBe("date");
    expect(screen.queryByTestId("sign-save-to-files")).toBeNull();

    await act(async () => fireEvent.click(screen.getByTestId("sign-reply")));
    await waitFor(() => expect(h.attach).toHaveBeenCalled());
    expect(h.reply).toHaveBeenCalledWith(message, { all: false, existing: null });
    expect(onSent).toHaveBeenCalled();
    const [[files, mode]] = h.attach.mock.calls;
    expect(mode).toBe("reply");
    expect((files as File[])[0].name).toBe("Offer (signed).pdf");
    const signed = await PDFDocument.load(new Uint8Array(await (files as File[])[0].arrayBuffer()));
    expect(signed.getPageCount()).toBe(2);
  });

  it("says when the PDF needs a password", async () => {
    const doc = await PDFDocument.create();
    doc.addPage([200, 200]);
    doc.encrypt({ userPassword: "open-me", ownerPassword: "owner-secret" });
    pdf = await doc.save();
    show(<PdfSignDialog source={{ kind: "file", file, url: "/api/files/7/content" }} onClose={vi.fn()} />);
    expect((await screen.findByTestId("sign-error")).textContent).toMatch(/protected with a password/);
    expect((screen.getByTestId("sign-tool-signature") as HTMLButtonElement).disabled).toBe(true);
  });
});
