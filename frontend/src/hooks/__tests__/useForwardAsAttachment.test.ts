import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MessageDetail } from "@/types/message";

const apiFile = vi.fn();
const apiPostFormData = vi.fn();
vi.mock("@/lib/api", () => ({
  apiFile: (path: string) => apiFile(path),
  apiPostFormData: (path: string, form: FormData) => apiPostFormData(path, form),
  fetchAccounts: vi.fn(),
}));
const toast = vi.hoisted(() => ({ error: vi.fn(), warning: vi.fn() }));
vi.mock("sonner", () => ({ toast }));

import { attachForwardedFiles, attachToOpenCompose, useForwardAsAttachment } from "../useForwardAsAttachment";
import { useComposeStore } from "@/stores/useComposeStore";

const message = {
  folder_id: "f/1",
  uid: 42,
  subject: "Quarterly report",
  raw_headers: "Message-ID: <report@example.com>\r\nSubject: Quarterly report\r\n",
} as MessageDetail;

beforeEach(() => {
  useComposeStore.getState().reset();
  apiFile.mockReset();
  apiPostFormData.mockReset();
  toast.error.mockReset();
});

describe("forward as attachment", () => {
  it("opens a forward with the message's source attached as .eml", async () => {
    apiFile.mockResolvedValue(new File(["From: anna@provider.example\r\n\r\nHi\r\n"], "Quarterly report.eml", { type: "message/rfc822" }));
    apiPostFormData.mockResolvedValue({
      attachments: [{ id: "a1", filename: "Quarterly report.eml", content_type: "message/rfc822", size: 36 }],
    });
    const { result } = renderHook(() => useForwardAsAttachment());
    await act(() => result.current(message));

    expect(apiFile).toHaveBeenCalledWith("/messages/f%2F1/42/raw");
    const state = useComposeStore.getState();
    expect(state.isOpen).toBe(true);
    expect(state.mode).toBe("forward");
    expect(state.subject).toBe("Fwd: Quarterly report");
    // Marked forwarded on the server once sent.
    expect(state.forwardOf).toBe("<report@example.com>");
    expect(state.draftId).toBeTruthy();
    const [path, form] = apiPostFormData.mock.calls[0] as [string, FormData];
    expect(path).toBe(`/drafts/${state.draftId}/attachments`);
    const sent = form.get("file") as File;
    expect(sent.name).toBe("Quarterly report.eml");
    expect(sent.type).toBe("message/rfc822");
    expect(state.attachments).toEqual([{ id: "a1", filename: "Quarterly report.eml", contentType: "message/rfc822", size: 36 }]);
  });

  it("says so when the source cannot be fetched, and keeps the message open", async () => {
    apiFile.mockRejectedValue(new Error("IMAP error"));
    const { result } = renderHook(() => useForwardAsAttachment());
    await act(() => result.current(message));

    expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("IMAP error"));
    expect(useComposeStore.getState().isOpen).toBe(true);
    expect(apiPostFormData).not.toHaveBeenCalled();
  });

  it("attaches nothing when the message was closed meanwhile", async () => {
    let resolve: (f: File) => void = () => {};
    apiFile.mockReturnValue(new Promise<File>((r) => (resolve = r)));
    const { result } = renderHook(() => useForwardAsAttachment());
    let done: Promise<void> = Promise.resolve();
    act(() => {
      done = result.current(message);
    });
    useComposeStore.getState().closeCompose();
    resolve(new File(["x"], "Quarterly report.eml", { type: "message/rfc822" }));
    await act(() => done);
    expect(apiPostFormData).not.toHaveBeenCalled();
  });

  it("a plain forward takes the listed attachments along, not the images in the text", async () => {
    useComposeStore.getState().openForward({ subject: "Fwd: Quarterly report", body: "<p></p>", isHtml: true });
    apiFile.mockImplementation(async () => new File(["pdf"], "download", { type: "application/octet-stream" }));
    apiPostFormData.mockResolvedValue({ attachments: [{ id: "n1", filename: "report.pdf", content_type: "application/pdf", size: 3 }] });
    await attachForwardedFiles({
      ...message,
      attachments: [
        { id: "2", filename: "report.pdf", content_type: "application/pdf", size: 3, content_id: null, inline: false },
        { id: "3", filename: "logo.png", content_type: "image/png", size: 9, content_id: "logo", inline: true },
      ],
    } as MessageDetail);
    expect(apiFile.mock.calls.map((c) => c[0])).toEqual(["/messages/f%2F1/42/attachments/2"]);
    const sent = (apiPostFormData.mock.calls[0][1] as FormData).getAll("file") as File[];
    expect(sent.map((f) => [f.name, f.type])).toEqual([["report.pdf", "application/pdf"]]);
    expect(useComposeStore.getState().attachments.map((a) => a.filename)).toEqual(["report.pdf"]);
  });

  it("the files go on the forward that fetched them, not one opened meanwhile", async () => {
    useComposeStore.getState().openForward({ subject: "Fwd: A", body: "<p></p>", isHtml: true });
    let resolve: (f: File) => void = () => {};
    apiFile.mockReturnValueOnce(new Promise<File>((r) => (resolve = r)));
    const done = attachForwardedFiles({
      ...message,
      attachments: [{ id: "2", filename: "a.pdf", content_type: "application/pdf", size: 3, content_id: null, inline: false }],
    } as MessageDetail);
    const first = useComposeStore.getState().draftId;
    expect(useComposeStore.getState().attachmentsLoading).toBe(1);
    // Message B forwarded before A's file came.
    useComposeStore.getState().openForward({ subject: "Fwd: B", body: "<p></p>", isHtml: true });
    resolve(new File(["pdf"], "a.pdf"));
    await done;
    expect(first).toBeTruthy();
    expect(useComposeStore.getState().draftId).not.toBe(first);
    expect(apiPostFormData).not.toHaveBeenCalled();
    expect(useComposeStore.getState().attachments).toEqual([]);
  });

  it("sends the signed copy in place of the attachment it replaces, the others as they are", async () => {
    useComposeStore.getState().openForward({ subject: "Fwd: Offer", body: "<p></p>", isHtml: true });
    apiFile.mockImplementation(async (path: string) => new File(["x"], path, { type: "application/pdf" }));
    apiPostFormData.mockImplementation(async (_: string, form: FormData) => {
      const f = form.get("file") as File;
      return { attachments: [{ id: f.name, filename: f.name, content_type: f.type, size: f.size }] };
    });
    const signed = new File(["%PDF signed"], "Offer (signed).pdf", { type: "application/pdf" });
    await attachForwardedFiles(
      {
        ...message,
        attachments: [
          // Shown inline by the sender's program: still forwarded, as the copy.
          { id: "2", filename: "Offer.pdf", content_type: "application/pdf", size: 3, content_id: null, inline: true },
          { id: "3", filename: "Terms.pdf", content_type: "application/pdf", size: 3, content_id: null, inline: false },
        ],
      } as MessageDetail,
      { attachmentId: "2", file: signed },
    );
    expect(apiFile.mock.calls.map((c) => c[0])).toEqual(["/messages/f%2F1/42/attachments/3"]);
    expect(useComposeStore.getState().attachments.map((a) => a.filename)).toEqual(["Offer (signed).pdf", "Terms.pdf"]);
  });

  it("puts a file on the reply just opened, Send waiting for it", async () => {
    useComposeStore.getState().openReply({ to: "bob@example.com", cc: "", subject: "Re: Offer", body: "", inReplyTo: null, references: null });
    apiPostFormData.mockImplementation(async () => {
      expect(useComposeStore.getState().attachmentsLoading).toBe(1);
      return { attachments: [{ id: "s1", filename: "Offer (signed).pdf", content_type: "application/pdf", size: 11 }] };
    });
    await attachToOpenCompose([new File(["%PDF signed"], "Offer (signed).pdf", { type: "application/pdf" })], "reply");
    const state = useComposeStore.getState();
    expect(apiPostFormData.mock.calls[0][0]).toBe(`/drafts/${state.draftId}/attachments`);
    expect(state.attachments.map((a) => a.filename)).toEqual(["Offer (signed).pdf"]);
    expect(state.attachmentsLoading).toBe(0);
    // Not on a message of another kind.
    apiPostFormData.mockClear();
    await attachToOpenCompose([new File(["x"], "x.pdf")], "forward");
    expect(apiPostFormData).not.toHaveBeenCalled();
  });

  it("puts each file up in a request of its own, Send waiting until all are there", async () => {
    useComposeStore.getState().openForward({ subject: "Fwd: Quarterly report", body: "<p></p>", isHtml: true });
    apiFile.mockImplementation(async (path: string) => new File(["x"], path));
    apiPostFormData.mockImplementation(async (_: string, form: FormData) => {
      expect(useComposeStore.getState().attachmentsLoading).toBe(1);
      const f = form.getAll("file") as File[];
      return { attachments: f.map((x) => ({ id: x.name, filename: x.name, content_type: x.type, size: 1 })) };
    });
    await attachForwardedFiles({
      ...message,
      attachments: [
        { id: "2", filename: "a.pdf", content_type: "application/pdf", size: 1, content_id: null, inline: false },
        { id: "3", filename: "b.pdf", content_type: "application/pdf", size: 1, content_id: null, inline: false },
      ],
    } as MessageDetail);
    expect(apiPostFormData.mock.calls.map((c) => (c[1] as FormData).getAll("file").length)).toEqual([1, 1]);
    expect(useComposeStore.getState().attachments.map((a) => a.filename)).toEqual(["a.pdf", "b.pdf"]);
    expect(useComposeStore.getState().attachmentsLoading).toBe(0);
  });

  it("leaves out a PGP/MIME signature, which would not verify on the new message", async () => {
    useComposeStore.getState().openForward({ subject: "Fwd: Signed", body: "<p></p>", isHtml: true });
    apiFile.mockImplementation(async () => new File(["x"], "download"));
    apiPostFormData.mockResolvedValue({ attachments: [{ id: "n1", filename: "report.pdf", content_type: "application/pdf", size: 1 }] });
    await attachForwardedFiles({
      ...message,
      attachments: [
        { id: "2", filename: "report.pdf", content_type: "application/pdf", size: 1, content_id: null, inline: false },
        { id: "3", filename: "signature.asc", content_type: "application/pgp-signature", size: 9, content_id: null, inline: false },
      ],
    } as MessageDetail);
    expect(apiFile.mock.calls.map((c) => c[0])).toEqual(["/messages/f%2F1/42/attachments/2"]);
  });

  it("names a message over 25 MB, and puts nothing up", async () => {
    apiFile.mockResolvedValue(new File([new Uint8Array(25 * 1024 * 1024 + 1)], "Quarterly report.eml", { type: "message/rfc822" }));
    const { result } = renderHook(() => useForwardAsAttachment());
    await act(() => result.current(message));
    expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("Quarterly report.eml"));
    expect(apiPostFormData).not.toHaveBeenCalled();
    expect(useComposeStore.getState().attachmentsLoading).toBe(0);
  });

  it("a file still going up when another message is forwarded is not shown on that one", async () => {
    useComposeStore.getState().openForward({ subject: "Fwd: A", body: "<p></p>", isHtml: true });
    apiFile.mockResolvedValue(new File(["pdf"], "a.pdf"));
    let respond: () => void = () => {};
    apiPostFormData.mockReturnValue(
      new Promise((r) => (respond = () => r({ attachments: [{ id: "n1", filename: "a.pdf", content_type: "application/pdf", size: 3 }] }))),
    );
    const done = attachForwardedFiles({
      ...message,
      attachments: [{ id: "2", filename: "a.pdf", content_type: "application/pdf", size: 3, content_id: null, inline: false }],
    } as MessageDetail);
    await vi.waitFor(() => expect(apiPostFormData).toHaveBeenCalled());
    useComposeStore.getState().openForward({ subject: "Fwd: B", body: "<p></p>", isHtml: true });
    respond();
    await done;
    expect(useComposeStore.getState().attachments).toEqual([]);
  });

  it("leaves out a file over 25 MB and attaches the others, naming it", async () => {
    useComposeStore.getState().openForward({ subject: "Fwd: Big", body: "<p></p>", isHtml: true });
    apiFile.mockImplementation(async () => new File(["x"], "download"));
    apiPostFormData.mockResolvedValue({ attachments: [{ id: "n1", filename: "small.pdf", content_type: "application/pdf", size: 1 }] });
    const skipped = await attachForwardedFiles({
      ...message,
      attachments: [
        { id: "2", filename: "video.mp4", content_type: "video/mp4", size: 30 * 1024 * 1024, content_id: null, inline: false },
        { id: "3", filename: "small.pdf", content_type: "application/pdf", size: 1, content_id: null, inline: false },
      ],
    } as MessageDetail);
    expect(skipped).toEqual(["video.mp4"]);
    expect(apiFile.mock.calls.map((c) => c[0])).toEqual(["/messages/f%2F1/42/attachments/3"]);
    expect(useComposeStore.getState().attachments.map((a) => a.filename)).toEqual(["small.pdf"]);
  });

  it("checks the signed copy's own size against the limit, not the original's", async () => {
    apiFile.mockImplementation(async (path: string) => new File(["x"], path, { type: "application/pdf" }));
    apiPostFormData.mockImplementation(async (_: string, form: FormData) => {
      const f = form.get("file") as File;
      return { attachments: [{ id: f.name, filename: f.name, content_type: f.type, size: f.size }] };
    });
    const sized = (name: string, bytes: number) => {
      const f = new File(["%PDF signed"], name, { type: "application/pdf" });
      Object.defineProperty(f, "size", { value: bytes });
      return f;
    };
    const withOffer = (size: number) =>
      ({
        ...message,
        attachments: [
          { id: "2", filename: "Offer.pdf", content_type: "application/pdf", size, content_id: null, inline: false },
          { id: "3", filename: "Terms.pdf", content_type: "application/pdf", size: 3, content_id: null, inline: false },
        ],
      }) as MessageDetail;
    // Grown past 25 MB by its signature: named, the others still go.
    useComposeStore.getState().openForward({ subject: "Fwd: Offer", body: "<p></p>", isHtml: true });
    const skipped = await attachForwardedFiles(withOffer(24 * 1024 * 1024), { attachmentId: "2", file: sized("Offer (signed).pdf", 26 * 1024 * 1024) });
    expect(skipped).toEqual(["Offer (signed).pdf"]);
    expect(useComposeStore.getState().attachments.map((a) => a.filename)).toEqual(["Terms.pdf"]);
    // An original over the limit whose copy is under it: the copy goes.
    useComposeStore.getState().reset();
    useComposeStore.getState().openForward({ subject: "Fwd: Offer", body: "<p></p>", isHtml: true });
    expect(await attachForwardedFiles(withOffer(26 * 1024 * 1024), { attachmentId: "2", file: sized("Offer (signed).pdf", 1000) })).toEqual([]);
    expect(useComposeStore.getState().attachments.map((a) => a.filename)).toEqual(["Offer (signed).pdf", "Terms.pdf"]);
  });

  it("a forward without attachments fetches nothing", async () => {
    await attachForwardedFiles({ ...message, attachments: [] } as MessageDetail);
    expect(apiFile).not.toHaveBeenCalled();
  });
});
