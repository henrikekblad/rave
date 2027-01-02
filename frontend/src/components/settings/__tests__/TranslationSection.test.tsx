import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DisplayPreferences } from "@/hooks/useDisplayPreferences";
import type { TranslateInfo } from "@/lib/translate/engine";

const state = vi.hoisted(() => ({
  caps: new Set<string>(["translate"]),
  prefs: {} as Partial<DisplayPreferences>,
  info: null as TranslateInfo | null,
  mutate: vi.fn(),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: (cap: string) => state.caps.has(cap) }));
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useDisplayPreferences: () => ({ data: state.prefs }),
  useUpdateDisplayPreferences: () => ({ mutate: state.mutate, isPending: false }),
}));
vi.mock("@/hooks/useTranslate", () => ({ useTranslateInfo: () => ({ data: state.info }) }));

import { TranslationSection } from "../TranslationSection";

beforeEach(() => {
  state.caps = new Set(["translate"]);
  state.prefs = { translate_offer: true, translate_never: "de" };
  state.info = { engine: "bergamot", pairs: [{ from: "de", to: "en" }, { from: "fr", to: "en" }], engine_file: "e".repeat(64), engine_size: 1 };
  state.mutate.mockReset();
});

describe("TranslationSection", () => {
  it("switches the offer and edits the never list", () => {
    render(<TranslationSection />);
    expect(screen.getByText(/translated in your browser with Mozilla's language models/)).toBeTruthy();
    fireEvent.click(screen.getByRole("switch", { name: "Offer to translate messages" }));
    expect(state.mutate).toHaveBeenCalledWith({ translate_offer: false });

    expect(screen.getByTestId("translate-never-list").textContent).toContain("German");
    fireEvent.click(screen.getByRole("button", { name: "Remove German" }));
    expect(state.mutate).toHaveBeenLastCalledWith({ translate_never: "" });

    // Only languages that can be translated, and not already listed.
    const add = screen.getByRole("combobox", { name: "Add a language" }) as HTMLSelectElement;
    expect([...add.options].map((o) => o.value)).toEqual(["", "fr"]);
    fireEvent.change(add, { target: { value: "fr" } });
    expect(state.mutate).toHaveBeenLastCalledWith({ translate_never: "de,fr" });
  });

  it("says the server translates with LibreTranslate, and is not there without translation", () => {
    state.info = { ...state.info!, engine: "libretranslate" };
    const { unmount } = render(<TranslationSection />);
    expect(screen.getByText(/LibreTranslate/)).toBeTruthy();
    unmount();
    state.caps = new Set();
    const { container } = render(<TranslationSection />);
    expect(container.textContent).toBe("");
  });
});
