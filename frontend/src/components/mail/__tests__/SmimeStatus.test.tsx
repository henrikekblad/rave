import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SmimeBanner, verdictTone } from "../ReadingPane/SmimeStatus";
import { isSmimePart } from "@/lib/smime";
import type { SmimeStatus } from "@/types/generated/SmimeStatus";

const signer = {
  subject: "CN=Alice Example, O=Example Ltd, C=SE",
  issuer: "CN=Example Mail CA, O=Example Ltd, C=SE",
  emails: ["alice@example.com"],
  not_before: 1_767_225_600,
  not_after: 1_798_761_600,
  fingerprint: "AB:CD:EF",
  serial: "1A2B",
};

function signed(verdict: SmimeStatus["verdict"], extra: Partial<SmimeStatus> = {}): SmimeStatus {
  return { kind: "signed", verdict, signer, opaque: false, reason: null, signed_at: null, expired_on: null, revocation: null, ...extra };
}

function banner(smime_status: SmimeStatus | undefined, from_address = "alice@example.com") {
  return render(<SmimeBanner message={{ smime_status, from_address }} />);
}

describe("SmimeBanner", () => {
  it("names the signer of a valid signature and shows the certificate on click", () => {
    banner(signed("valid"));
    const badge = screen.getByTestId("smime-signed");
    expect(badge.getAttribute("data-verdict")).toBe("valid");
    expect(badge.textContent).toBe("Signed with S/MIME by alice@example.com");
    fireEvent.click(badge);
    const details = screen.getByTestId("smime-details");
    expect(details.textContent).toContain("CN=Alice Example, O=Example Ltd, C=SE");
    expect(details.textContent).toContain("CN=Example Mail CA");
    expect(details.textContent).toContain("AB:CD:EF");
    expect(details.textContent).toContain("Revocation");
    expect(details.textContent).toContain("Not checked");
  });

  it("keeps a signature made before the certificate expired valid, with a note", () => {
    banner(signed("valid", { signed_at: 1_780_000_000, expired_on: 1_798_761_600 }));
    const badge = screen.getByTestId("smime-signed");
    expect(badge.getAttribute("data-verdict")).toBe("valid");
    expect(badge.textContent).toMatch(/^Signed with S\/MIME by alice@example\.com/);
    expect(badge.textContent).toMatch(/Certificate expired on .+ \(valid when signed\)/);
    fireEvent.click(badge);
    expect(screen.getByTestId("smime-expired-since").textContent).toMatch(/valid when signed/);
    expect(screen.getByTestId("smime-details").textContent).toContain("Signed");
  });

  it("says what is wrong with the others", () => {
    const cases: [SmimeStatus["verdict"], RegExp][] = [
      ["invalid", /changed after it was signed/],
      ["unknown_issuer", /not from an authority this server trusts/],
      ["expired", /has expired or is not valid yet/],
      ["address_mismatch", /alice@example\.com, not by the sender mallory@example\.com/],
      ["not_checked", /could not be checked/],
    ];
    for (const [verdict, text] of cases) {
      const { unmount } = banner(signed(verdict), "mallory@example.com");
      expect(screen.getByTestId("smime-signed").textContent).toMatch(text);
      unmount();
    }
  });

  it("says a mailing list or forwarder may have changed an invalid one, and only then", () => {
    const { unmount } = banner(signed("invalid"));
    expect(screen.getByTestId("smime-invalid-hint").textContent).toMatch(/mailing list or forwarding service/);
    unmount();
    banner(signed("unknown_issuer"));
    expect(screen.queryByTestId("smime-invalid-hint")).toBeNull();
  });

  it("says a revoked certificate made it invalid, when and why, without the mailing list hint", () => {
    const revocation = {
      state: "revoked" as const,
      source: "fetched" as const,
      list_issued: 1_790_000_000,
      revoked_at: 1_789_000_000,
      revoked_reason: "key_compromise",
      issuer_revoked: false,
      unknown: null,
    };
    banner(signed("invalid", { reason: "certificate revoked", revocation }));
    const badge = screen.getByTestId("smime-signed");
    expect(badge.getAttribute("data-verdict")).toBe("invalid");
    expect(badge.textContent).toMatch(/certificate of alice@example\.com has been revoked/);
    expect(screen.queryByTestId("smime-invalid-hint")).toBeNull();
    fireEvent.click(badge);
    const row = screen.getByTestId("smime-revocation");
    expect(row.getAttribute("data-state")).toBe("revoked");
    expect(row.textContent).toMatch(/^Revoked on .+: the key was compromised$/);
  });

  it("names a revoked issuer, and an unknown reason not at all", () => {
    const revocation = { state: "revoked" as const, source: "signature" as const, list_issued: 1, revoked_at: null, revoked_reason: "something_new", issuer_revoked: true, unknown: null };
    banner(signed("invalid", { revocation }));
    fireEvent.click(screen.getByTestId("smime-signed"));
    expect(screen.getByTestId("smime-revocation").textContent).toBe("The issuing authority's certificate was revoked");
  });

  it("shows a list that does not name the certificate, and why one was not checked", () => {
    const base = { source: null, list_issued: null, revoked_at: null, revoked_reason: null, issuer_revoked: false };
    const cases: [SmimeStatus["revocation"], RegExp][] = [
      [{ ...base, state: "good", source: "fetched", list_issued: 1_790_000_000, unknown: null }, /^Not revoked \(list of .+\)$/],
      [{ ...base, state: "unknown", unknown: "pending" }, /fetches the authority's list in the background/],
      [{ ...base, state: "unknown", unknown: "stale" }, /out of date/],
      [{ ...base, state: "unknown", unknown: "unusable" }, /could not be used/],
      [{ ...base, state: "unknown", unknown: "no_list" }, /names no list/],
      [null, /^Not checked$/],
    ];
    for (const [revocation, text] of cases) {
      const { unmount } = banner(signed("valid", { revocation }));
      fireEvent.click(screen.getByTestId("smime-signed"));
      expect(screen.getByTestId("smime-revocation").textContent).toMatch(text);
      unmount();
    }
  });

  it("shows the reason when the signature carries no certificate", () => {
    banner(signed("invalid", { signer: null, reason: "signature too large" }));
    fireEvent.click(screen.getByTestId("smime-signed"));
    expect(screen.getByTestId("smime-details").textContent).toContain("signature too large");
  });

  it("leaves an encrypted message to the decrypt view", () => {
    const { container } = banner({ kind: "encrypted", verdict: null, signer: null, opaque: true, reason: null, signed_at: null, expired_on: null, revocation: null });
    expect(container.innerHTML).toBe("");
  });

  it("is not there for other mail", () => {
    const { container } = banner(undefined);
    expect(container.innerHTML).toBe("");
  });

  it("colours by verdict", () => {
    expect(verdictTone("valid")).toBe("good");
    expect(verdictTone("invalid")).toBe("bad");
    expect(verdictTone("expired")).toBe("warn");
    expect(verdictTone("not_checked")).toBe("neutral");
  });
});

describe("isSmimePart", () => {
  const p7s = { content_type: "application/pkcs7-signature" };
  const p7m = { content_type: "application/x-pkcs7-mime; smime-type=enveloped-data" };
  const pdf = { content_type: "application/pdf" };
  it("hides the signature of a signed message and the blob of an encrypted one", () => {
    expect(isSmimePart(p7s, signed("valid"))).toBe(true);
    expect(isSmimePart(pdf, signed("valid"))).toBe(false);
    const encrypted: SmimeStatus = { kind: "encrypted", verdict: null, signer: null, opaque: true, reason: null, signed_at: null, expired_on: null, revocation: null };
    expect(isSmimePart(p7m, encrypted)).toBe(true);
    expect(isSmimePart(p7s, encrypted)).toBe(false);
  });
  it("hides nothing in other mail", () => {
    expect(isSmimePart(p7s, undefined)).toBe(false);
    expect(isSmimePart(p7s, null)).toBe(false);
  });
});
