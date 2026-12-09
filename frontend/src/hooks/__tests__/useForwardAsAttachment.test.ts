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

import { attachForwardedFiles, useForwardAsAttachment } from "../useForwardAsAttachment";
import { useComposeStore } from "@/stores/useComposeStore";

const message = { folder_id: "f/1", uid: 42, subject: "Quarterly report" } as MessageDetail;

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

  it("a forward without attachments fetches nothing", async () => {
    await attachForwardedFiles({ ...message, attachments: [] } as MessageDetail);
    expect(apiFile).not.toHaveBeenCalled();
  });
});
