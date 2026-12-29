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
  width: 200,
  height: 80,
};
const html = '<img src="/api/img/u/1/s/photo"><p>Hi<span data-blocked-tracker=0></span></p>';

/** What the message's frame may load images from while they wait for Show images. */
function imageSources(shown?: ShownTrackers): string[] {
  const { container } = render(<EmailRenderer html={html} text={null} blockRemoteResources blockProxiedImages shownTrackers={shown} />);
  const doc = new DOMParser().parseFromString(container.querySelector("iframe")!.getAttribute("srcdoc")!, "text/html");
  const csp = doc.querySelector('meta[http-equiv="Content-Security-Policy"]')!.getAttribute("content")!;
  return /img-src ([^;]*)/.exec(csp)![1].trim().split(/\s+/);
}

describe("EmailRenderer: a blocked tracker shown", () => {
  it("allows that image alone while the message's images wait for Show images", () => {
    const before = imageSources();
    expect(before.some((source) => source.includes("/api/img/"))).toBe(false);
    expect(before).not.toContain(window.location.origin);
    expect(imageSources(new Map([[0, tracker]]))).toEqual(
      expect.arrayContaining([...before, `${window.location.origin}/api/img/u/1/s/logo`]),
    );
    expect(imageSources(new Map([[0, tracker]]))).toHaveLength(before.length + 1);
  });
});
