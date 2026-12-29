import { render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ShownTrackers } from "@/lib/blockedTrackers";
import type { BlockedTracker } from "@/types/generated/BlockedTracker";

vi.mock("@/stores/useUiStore", () => ({
  useUiStore: (selector: (state: unknown) => unknown) => selector({ theme: "light", effectiveAnimationMode: "off" }),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: (cap: string) => cap === "image_proxy" }));

import { EmailRenderer } from "../EmailRenderer";

const tracker: BlockedTracker = {
  url: "https://cdn.example.com/pixel/logo.png",
  host: "cdn.example.com",
  service: null,
  kind: "address",
  image: "/api/img/u/1/s/logo",
  shown: false,
  width: 200,
  height: 80,
};
const html = '<img src="/api/img/u/1/s/photo"><p>Hi<span data-blocked-tracker=0></span></p>';

describe("EmailRenderer: a blocked tracker shown", () => {
  it("neither loads the message again nor lets it load from the proxy while its images wait", () => {
    const view = (shown?: ShownTrackers) => (
      <EmailRenderer html={html} text={null} blockRemoteResources blockProxiedImages shownTrackers={shown} />
    );
    const { container, rerender } = render(view());
    const frame = container.querySelector("iframe")!;
    const before = frame.getAttribute("srcdoc")!;
    const csp = new DOMParser()
      .parseFromString(before, "text/html")
      .querySelector('meta[http-equiv="Content-Security-Policy"]')!
      .getAttribute("content")!;
    const sources = /img-src ([^;]*)/.exec(csp)![1].trim().split(/\s+/);
    expect(sources).toEqual(["data:", "cid:", `${window.location.origin}/api/inline/`]);

    // A new srcdoc or frame would lose the reader's zoom and place in the message.
    rerender(view(new Map([[0, tracker]])));
    expect(container.querySelector("iframe")).toBe(frame);
    expect(frame.getAttribute("srcdoc")).toBe(before);
  });
});
