import { describe, expect, it, vi, beforeEach } from "vitest";
import { QueryClient } from "@tanstack/react-query";

const apiPost = vi.fn();
vi.mock("@/lib/api", () => ({ apiPost: (...args: unknown[]) => apiPost(...args), apiGet: vi.fn(), apiDelete: vi.fn() }));

import { ensureReplyDraft } from "../useCompose";

/** The reading pane asks for a message's reply draft: none is `{ draft: null }`, not a 404. */
describe("ensureReplyDraft", () => {
  beforeEach(() => apiPost.mockReset());

  it("is null when the message has no reply draft", async () => {
    apiPost.mockResolvedValue({ draft: null });
    expect(await ensureReplyDraft(new QueryClient(), "<orig@example.com>")).toBeNull();
    expect(apiPost).toHaveBeenCalledWith("/drafts/reply-for", { message_id: "<orig@example.com>" });
  });

  it("is the draft when there is one", async () => {
    const draft = { uuid: "0b7c3c1e-1111-4222-8333-444455556666", imap_uid: 12, draft_folder_id: "f1" };
    apiPost.mockResolvedValue({ draft });
    expect(await ensureReplyDraft(new QueryClient(), "<orig@example.com>")).toEqual(draft);
  });
});
