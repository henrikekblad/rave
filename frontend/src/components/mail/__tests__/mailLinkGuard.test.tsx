import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { answerConfirm } from "@/test/confirm";
import type { LinkHost } from "@/types/generated/LinkHost";

const { mockUiState } = vi.hoisted(() => ({
  mockUiState: { theme: "light" as const, effectiveAnimationMode: "off" as const },
}));
vi.mock("@/stores/useUiStore", () => ({
  useUiStore: (selector: (state: typeof mockUiState) => unknown) => selector(mockUiState),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: () => false }));

import { attachLinkGuard, type LinkHintState } from "../mailLinkGuard";
import { EmailRenderer } from "../EmailRenderer";

/** A link as Rave's link proxy writes it into HTML mail. */
function proxied(url: string): string {
  const u = btoa(url).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  return `/api/link/abc123?u=${u}&exp=1&s=00`;
}

function click(el: Element): MouseEvent {
  const e = new MouseEvent("click", { bubbles: true, cancelable: true });
  el.dispatchEvent(e);
  return e;
}

describe("mailLinkGuard", () => {
  let root: HTMLDivElement;
  const onHint = vi.fn<(h: LinkHintState | null) => void>();
  const onSuspicious = vi.fn();
  let detach: () => void;

  beforeEach(() => {
    root = document.createElement("div");
    root.innerHTML = `
      <a id="mismatch" href="${proxied("https://login.example.net/x")}">www.example.com</a>
      <a id="fine" href="${proxied("https://www.example.com/news")}">example.com</a>
      <a id="plain" href="https://tracker.example.org/c"><b>Read more</b></a>
      <a id="mail" href="mailto:bob@example.com">bob@example.com</a>`;
    document.body.appendChild(root);
    onHint.mockClear();
    onSuspicious.mockClear();
    detach = attachLinkGuard(root, { hosts: () => undefined, onHint, onSuspicious });
  });
  afterEach(() => {
    detach();
    root.remove();
    vi.useRealTimers();
  });

  it("shows where a link really goes on hover", () => {
    fireEvent.mouseOver(root.querySelector("#plain b")!);
    expect(onHint).toHaveBeenLastCalledWith(expect.objectContaining({ verdict: expect.objectContaining({ shown: "https://tracker.example.org/c" }), pinned: false }));
    // Moving inside the link keeps it; leaving hides it.
    fireEvent.mouseOut(root.querySelector("#plain b")!, { relatedTarget: root.querySelector("#plain") });
    expect(onHint).toHaveBeenCalledTimes(1);
    fireEvent.mouseOut(root.querySelector("#plain")!, { relatedTarget: root });
    expect(onHint).toHaveBeenLastCalledWith(null);
    // Behind the link proxy: the real target, not the proxy's address.
    fireEvent.mouseOver(root.querySelector("#fine")!);
    expect(onHint.mock.lastCall?.[0]?.verdict.shown).toBe("https://www.example.com/news");
  });

  it("shows it on a long press, and the tap that ends it opens nothing", () => {
    vi.useFakeTimers();
    const link = root.querySelector("#mismatch")!;
    fireEvent.touchStart(link, { touches: [{ clientX: 5, clientY: 5 }] });
    act(() => vi.advanceTimersByTime(600));
    expect(onHint).toHaveBeenLastCalledWith(expect.objectContaining({ pinned: true, verdict: expect.objectContaining({ textHost: "www.example.com" }) }));
    fireEvent.touchEnd(link);
    expect(click(link).defaultPrevented).toBe(true);
    expect(onSuspicious).not.toHaveBeenCalled();
    // The next touch hides it.
    fireEvent.touchStart(root, { touches: [{ clientX: 1, clientY: 1 }] });
    expect(onHint).toHaveBeenLastCalledWith(null);
  });

  it("asks before a link that shows another domain opens", () => {
    const e = click(root.querySelector("#mismatch")!);
    expect(e.defaultPrevented).toBe(true);
    expect(onSuspicious).toHaveBeenCalledWith(expect.objectContaining({ textHost: "www.example.com", host: "login.example.net" }), expect.any(Function));
    // The same site, a text that is no address, an address: no question.
    for (const id of ["#fine", "#plain", "#mail"]) expect(click(root.querySelector(id)!).defaultPrevented).toBe(false);
    expect(onSuspicious).toHaveBeenCalledTimes(1);
  });
});

describe("EmailRenderer: suspicious links", () => {
  const hosts: LinkHost[] = [{ host: "xn--pypal-4ve.com", unicode: "pаypal.com", warning: "homoglyph", like: "paypal.com" }];
  let open: ReturnType<typeof vi.spyOn>;
  beforeEach(() => {
    if (!window.matchMedia) {
      Object.defineProperty(window, "matchMedia", {
        writable: true,
        value: vi.fn().mockImplementation(() => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() })),
      });
    }
    open = vi.spyOn(window, "open").mockImplementation(() => null);
  });
  afterEach(() => open.mockRestore());

  it("shows a look-alike host in punycode and asks before it opens", async () => {
    render(<EmailRenderer html={null} text={"Log in at https://pаypal.com/login now"} linkHosts={hosts} />);
    const link = screen.getByRole("link", { name: "https://pаypal.com/login" });
    fireEvent.mouseOver(link);
    const hint = screen.getByTestId("link-hint");
    expect(hint.textContent).toContain("https://xn--pypal-4ve.com/login");
    expect(hint.textContent).toContain("xn--pypal-4ve.com is written to look like paypal.com");

    expect(click(link).defaultPrevented).toBe(true);
    expect(await answerConfirm("Cancel")).toContain("xn--pypal-4ve.com is written to look like paypal.com");
    expect(open).not.toHaveBeenCalled();
    click(link);
    await answerConfirm("Open anyway");
    expect(open).toHaveBeenCalledWith("https://xn--pypal-4ve.com/login", "_blank", "noopener,noreferrer");
  });
});
