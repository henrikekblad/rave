import { fireEvent, render, screen } from "@testing-library/react";
import { act, useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { useUiStore } from "@/stores/useUiStore";
import { MotionProvider } from "../MotionProvider";

describe("MotionProvider", () => {
  afterEach(() => {
    act(() => useUiStore.setState({ storedAnimationMode: null }));
    delete document.documentElement.dataset.motion;
  });

  it("marks the page when animations are off, so CSS animations and transitions stop too", () => {
    act(() => useUiStore.setState({ storedAnimationMode: "off" }));
    render(<MotionProvider>content</MotionProvider>);
    expect(document.documentElement.dataset.motion).toBe("off");

    act(() => useUiStore.setState({ storedAnimationMode: "medium" }));
    expect(document.documentElement.dataset.motion).toBeUndefined();
  });

  it("keeps what is on the page when Off is turned on or off", () => {
    function Counter() {
      const [n, setN] = useState(0);
      return <button onClick={() => setN(n + 1)}>clicked {n}</button>;
    }
    render(
      <MotionProvider>
        <Counter />
      </MotionProvider>,
    );
    fireEvent.click(screen.getByRole("button"));
    act(() => useUiStore.setState({ storedAnimationMode: "off" }));
    act(() => useUiStore.setState({ storedAnimationMode: "medium" }));
    expect(screen.getByRole("button").textContent).toBe("clicked 1");
  });
});
