import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import type { DisplayPreferences } from "@/hooks/useDisplayPreferences";
import type { TranslateInfo, Translator } from "@/lib/translate/engine";

const state = vi.hoisted(() => ({
  caps: new Set<string>(["translate"]),
  prefs: { translate_offer: true, translate_never: "" } as Partial<DisplayPreferences>,
  info: null as TranslateInfo | null,
  mutate: vi.fn(),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: (cap: string) => state.caps.has(cap) }));
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useDisplayPreferences: () => ({ data: state.prefs }),
  useUpdateDisplayPreferences: () => ({ mutate: state.mutate, isPending: false }),
}));
vi.mock("@/hooks/useTranslate", () => ({ useTranslateInfo: (enabled: boolean) => ({ data: enabled ? state.info : undefined }) }));
const engine = vi.hoisted(() => ({ bergamot: vi.fn(), libre: vi.fn() }));
vi.mock("@/lib/translate/engine", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/translate/engine")>()),
  bergamotTranslator: engine.bergamot,
  libreTranslator: engine.libre,
}));
const toast = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn() }));
vi.mock("sonner", () => ({ toast }));

import { TranslatableBody } from "../ReadingPane/TranslateBar";
import { TranslateError } from "@/lib/translate/engine";

const GERMAN =
  '<p>Hallo Anna, ich habe die Unterlagen für das Treffen <a href="https://example.com/docs">nicht bekommen</a>. Kannst du sie mir bitte noch einmal schicken? Mit freundlichen Grüßen, Bob</p>';
const ENGLISH = "<p>Hi Bob, thank you for the update. I will send you the report by Friday, and we can talk about the plan next week.</p>";

/** Upper-cases the text, keeps the placeholders. */
const upper: Translator = {
  batchChars: 10_000,
  batchTexts: 50,
  translate: async (texts) => texts.map((t) => t.replace(/(^|>)([^<]*)/g, (_m, a: string, b: string) => a + b.toUpperCase())),
};

function show(html: string, props: { localOnly?: boolean } = {}) {
  return render(
    <TranslatableBody html={html} text={null} {...props}>
      {(body) => <div data-testid="body" dangerouslySetInnerHTML={{ __html: body.html ?? "" }} />}
    </TranslatableBody>,
  );
}

beforeEach(() => {
  state.caps = new Set(["translate"]);
  state.prefs = { translate_offer: true, translate_never: "" };
  state.info = { engine: "bergamot", pairs: [{ from: "de", to: "en" }, { from: "en", to: "de" }, { from: "en", to: "sv" }], engine_file: "e".repeat(64), engine_size: 100 };
  state.mutate.mockReset();
  engine.bergamot.mockReset();
  engine.libre.mockReset();
});

describe("TranslatableBody", () => {
  it("offers to translate a message in another language than the interface's", () => {
    show(GERMAN);
    expect(screen.getByRole("button", { name: "Translate from German" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Never for German" })).toBeTruthy();
  });

  it("offers nothing for the interface's language, a language never offered, with the offer off or without the server", () => {
    const offered = (html: string) => {
      const { unmount } = show(html);
      const bar = screen.queryByTestId("translate-bar") !== null;
      unmount();
      return bar;
    };
    expect(offered(GERMAN)).toBe(true);
    expect(offered(ENGLISH)).toBe(false);
    state.prefs = { translate_offer: true, translate_never: "de,fr" };
    expect(offered(GERMAN)).toBe(false);
    state.prefs = { translate_offer: false, translate_never: "" };
    expect(offered(GERMAN)).toBe(false);
    state.prefs = { translate_offer: true, translate_never: "" };
    state.caps = new Set();
    expect(offered(GERMAN)).toBe(false);
    // No model from German.
    state.caps = new Set(["translate"]);
    state.info = { ...state.info!, pairs: [{ from: "en", to: "de" }] };
    expect(offered(GERMAN)).toBe(false);
  });

  it("translates block by block, keeping the links, and switches back to the original", async () => {
    let progress: (loaded: number, total: number) => void = () => {};
    let ready: (t: Translator) => void = () => {};
    engine.bergamot.mockImplementation((_info, _path, onProgress) => {
      progress = onProgress;
      return new Promise((resolve) => (ready = resolve));
    });
    show(GERMAN);
    fireEvent.click(screen.getByRole("button", { name: "Translate from German" }));
    expect(screen.getByRole("status").textContent).toBe("Preparing the translation…");
    expect(engine.bergamot.mock.calls[0][1]).toEqual([{ from: "de", to: "en" }]);
    act(() => progress(40, 100));
    expect(screen.getByTestId("translate-progress").textContent).toBe("Downloading the language model… 40%");
    await act(async () => ready(upper));
    await waitFor(() => expect(screen.getByText("Translated from German")).toBeTruthy());
    const body = screen.getByTestId("body");
    expect(body.textContent).toContain("HALLO ANNA");
    expect(body.querySelector("a")?.getAttribute("href")).toBe("https://example.com/docs");
    expect(body.querySelector("a")?.textContent).toBe("NICHT BEKOMMEN");

    fireEvent.click(screen.getByRole("button", { name: "Show original" }));
    expect(screen.getByTestId("body").textContent).toContain("Hallo Anna");
    expect(screen.getByText("Original in German")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Show translation" }));
    expect(screen.getByTestId("body").textContent).toContain("HALLO ANNA");
  });

  it("goes through English for a pair without its own model", async () => {
    engine.bergamot.mockResolvedValue(upper);
    renderWithIntl(
      <TranslatableBody html={GERMAN} text={null}>
        {(body) => <div data-testid="body">{body.html}</div>}
      </TranslatableBody>,
      { locale: "sv" },
    );
    fireEvent.click(screen.getByRole("button", { name: "Översätt från tyska" }));
    await waitFor(() => expect(engine.bergamot).toHaveBeenCalled());
    expect(engine.bergamot.mock.calls[0][1]).toEqual([
      { from: "de", to: "en" },
      { from: "en", to: "sv" },
    ]);
  });

  it("says what failed and tries again", async () => {
    engine.bergamot.mockRejectedValueOnce(new TranslateError("unavailable")).mockResolvedValueOnce(upper);
    show(GERMAN);
    fireEvent.click(screen.getByRole("button", { name: "Translate from German" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toBe("The language model could not be downloaded. Try again later."));
    expect(screen.getByTestId("body").textContent).toContain("Hallo Anna");
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(screen.getByText("Translated from German")).toBeTruthy());
  });

  it("the engine failing in the browser is told apart", async () => {
    engine.bergamot.mockResolvedValue({ ...upper, translate: async () => Promise.reject(new TranslateError("engine", "out of memory")) });
    show(GERMAN);
    fireEvent.click(screen.getByRole("button", { name: "Translate from German" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toBe("The translation engine could not run in this browser."));
  });

  it("never offers the language again when asked", () => {
    state.prefs = { translate_offer: true, translate_never: "fr" };
    show(GERMAN);
    fireEvent.click(screen.getByRole("button", { name: "Never for German" }));
    expect(state.mutate).toHaveBeenCalledWith({ translate_never: "de,fr" }, expect.anything());
  });

  it("closes the offer for this message", () => {
    show(GERMAN);
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByTestId("translate-bar")).toBeNull();
  });

  it("sends the blocks to the server's LibreTranslate, but never a message decrypted here", async () => {
    state.info = { engine: "libretranslate", pairs: [{ from: "de", to: "en" }], engine_file: null, engine_size: null };
    engine.libre.mockReturnValue(upper);
    const { unmount } = show(GERMAN);
    fireEvent.click(screen.getByRole("button", { name: "Translate from German" }));
    await waitFor(() => expect(screen.getByText("Translated from German")).toBeTruthy());
    expect(engine.libre).toHaveBeenCalledWith("de", "en");
    expect(engine.bergamot).not.toHaveBeenCalled();
    unmount();
    show(GERMAN, { localOnly: true });
    expect(screen.queryByTestId("translate-bar")).toBeNull();
  });
});
