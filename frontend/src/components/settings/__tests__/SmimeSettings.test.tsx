import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { SmimeCertificatesSection } from "../SmimeSettings";
import { unsealKey, unb64 } from "@/lib/smime/seal";
import { BOB_CERT, BOB_P12 } from "@/lib/smime/__tests__/fixtures";

const store = vi.hoisted(() => vi.fn());
vi.mock("@/hooks/useSmime", () => ({
  useSmimeIdentities: () => ({
    data: [
      {
        id: "c1",
        identity_id: null,
        fingerprint: "AB:CD",
        emails: ["bob@example.com"],
        subject: "CN=Bob Example",
        issuer: "CN=Example CA",
        serial: "01",
        not_before: 1_700_000_000,
        not_after: 4_000_000_000,
        created_at: 1_764_000_000,
      },
    ],
    isLoading: false,
  }),
  useStoreSmimeIdentity: () => ({ mutateAsync: store, isPending: false }),
  useDeleteSmimeIdentity: () => ({ mutateAsync: vi.fn(), isPending: false }),
}));

describe("SmimeCertificatesSection", () => {
  it("lists the certificates", () => {
    render(<SmimeCertificatesSection />);
    expect(screen.getByText("bob@example.com")).toBeDefined();
    expect(screen.getByText(/^Valid until /)).toBeDefined();
  });

  it("is in Swedish", () => {
    renderWithIntl(<SmimeCertificatesSection />, { locale: "sv" });
    expect(screen.getByText("Dina certifikat")).toBeDefined();
    expect(screen.getByRole("button", { name: "Importera certifikat" })).toBeDefined();
  });

  it("imports a .p12 with its key sealed under the passphrase chosen", async () => {
    render(<SmimeCertificatesSection />);
    fireEvent.click(screen.getByRole("button", { name: "Import certificate" }));
    const file = new File([unb64(BOB_P12)], "bob.p12", { type: "application/x-pkcs12" });
    fireEvent.change(screen.getByTestId("smime-p12-input"), { target: { files: [file] } });
    fireEvent.change(screen.getByLabelText("The file's password"), { target: { value: "secret" } });
    fireEvent.change(screen.getByLabelText("Passphrase in Rave"), { target: { value: "a long passphrase" } });
    fireEvent.change(screen.getByLabelText("Repeat the passphrase"), { target: { value: "a long passphrase" } });
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    await waitFor(() => expect(store).toHaveBeenCalledTimes(1), { timeout: 10_000 });
    const sent = store.mock.calls[0][0];
    expect(sent.certificate).toBe(BOB_CERT);
    expect(sent.chain).toEqual([]);
    expect(sent.private_key_enc).not.toContain("PRIVATE KEY");
    // What the server gets opens with the passphrase, to the key.
    const key = await unsealKey(sent.private_key_enc, "a long passphrase");
    expect(key[0]).toBe(0x30);
  }, 20_000);
});
