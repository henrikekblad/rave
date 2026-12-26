import { describe, expect, it } from "vitest";
import { checkLink, isSuspicious, realTarget, sameSite, textHost } from "../linkCheck";
import type { LinkHost } from "@/types/generated/LinkHost";

/** A link as Rave's link proxy writes it. */
function proxied(url: string): string {
  const u = btoa(url).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  return `/api/link/abc123?u=${u}&exp=1&s=00`;
}

describe("linkCheck", () => {
  it("finds the target behind the link proxy", () => {
    expect(realTarget(proxied("https://example.net/a?b=1"))?.href).toBe("https://example.net/a?b=1");
    expect(realTarget("https://example.com/x")?.href).toBe("https://example.com/x");
    // Not the web: no target to show.
    expect(realTarget("mailto:bob@example.com")).toBeNull();
    expect(realTarget(proxied("javascript:alert(1)"))).toBeNull();
    // Another server's /api/link/ is just a link.
    expect(realTarget("https://other.example/api/link/x?u=aGk")?.hostname).toBe("other.example");
  });

  it("reads a domain or an address from a link's text", () => {
    expect(textHost("example.com")).toBe("example.com");
    expect(textHost(" https://www.Example.com/login?x=1 ")).toBe("www.example.com");
    expect(textHost("www.example.org.")).toBe("www.example.org");
    expect(textHost("Log in")).toBeNull();
    expect(textHost("Visit example.com today")).toBeNull();
    expect(textHost("bob@example.com")).toBeNull();
    expect(textHost("v1.2")).toBeNull();
  });

  it("tells the same site from another", () => {
    expect(sameSite("example.com", "www.example.com")).toBe(true);
    expect(sameSite("shop.example.com", "example.com")).toBe(true);
    expect(sameSite("mail.example.co.uk", "www.example.co.uk")).toBe(true);
    expect(sameSite("example.com", "example.net")).toBe(false);
    expect(sameSite("example.co.uk", "other.co.uk")).toBe(false);
  });

  it("flags a link that shows one domain and goes to another", () => {
    const v = checkLink(proxied("https://login.example.net/x"), "www.example.com")!;
    expect(v.textHost).toBe("www.example.com");
    expect(v.host).toBe("login.example.net");
    expect(v.shown).toBe("https://login.example.net/x");
    expect(isSuspicious(v)).toBe(true);
    // The same site, or a text that is no address: fine.
    expect(isSuspicious(checkLink("https://www.example.com/a", "example.com")!)).toBe(false);
    expect(isSuspicious(checkLink("https://tracker.example.net/c", "Read more")!)).toBe(false);
    expect(checkLink("#top", "top")).toBeNull();
  });

  it("shows international names decoded only when the server found them plain", () => {
    const hosts: LinkHost[] = [
      { host: "xn--bcher-kva.example", unicode: "bücher.example" },
      { host: "xn--pypal-4ve.com", unicode: "pаypal.com", warning: "homoglyph", like: "paypal.com" },
    ];
    expect(checkLink("https://bücher.example/a", "Bücher", hosts)!.shown).toBe("https://bücher.example/a");
    const bad = checkLink("https://pаypal.com/login", "PayPal", hosts)!;
    expect(bad.shownHost).toBe("xn--pypal-4ve.com");
    expect([bad.warning, bad.like]).toEqual(["homoglyph", "paypal.com"]);
    expect(isSuspicious(bad)).toBe(true);
    // Not judged by the server (mail decrypted here): punycode.
    expect(checkLink("https://bücher.example/a", "x")!.shownHost).toBe("xn--bcher-kva.example");
    // A text in Unicode that names the same host is no mismatch.
    expect(checkLink("https://xn--bcher-kva.example/", "bücher.example", hosts)!.textHost).toBeUndefined();
  });
});
