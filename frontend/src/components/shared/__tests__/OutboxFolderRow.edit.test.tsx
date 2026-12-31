import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { OutboxEntry } from "@/hooks/useCompose";

const apiGet = vi.fn();
const apiDelete = vi.fn();
vi.mock("@/lib/api", () => ({
  apiGet: (...a: unknown[]) => apiGet(...a),
  apiDelete: (...a: unknown[]) => apiDelete(...a),
  apiPost: vi.fn(),
  apiPostFormData: vi.fn(),
}));

import { OutboxFolderRow } from "../OutboxFolderRow";
import { useComposeStore } from "@/stores/useComposeStore";
import { useUiStore } from "@/stores/useUiStore";

const failed: OutboxEntry = {
  id: "e1",
  draft_id: "11111111-2222-3333-4444-555555555555",
  to_addrs: ["mailto:anna@example.com"],
  cc_addrs: [],
  bcc_addrs: [],
  subject: "Ärende 54",
  text_body: "Hej",
  html_body: '<p>Hej</p><img src="cid:att1">',
  in_reply_to: null,
  references_hdr: null,
  from_identity_id: 3,
  pgp: false,
  state: "failed",
  fail_reason: "Not a valid address: mailto:anna@example.com",
  attempt_count: 1,
  created_at: "2026-12-05T14:52:48Z",
  send_after: "2026-12-05T14:52:53Z",
  scheduled: false,
  draft_uid: null,
  forwarded: null,
};

beforeEach(() => {
  apiGet.mockReset().mockImplementation(async (path: string) =>
    path === "/outbox"
      ? { entries: [failed] }
      : { attachments: [{ id: "att1", filename: "bild.png", content_type: "image/png", size: 10, created_at: "" }] },
  );
  apiDelete.mockReset().mockResolvedValue({ status: "cancelled" });
  useComposeStore.getState().reset();
  useUiStore.getState().setOutboxOpen(false);
});

function wrapper({ children }: { children: React.ReactNode }) {
  return <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>;
}

describe("editing a message in the Outbox", () => {
  it("opens it in the editor with a clean address and its image, then removes it from the queue", async () => {
    render(<OutboxFolderRow />, { wrapper });
    fireEvent.click(await screen.findByRole("button", { name: "Outbox (1 pending)" }));
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    await waitFor(() => expect(useComposeStore.getState().isOpen).toBe(true));
    const c = useComposeStore.getState();
    expect(apiDelete).toHaveBeenCalledWith("/outbox/e1");
    expect(c.to).toBe("anna@example.com");
    expect(c.subject).toBe("Ärende 54");
    expect(c.draftId).toBe(failed.draft_id);
    expect(c.fromIdentityId).toBe(3);
    expect(c.body).toContain(`/api/drafts/${failed.draft_id}/attachments/att1/content`);
    expect(c.attachments).toEqual([expect.objectContaining({ id: "att1", inline: true })]);
  });

  it("keeps the message in the queue when its attachments cannot be fetched", async () => {
    apiGet.mockImplementation(async (path: string) => {
      if (path === "/outbox") return { entries: [failed] };
      throw new Error("offline");
    });
    render(<OutboxFolderRow />, { wrapper });
    fireEvent.click(await screen.findByRole("button", { name: "Outbox (1 pending)" }));
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    await waitFor(() => expect(apiGet).toHaveBeenCalledTimes(2));
    expect(apiDelete).not.toHaveBeenCalled();
    expect(useComposeStore.getState().isOpen).toBe(false);
  });
});
