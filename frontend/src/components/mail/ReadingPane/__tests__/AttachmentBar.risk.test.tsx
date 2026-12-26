import { fireEvent, render, renderHook, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { answerConfirm, findConfirm } from "@/test/confirm";
import type { Attachment, MessageDetail } from "@/types/message";
import { AttachmentBar } from "../AttachmentBar";
import { useAttachmentGate } from "../useAttachmentGate";

const attachments: Attachment[] = [
  { id: "0", filename: "notes.txt", content_type: "text/plain", size: 10, content_id: null, inline: false, risk: [] },
  {
    id: "1",
    filename: "invoice\u202Efdp.exe",
    content_type: "application/pdf",
    size: 128,
    content_id: null,
    inline: false,
    risk: [
      { kind: "program", level: "warning", detail: "exe" },
      { kind: "hidden_characters", level: "warning", detail: "invoicefdp.exe" },
    ],
  },
  { id: "2", filename: "backup.7z", content_type: "application/x-7z-compressed", size: 64, content_id: null, inline: false, risk: [{ kind: "archive_unchecked", level: "notice" }] },
];

const message = { folder_id: "f1", uid: 7, attachments, smime_status: undefined } as unknown as MessageDetail;

function Bar({ onOpen, onSave }: { onOpen: (i: number) => void; onSave: (ref: unknown) => void }) {
  const gate = useAttachmentGate("INBOX\n7");
  return <AttachmentBar message={message} filesOn onOpen={onOpen} onSaveToFiles={onSave} gate={gate} />;
}

describe("AttachmentBar: risky attachments", () => {
  const onOpen = vi.fn();
  const onSave = vi.fn();
  beforeEach(() => {
    onOpen.mockClear();
    onSave.mockClear();
  });

  it("marks a risky attachment with its reasons and shows its real name", () => {
    render(<Bar onOpen={onOpen} onSave={onSave} />);
    const risky = screen.getByRole("button", { name: /^invoicefdp\.exe/ });
    expect(risky.getAttribute("data-risk")).toBe("warning");
    expect(risky.textContent).toContain("A program (.exe): opening it runs it on your computer");
    expect(risky.getAttribute("title")).toContain("its real name is invoicefdp.exe");
    // No right-to-left override in what is shown.
    expect(risky.textContent).not.toContain("\u202E");
    // Not dragged out before the question was answered.
    expect(risky.getAttribute("draggable")).toBe("false");
    // A notice only: marked, no question.
    const archive = screen.getByRole("button", { name: /^backup\.7z/ });
    expect(archive.getAttribute("data-risk")).toBe("notice");
    expect(screen.getByRole("button", { name: /^notes\.txt/ }).getAttribute("data-risk")).toBeNull();
    expect(screen.getAllByTestId("attachment-risk")).toHaveLength(2);
  });

  it("opens a harmless file or a notice at once", () => {
    render(<Bar onOpen={onOpen} onSave={onSave} />);
    fireEvent.click(screen.getByRole("button", { name: /^notes\.txt/ }));
    fireEvent.click(screen.getByRole("button", { name: /^backup\.7z/ }));
    expect(onOpen.mock.calls).toEqual([[0], [2]]);
  });

  it("asks before a risky one opens, once", async () => {
    render(<Bar onOpen={onOpen} onSave={onSave} />);
    const risky = () => screen.getByRole("button", { name: /^invoicefdp\.exe/ });
    fireEvent.click(risky());
    const text = await answerConfirm("Cancel");
    expect(text).toContain("invoicefdp.exe");
    expect(text).toContain("A program (.exe)");
    expect(text).toContain("Rave does not scan files for viruses");
    expect(onOpen).not.toHaveBeenCalled();

    fireEvent.click(risky());
    await answerConfirm("Continue anyway");
    expect(onOpen).toHaveBeenCalledWith(1);
    // Answered: opened, saved and dragged without asking again.
    fireEvent.click(risky());
    expect(onOpen).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole("button", { name: "Save invoicefdp.exe to Files" }));
    expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ attachmentId: "1" }));
    expect(risky().getAttribute("draggable")).toBe("true");
  });

  it("asks before Save to Files too", async () => {
    render(<Bar onOpen={onOpen} onSave={onSave} />);
    fireEvent.click(screen.getByRole("button", { name: "Save invoicefdp.exe to Files" }));
    await findConfirm();
    await answerConfirm("Continue anyway");
    expect(onSave).toHaveBeenCalledTimes(1);
  });

  it("lets a download go at once when nothing needs asking", () => {
    const { result } = renderHook(() => useAttachmentGate("INBOX\n7"));
    expect(result.current.ask(attachments[0])).toBe(true);
    expect(result.current.ask(attachments[2])).toBe(true);
    expect(result.current.ask(attachments[1])).toBeInstanceOf(Promise);
  });
});
