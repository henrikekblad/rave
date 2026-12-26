import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { decryptSmimeMessage, isSignedSmime, SmimeEncryptedView } from "../ReadingPane/SmimeDecrypt";
import { withPartAfterSignature } from "@/lib/smime/__tests__/crafted";
import { readPkcs12 } from "@/lib/smime/pkcs12";
import { b64, sealKey, unb64 } from "@/lib/smime/seal";
import { BOB_P12, TO_ALICE, TO_BOB, TO_BOB_SIGNED, TO_BOB_SIGNED_OPAQUE, TO_BOB_SIGNED_SHA224 } from "@/lib/smime/__tests__/fixtures";
import type { MessageDetail } from "@/types/message";

const api = vi.hoisted(() => ({ bytes: vi.fn(), post: vi.fn(), postBytes: vi.fn(), get: vi.fn() }));
const identities = vi.hoisted(() => ({ list: [] as { id: string }[] }));
/** Changes what decrypting gives, to craft a message inside (null: as it came). */
const decrypted = vi.hoisted(() => ({ change: null as ((mime: Uint8Array<ArrayBuffer>) => Uint8Array<ArrayBuffer>) | null }));
vi.mock("@/lib/smime/decrypt", async (orig) => {
  const real = await orig<typeof import("@/lib/smime/decrypt")>();
  return {
    ...real,
    decryptEnvelope: async (...args: Parameters<typeof real.decryptEnvelope>) => {
      const mime = await real.decryptEnvelope(...args);
      return decrypted.change ? decrypted.change(mime) : mime;
    },
  };
});
vi.mock("@/lib/api", async (orig) => ({
  ...(await orig<typeof import("@/lib/api")>()),
  apiBytes: (path: string) => api.bytes(path),
  apiPost: (path: string, body: unknown) => api.post(path, body),
  apiPostBytes: (path: string, body: Blob) => api.postBytes(path, body),
  apiGet: (path: string) => api.get(path),
}));
vi.mock("@/hooks/useSmime", async (orig) => ({
  ...(await orig<typeof import("@/hooks/useSmime")>()),
  useSmimeIdentities: () => ({ data: identities.list }),
}));
// The renderer is the reading pane's own (an iframe); its input is what counts here.
vi.mock("../EmailRenderer", () => ({
  EmailRenderer: ({ text, html, blockRemoteResources, blockProxiedImages }: { text: string; html: string | null; blockRemoteResources?: boolean; blockProxiedImages?: boolean }) => (
    <div data-testid="renderer" data-blocked={`${!!blockRemoteResources}/${!!blockProxiedImages}`}>{html ?? text}</div>
  ),
}));

const message = { folder_id: "f1", uid: 7, from_address: "alice@example.com", email_theme: null } as unknown as MessageDetail;

/** Bob's certificate in Rave, its key sealed under "passphrase 1" (few rounds, for speed). */
async function bobRecord() {
  const bob = await readPkcs12(unb64(BOB_P12).buffer, "secret");
  return {
    id: "bob",
    certificate: b64(bob.certificate),
    chain: [],
    private_key_enc: await sealKey(bob.pkcs8, "passphrase 1", 1000),
  };
}

beforeEach(async () => {
  decrypted.change = null;
  api.bytes.mockReset();
  api.post.mockReset();
  api.postBytes.mockReset();
  api.get.mockReset();
  const record = await bobRecord();
  api.get.mockImplementation(async (path: string) => {
    if (path === "/smime/identities/bob") return record;
    throw new Error(`unexpected ${path}`);
  });
  api.bytes.mockResolvedValue({ bytes: unb64(TO_BOB).buffer, etag: null });
});

describe("isSignedSmime", () => {
  it("tells signed S/MIME from other MIME", () => {
    expect(isSignedSmime('Content-Type: multipart/signed; protocol="application/pkcs7-signature"; boundary=x\r\n\r\n')).toBe(true);
    expect(isSignedSmime("Content-Type: multipart/signed;\r\n protocol=\"application/x-pkcs7-signature\"\r\n\r\n")).toBe(true);
    expect(isSignedSmime("Content-Type: application/pkcs7-mime; smime-type=signed-data\r\n\r\n")).toBe(true);
    expect(isSignedSmime("Content-Type: application/pkcs7-mime; smime-type=enveloped-data\r\n\r\n")).toBe(false);
    expect(isSignedSmime('Content-Type: multipart/signed; protocol="application/pgp-signature"\r\n\r\n')).toBe(false);
    expect(isSignedSmime("Content-Type: text/plain\r\n\r\nContent-Type: multipart/signed")).toBe(false);
  });
});

describe("decryptSmimeMessage", () => {
  it("opens a message encrypted to one of the user's certificates", async () => {
    const opened = await decryptSmimeMessage(message, ["bob"], "passphrase 1");
    expect(opened.text).toContain("Hello, this is secret.");
    expect(opened.inner).toBeNull();
    expect(api.bytes).toHaveBeenCalledWith("/messages/f1/7/smime-envelope");
    expect(api.post).not.toHaveBeenCalled();
    expect(api.postBytes).not.toHaveBeenCalled();
  });

  it("has a signature inside checked by the server from its digest, never sending the message", async () => {
    api.bytes.mockResolvedValue({ bytes: unb64(TO_BOB_SIGNED).buffer, etag: null });
    const status = { kind: "signed", verdict: "unknown_issuer", signer: null, opaque: false, reason: null, signed_at: null, expired_on: null, revocation: null };
    api.post.mockResolvedValue(status);
    const opened = await decryptSmimeMessage(message, ["bob"], "passphrase 1");
    expect(api.post).toHaveBeenCalledWith("/messages/f1/7/smime-signature", expect.objectContaining({ digest_algorithm: "2.16.840.1.101.3.4.2.1", opaque: false }));
    expect(api.postBytes).not.toHaveBeenCalled();
    const sent = api.post.mock.calls[0][1] as Record<string, unknown>;
    expect(Object.keys(sent).sort()).toEqual(["digest", "digest_algorithm", "opaque", "signature"]);
    const signature = Array.from(unb64(sent.signature as string), (c) => String.fromCharCode(c)).join("");
    expect(signature).not.toContain("this is secret");
    expect(opened.inner).toEqual(status);
    expect(opened.text).toContain("Hello, this is secret.");
    expect(opened.attachments).toEqual([]);
  });

  it("shows an opaque signature's content, which stays here", async () => {
    api.bytes.mockResolvedValue({ bytes: unb64(TO_BOB_SIGNED_OPAQUE).buffer, etag: null });
    const status = { kind: "signed", verdict: "valid", signer: null, opaque: true, reason: null, signed_at: null, expired_on: null, revocation: null };
    api.post.mockResolvedValue(status);
    const opened = await decryptSmimeMessage(message, ["bob"], "passphrase 1");
    const sent = api.post.mock.calls[0][1] as { signature: string; opaque: boolean };
    expect(sent.opaque).toBe(true);
    expect(Array.from(unb64(sent.signature), (c) => String.fromCharCode(c)).join("")).not.toContain("this is secret");
    expect(opened.text).toContain("Hello, this is secret.");
    expect(opened.inner).toEqual(status);
  });

  it("says not checked when the signature cannot be readied or the server not asked", async () => {
    api.bytes.mockResolvedValue({ bytes: unb64(TO_BOB_SIGNED_SHA224).buffer, etag: null });
    let opened = await decryptSmimeMessage(message, ["bob"], "passphrase 1");
    expect(api.post).not.toHaveBeenCalled();
    expect(opened.inner?.verdict).toBe("not_checked");
    expect(opened.text).toContain("Hello, this is secret.");
    api.bytes.mockResolvedValue({ bytes: unb64(TO_BOB_SIGNED).buffer, etag: null });
    api.post.mockRejectedValue(new Error("offline"));
    opened = await decryptSmimeMessage(message, ["bob"], "passphrase 1");
    expect(opened.inner?.verdict).toBe("not_checked");
    expect(opened.text).toContain("Hello, this is secret.");
  });

  it("shows only the signed part, never valid, when a part was added after the signature", async () => {
    api.bytes.mockResolvedValue({ bytes: unb64(TO_BOB_SIGNED).buffer, etag: null });
    const signer = { subject: "CN=Alice", emails: ["alice@example.com"], issuer: "CN=CA", fingerprint: "AA", not_before: 0, not_after: 0 };
    api.post.mockResolvedValue({ kind: "signed", verdict: "valid", signer, opaque: false, reason: null, signed_at: 1, expired_on: null, revocation: null });
    for (const extra of [
      "Content-Type: text/html\r\n\r\n<p>Pay to the new account</p>",
      "Content-Type: application/pdf; name=invoice.pdf\r\nContent-Disposition: attachment; filename=invoice.pdf\r\n\r\n%PDF-1.4",
    ]) {
      decrypted.change = (mime) => withPartAfterSignature(mime, extra);
      const opened = await decryptSmimeMessage(message, ["bob"], "passphrase 1");
      expect(opened.text).toContain("Hello, this is secret.");
      expect(opened.html).toBeNull();
      expect(opened.attachments).toEqual([]);
      expect(opened.inner).toMatchObject({ verdict: "invalid", signer, reason: "the message has parts outside the signature" });
    }
  });

  it("says why it cannot", async () => {
    await expect(decryptSmimeMessage(message, ["bob"], "wrong")).rejects.toThrow("wrong-passphrase");
    api.bytes.mockResolvedValue({ bytes: unb64(TO_ALICE).buffer, etag: null });
    await expect(decryptSmimeMessage(message, ["bob"], "passphrase 1")).rejects.toThrow("not-for-you");
  });
});

describe("SmimeEncryptedView", () => {
  it("points to Settings without a certificate", () => {
    identities.list = [];
    render(<SmimeEncryptedView message={message} emailTheme="light" lightEmailsDark="dim" />);
    expect(screen.getByTestId("smime-encrypted").textContent).toMatch(/Settings → Security → S\/MIME certificates/);
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("decrypts with the passphrase and shows the message", async () => {
    identities.list = [{ id: "bob" }];
    render(<SmimeEncryptedView message={message} emailTheme="light" lightEmailsDark="dim" />);
    const input = screen.getByLabelText("Passphrase of your S/MIME key");
    fireEvent.change(input, { target: { value: "wrong" } });
    fireEvent.click(screen.getByRole("button", { name: "Decrypt" }));
    await waitFor(() => expect(screen.getByTestId("smime-decrypt-error").textContent).toBe("Wrong passphrase."));
    fireEvent.change(input, { target: { value: "passphrase 1" } });
    fireEvent.click(screen.getByRole("button", { name: "Decrypt" }));
    await waitFor(() => expect(screen.getByTestId("renderer").textContent).toContain("Hello, this is secret."));
    // Remote and proxied images held back: only the message's own inline parts load.
    expect(screen.getByTestId("renderer").dataset.blocked).toBe("true/true");
    expect(screen.getByTestId("smime-decrypted")).toBeTruthy();
  });
});
