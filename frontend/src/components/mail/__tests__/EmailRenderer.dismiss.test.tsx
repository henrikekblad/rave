import { fireEvent, render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

vi.mock("@/stores/useUiStore", () => ({
  useUiStore: (selector: (state: unknown) => unknown) => selector({ theme: "light", effectiveAnimationMode: "off" }),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: () => false }));

import { EmailRenderer } from "../EmailRenderer";

describe("EmailRenderer: a press in the message", () => {
  // Popovers and menus (Radix) close on a pointerdown in this document
  // outside them; one in the frame never reaches it by itself.
  it("is a press on the frame in the window around it", () => {
    const { container } = render(<EmailRenderer html="<p>Hi</p>" text={null} />);
    const iframe = container.querySelector("iframe")!;
    fireEvent.load(iframe);
    const targets: EventTarget[] = [];
    const listen = (e: Event) => targets.push(e.target!);
    document.addEventListener("pointerdown", listen);

    fireEvent.pointerDown(iframe.contentDocument!.body);

    document.removeEventListener("pointerdown", listen);
    expect(targets.length).toBeGreaterThan(0);
    expect(targets.every((t) => t === iframe)).toBe(true);
  });
});
