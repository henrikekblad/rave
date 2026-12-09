import { act, fireEvent, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";

const h = vi.hoisted(() => ({ demo: false, upload: vi.fn() }));

vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn(), info: vi.fn(), dismiss: vi.fn() }) }));
vi.mock("@/hooks/useCompose", () => {
  const m = () => ({ isPending: false, mutate: vi.fn(), mutateAsync: vi.fn() });
  return {
    useEnqueueOutbox: m,
    useCancelOutbox: m,
    useSaveDraft: m,
    useUploadAttachment: () => ({ isPending: false, mutate: h.upload, mutateAsync: h.upload }),
    useDeleteAttachment: m,
    useDeleteDraft: m,
  };
});
vi.mock("@/hooks/usePgp", () => ({ usePgpKeys: () => ({ data: null }), useServerCapability: (cap: string) => cap === "demo" && h.demo }));
vi.mock("@/hooks/useIdentities", () => ({ useIdentities: () => ({ data: [] }) }));
vi.mock("@/hooks/useDisplayPreferences", () => ({ useDisplayPreferences: () => ({ data: { undo_send_delay: 5 } }) }));
vi.mock("@/hooks/useIsMobile", () => ({ useIsMobile: () => false }));
vi.mock("@/hooks/useAutocomplete", () => ({ useAutocomplete: () => ({ results: [] }) }));
vi.mock("@tanstack/react-query", () => ({ useQueryClient: () => ({ setQueryData: vi.fn() }) }));
vi.mock("next/dynamic", () => ({ default: () => () => <div data-testid="rich-text-editor" /> }));

import { ComposeDialog } from "../ComposeDialog";
import { useComposeStore } from "@/stores/useComposeStore";

function open() {
  act(() => useComposeStore.getState().openForward({ subject: "Fwd: Report", body: "", isHtml: false }));
  renderWithIntl(<ComposeDialog />);
  act(() => useComposeStore.setState({ isHtml: false }));
}

afterEach(() => {
  act(() => useComposeStore.getState().reset());
});

describe("Send while a forward's files are still coming", () => {
  it("waits for them", () => {
    open();
    act(() => useComposeStore.setState({ to: "bob@own.example", attachmentsLoading: 1 }));
    const send = screen.getByRole("button", { name: /^Send$/ });
    expect((send as HTMLButtonElement).disabled).toBe(true);
    act(() => useComposeStore.setState({ attachmentsLoading: 0 }));
    expect((send as HTMLButtonElement).disabled).toBe(false);
  });
});

describe("files dropped on compose", () => {
  it("each shows once it is on the server, also when a later one fails", () => {
    open();
    const files = [new File(["a"], "a.pdf"), new File(["b"], "b.pdf")];
    fireEvent.drop(screen.getByRole("dialog"), { dataTransfer: { files, types: ["Files"] } });
    expect(h.upload).toHaveBeenCalledTimes(1);
    const [vars] = h.upload.mock.calls[0] as [{ files: File[]; onUploaded?: (a: unknown[]) => void }];
    expect(vars.files).toEqual(files);
    // The first is up; the second then fails (the mutation's onError).
    act(() => vars.onUploaded?.([{ id: "u1", filename: "a.pdf", content_type: "application/pdf", size: 1 }]));
    expect(useComposeStore.getState().attachments).toEqual([{ id: "u1", filename: "a.pdf", contentType: "application/pdf", size: 1 }]);
  });
});
