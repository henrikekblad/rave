import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ReadingSettings } from "../ReadingSettings";

const updatePrefs = vi.fn();
const { prefs, caps } = vi.hoisted(() => ({
  prefs: { value: {} as Record<string, unknown> },
  caps: { value: ["avatars"] as string[] },
}));
vi.mock("@/hooks/useTranslate", () => ({ useTranslateInfo: () => ({ data: undefined }) }));
vi.mock("@/hooks/useRemoteImages", () => ({
  useRemoteImageSettings: () => ({ data: undefined }),
  useUpdateRemoteImages: () => ({ mutate: vi.fn(), isPending: false }),
}));
vi.mock("@/hooks/useDisplayPreferences", () => ({
  useDisplayPreferences: () => ({ data: { reading_pane: "right", ...prefs.value }, isLoading: false }),
  useUpdateDisplayPreferences: () => ({ mutate: updatePrefs }),
}));
vi.mock("@/hooks/usePgp", () => ({ useServerCapability: (cap: string) => caps.value.includes(cap) }));
vi.mock("@/hooks/useLayoutPrefs", () => ({
  useLayoutPrefs: () => ({ setReadingPane: vi.fn(), setConversationView: vi.fn(), setMarkReadDelay: vi.fn() }),
}));

const box = (name: string) => screen.getByRole("checkbox", { name }) as HTMLInputElement;

describe("Settings → Reading → Senders", () => {
  it("contact photos and BIMI on by default, Gravatar and site icons off", () => {
    render(<ReadingSettings />);
    expect(screen.getAllByText("Sender images").length).toBeGreaterThan(0);
    expect(box("Photos of your contacts").checked).toBe(true);
    expect(box("Brand logos (BIMI), only for domains that block forged mail").checked).toBe(true);
    expect(box("Gravatar and Libravatar").checked).toBe(false);
    expect(box("Website icons of company domains").checked).toBe(false);
    fireEvent.click(box("Gravatar and Libravatar"));
    expect(updatePrefs).toHaveBeenLastCalledWith({ sender_images: "contacts,bimi,gravatar" });
    fireEvent.click(box("Photos of your contacts"));
    expect(updatePrefs).toHaveBeenLastCalledWith({ sender_images: "bimi" });
  });

  it("circles: on phones by default, off on wider screens; each saved on its own", () => {
    render(<ReadingSettings />);
    expect(box("On phones").checked).toBe(true);
    expect(box("On wider screens").checked).toBe(false);
    fireEvent.click(box("On wider screens"));
    expect(updatePrefs).toHaveBeenLastCalledWith({ list_avatars_wide: true });
    fireEvent.click(box("On phones"));
    expect(updatePrefs).toHaveBeenLastCalledWith({ list_avatars_phone: false });
  });

  it("shows what is saved", () => {
    prefs.value = { sender_images: "favicon", list_avatars_phone: false, list_avatars_wide: true };
    try {
      render(<ReadingSettings />);
      expect(box("Photos of your contacts").checked).toBe(false);
      expect(box("Website icons of company domains").checked).toBe(true);
      expect(box("On phones").checked).toBe(false);
      expect(box("On wider screens").checked).toBe(true);
    } finally {
      prefs.value = {};
    }
  });

  it("in the demo (or with AVATARS_ENABLED=false) only contact photos can be chosen", () => {
    caps.value = ["demo"];
    try {
      render(<ReadingSettings />);
      expect(box("Photos of your contacts").disabled).toBe(false);
      expect(box("Gravatar and Libravatar").disabled).toBe(true);
      expect(screen.getByText(/only your contacts' photos are shown/)).toBeTruthy();
    } finally {
      caps.value = ["avatars"];
    }
  });
});
