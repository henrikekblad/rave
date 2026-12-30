import { render } from "@testing-library/react";
import { act } from "react";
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
});
