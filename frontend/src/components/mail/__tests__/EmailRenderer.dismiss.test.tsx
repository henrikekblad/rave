import { act, fireEvent, render, screen } from "@testing-library/react";
import { Popover } from "radix-ui";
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

  // A left press makes Radix's popover wait for the click that follows; with
  // only the press passed on, it stayed open (the click stayed in the frame).
  it("closes a popover beside the message", async () => {
    const { container } = render(
      <>
        <Popover.Root defaultOpen>
          <Popover.Trigger>Sender check</Popover.Trigger>
          <Popover.Portal>
            <Popover.Content>Checked</Popover.Content>
          </Popover.Portal>
        </Popover.Root>
        <EmailRenderer html="<p>Hi</p>" text={null} />
      </>,
    );
    const iframe = container.querySelector("iframe")!;
    fireEvent.load(iframe);
    // The popover listens for outside presses from the next tick on.
    await act(() => new Promise((r) => setTimeout(r, 0)));
    expect(screen.getByText("Checked")).toBeTruthy();

    const body = iframe.contentDocument!.body;
    act(() => {
      fireEvent.pointerDown(body, { button: 0 });
      fireEvent.click(body);
    });
    await act(() => new Promise((r) => setTimeout(r, 0)));

    expect(screen.queryByText("Checked")).toBeNull();
  });

  it("sends no click to the elements around the message", () => {
    const onClick = vi.fn();
    const { container } = render(
      <div onClick={onClick}>
        <EmailRenderer html="<p>Hi</p>" text={null} />
      </div>,
    );
    const iframe = container.querySelector("iframe")!;
    fireEvent.load(iframe);
    fireEvent.click(iframe.contentDocument!.body);
    expect(onClick).not.toHaveBeenCalled();
  });
});
