import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";

const PART = 'Content-Type: multipart/alternative; boundary="ALT"\r\n\r\n--ALT\r\n...';

const h = vi.hoisted(() => ({
  enqueue: vi.fn(),
  fetchPgpBody: vi.fn(),
  sign: vi.fn(),
  encrypt: vi.fn(),
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn(), info: vi.fn(), dismiss: vi.fn() }),
}));

vi.mock("sonner", () => ({ toast: h.toast }));
vi.mock("@/hooks/useCompose", () => {
  const m = () => ({ isPending: false, mutate: vi.fn(), mutateAsync: vi.fn() });
  return {
    useEnqueueOutbox: () => ({ isPending: false, mutate: h.enqueue }),
    useCancelOutbox: m,
    useSaveDraft: m,
    useUploadAttachment: m,
    useDeleteAttachment: m,
    useDeleteDraft: m,
    fetchPgpBody: h.fetchPgpBody,
  };
});
vi.mock("@/hooks/usePgp", () => ({
  usePgpKeys: () => ({ data: [{ id: 1, public_key: "MY-PUBLIC-KEY" }] }),
  useServerCapability: (name: string) => name === "pgp",
}));
vi.mock("@/lib/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api")>()),
  apiGet: vi.fn(async () => ({ private_key_enc: "MY-PRIVATE-KEY" })),
}));
vi.mock("@/lib/pgp/client", () => ({ signContent: h.sign, encryptMessage: h.encrypt }));
vi.mock("@/lib/pgp/wkd", () => ({ lookupWkd: vi.fn(async () => "BOB-PUBLIC-KEY") }));
vi.mock("@/hooks/useIdentities", () => ({ useIdentities: () => ({ data: [] }) }));
vi.mock("@/hooks/useDisplayPreferences", () => ({ useDisplayPreferences: () => ({ data: { undo_send_delay: 5 } }) }));
vi.mock("@/hooks/useIsMobile", () => ({ useIsMobile: () => false }));
vi.mock("@/hooks/useAutocomplete", () => ({ useAutocomplete: () => ({ results: [] }) }));
vi.mock("@tanstack/react-query", () => ({ useQueryClient: () => ({ setQueryData: vi.fn() }) }));
vi.mock("next/dynamic", () => ({ default: () => () => <div data-testid="rich-text-editor" /> }));

import { ComposeDialog } from "../ComposeDialog";
import { useComposeStore } from "@/stores/useComposeStore";

async function flush() {
  for (let i = 0; i < 10; i++) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

async function sendWith(mode: "sign" | "encrypt") {
  act(() => useComposeStore.getState().openCompose());
  renderWithIntl(<ComposeDialog />);
  act(() =>
    useComposeStore.setState({ to: "bob@example.com", subject: "Hello", body: "Some text", isHtml: false, pgpMode: mode }),
  );
  fireEvent.click(screen.getByRole("button", { name: /^Send$/ }));
  fireEvent.change(screen.getByPlaceholderText("Key passphrase"), { target: { value: "secret" } });
  fireEvent.click(screen.getByRole("button", { name: mode === "sign" ? "Sign & Send" : "Encrypt & Send" }));
  // Done: queued, or the message open again after a failure.
  await waitFor(() => expect(h.enqueue.mock.calls.length + h.toast.error.mock.calls.length).toBeGreaterThan(0));
  await flush();
}

beforeEach(() => {
  for (const f of [h.enqueue, h.fetchPgpBody, h.sign, h.encrypt, h.toast.error]) f.mockReset();
  h.fetchPgpBody.mockResolvedValue({ part: PART });
  h.sign.mockResolvedValue({ signature: "SIGNATURE", micalg: "pgp-sha512" });
  h.encrypt.mockResolvedValue({ ciphertext: "CIPHERTEXT" });
});

afterEach(() => act(() => useComposeStore.getState().reset()));

describe("OpenPGP sends the whole body (text, HTML, attachments), as the server builds it", () => {
  it("signs the body the server gives and sends it with the signature", async () => {
    await sendWith("sign");
    expect(h.fetchPgpBody).toHaveBeenCalledWith(expect.objectContaining({ to: "bob@example.com", body: "Some text" }));
    expect(h.sign).toHaveBeenCalledWith({ privateKeyArmored: "MY-PRIVATE-KEY", passphrase: "secret", part: PART });
    expect(h.enqueue).toHaveBeenCalledTimes(1);
    expect(h.enqueue.mock.calls[0][0].pgp).toEqual({
      mode: "sign",
      signature: "SIGNATURE",
      ciphertext: null,
      micalg: "pgp-sha512",
      signed_part: PART,
    });
  });

  it("encrypts that body for the recipients and the sender", async () => {
    await sendWith("encrypt");
    expect(h.encrypt).toHaveBeenCalledWith(
      expect.objectContaining({ content: PART, publicKeyArmoreds: ["MY-PUBLIC-KEY", "BOB-PUBLIC-KEY"] }),
    );
    expect(h.enqueue.mock.calls[0][0].pgp).toMatchObject({ mode: "encrypt", ciphertext: "CIPHERTEXT" });
  });

  it("a failure sends nothing, says why and opens the message again", async () => {
    h.sign.mockRejectedValue(new Error("Incorrect key passphrase"));
    await sendWith("sign");
    expect(h.enqueue).not.toHaveBeenCalled();
    expect(h.toast.error).toHaveBeenCalledWith("Incorrect key passphrase");
    expect(useComposeStore.getState().isOpen).toBe(true);
  });
});
