import { fireEvent, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { ReadingSettings } from "../ReadingSettings";
import { ChangePasswordCard } from "../ChangePasswordCard";
import { useUiStore } from "@/stores/useUiStore";

const updatePrefs = vi.fn();
const { quickFilters } = vi.hoisted(() => ({ quickFilters: { value: null as string | null } }));
vi.mock("@/hooks/useTranslate", () => ({ useTranslateInfo: () => ({ data: undefined }) }));
vi.mock("@/hooks/useRemoteImages", () => ({
  useRemoteImageSettings: () => ({ data: undefined }),
  useUpdateRemoteImages: () => ({ mutate: vi.fn(), isPending: false }),
}));
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useDisplayPreferences: () => ({
    data: { reading_pane: "right", conversation_view: true, mark_read_delay: 0, quick_filters: quickFilters.value },
    isLoading: false,
  }),
  useUpdateDisplayPreferences: () => ({ mutate: updatePrefs }),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: (cap: string) => cap === "avatars" }));
vi.mock("@/hooks/useLayoutPrefs", () => ({
  useLayoutPrefs: () => ({ setReadingPane: vi.fn(), setConversationView: vi.fn(), setMarkReadDelay: vi.fn() }),
}));
vi.mock("@/hooks/usePassword", () => ({
  useChangePassword: () => ({ mutateAsync: vi.fn(), isPending: false }),
}));

describe("settings in Swedish", () => {
  it("Reading tab", () => {
    renderWithIntl(<ReadingSettings />, { locale: "sv" });
    expect(screen.getByText("Läsfönster")).toBeDefined();
    expect(screen.getByText("Konversationsvy")).toBeDefined();
    expect(screen.getByText("När det öppnas")).toBeDefined();
    expect(screen.getByText("5 s")).toBeDefined();
    expect(screen.getByText("Aldrig")).toBeDefined();
    expect(screen.getByText("Visa arkivet per år")).toBeDefined();
  });

  it("after Delete or Junk: the next message by default, or back to the list", () => {
    renderWithIntl(<ReadingSettings />);
    const group = screen.getByRole("group", { name: "After Delete or Junk" });
    const option = (name: string) => within(group).getByRole("button", { name });
    expect(option("Open next message").getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(option("Return to message list"));
    expect(updatePrefs).toHaveBeenLastCalledWith({ after_delete: "list" });
    expect(useUiStore.getState().afterDelete).toBe("list");
    useUiStore.getState().setAfterDelete("next");
  });

  it("after Delete or Junk in Swedish", () => {
    renderWithIntl(<ReadingSettings />, { locale: "sv" });
    expect(screen.getByText("Efter Radera eller Skräppost")).toBeDefined();
    expect(screen.getByText("Tillbaka till meddelandelistan")).toBeDefined();
  });

  it("archive by year is on by default and switches off", () => {
    renderWithIntl(<ReadingSettings />);
    const toggle = screen.getByRole("switch", { name: "Show the archive by year" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle);
    expect(updatePrefs).toHaveBeenCalledWith({ archive_by_year: false });
  });

  it("click again for the next unread (#164) is off by default and switches on", () => {
    renderWithIntl(<ReadingSettings />);
    const toggle = screen.getByRole("switch", { name: "Click again for the next unread" });
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    fireEvent.click(toggle);
    expect(updatePrefs).toHaveBeenCalledWith({ nav_next_unread: true });
  });

  it("click again for the next unread in Swedish", () => {
    renderWithIntl(<ReadingSettings />, { locale: "sv" });
    expect(screen.getByRole("switch", { name: "Klicka igen för nästa olästa" })).toBeDefined();
  });

  it("Keyboard leads to the keyboard shortcuts' own page (#168)", () => {
    useUiStore.setState({ settingsTab: "reading" });
    renderWithIntl(<ReadingSettings />);
    const row = document.getElementById("setting-shortcuts-page") as HTMLElement;
    expect(row.textContent).toContain("Shortcut set: Gmail");
    expect(screen.queryByRole("combobox", { name: "Shortcut set" })).toBeNull();
    fireEvent.click(within(row).getByRole("button", { name: "Open" }));
    expect(useUiStore.getState().settingsTab).toBe("shortcuts");
  });

  it("quick filters: all chips by default, the row switched off or a chip left out is saved", () => {
    renderWithIntl(<ReadingSettings />);
    const toggle = screen.getByRole("switch", { name: "Quick filters" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    const box = (name: string) => screen.getByRole("checkbox", { name }) as HTMLInputElement;
    expect(["Unread", "Starred", "Attachments"].map((n) => box(n).checked)).toEqual([true, true, true]);
    fireEvent.click(box("Starred"));
    expect(updatePrefs).toHaveBeenLastCalledWith({ quick_filters: "unread,attachments" });
    fireEvent.click(toggle);
    expect(updatePrefs).toHaveBeenLastCalledWith({ quick_filters: "" });
  });

  it("quick filters switched off: no chips to tick; on again is all of them", () => {
    quickFilters.value = "";
    try {
      renderWithIntl(<ReadingSettings />);
      const toggle = screen.getByRole("switch", { name: "Quick filters" });
      expect(toggle.getAttribute("aria-checked")).toBe("false");
      expect(screen.queryByRole("checkbox", { name: "Unread" })).toBeNull();
      fireEvent.click(toggle);
      expect(updatePrefs).toHaveBeenLastCalledWith({ quick_filters: null });
    } finally {
      quickFilters.value = null;
    }
  });

  it("quick filters: a subset is ticked as saved, and the last chip ticked again is the default", () => {
    quickFilters.value = "unread,attachments";
    try {
      renderWithIntl(<ReadingSettings />);
      const box = (name: string) => screen.getByRole("checkbox", { name }) as HTMLInputElement;
      expect(["Unread", "Starred", "Attachments"].map((n) => box(n).checked)).toEqual([true, false, true]);
      fireEvent.click(box("Starred"));
      expect(updatePrefs).toHaveBeenLastCalledWith({ quick_filters: null });
    } finally {
      quickFilters.value = null;
    }
  });

  it("Reading tab in English keeps its wording", () => {
    renderWithIntl(<ReadingSettings />);
    expect(screen.getByText("On open")).toBeDefined();
    expect(screen.getByText("5s")).toBeDefined();
    expect(screen.getByText("Never")).toBeDefined();
  });

  it("password card uses Swedish plurals", () => {
    renderWithIntl(<ChangePasswordCard passkeyCount={2} passkeyOnly={false} />, { locale: "sv" });
    screen.getByRole("button", { name: "Byt lösenord" }).click();
    return screen.findByText(/Dina 2 nycklar är kopplade/).then((el) => expect(el).toBeDefined());
  });
});
