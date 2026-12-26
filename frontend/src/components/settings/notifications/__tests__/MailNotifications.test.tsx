import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { NotificationPreferences } from "@/hooks/useNotificationPreferences";
import { MailNotifications } from "../MailNotifications";

const h = vi.hoisted(() => ({
  update: vi.fn(),
  devices: [] as unknown[],
}));

vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));
vi.mock("@/hooks/useSessions", () => ({ usePushDevices: () => ({ data: h.devices, isLoading: false }) }));
vi.mock("@/hooks/useFolders", () => ({ useFolders: () => ({ data: { folders: [{ name: "INBOX" }] } }) }));
vi.mock("@/hooks/useMute", () => ({ useMutedThreads: () => ({ data: { threads: [] } }), useUnmuteNow: () => vi.fn() }));
vi.mock("@/hooks/useNotificationPreferences", () => ({ useUpdateNotificationPreferences: () => ({ mutate: h.update }) }));

const now = Math.floor(Date.now() / 1000);
const APP = { id: "app-1", service: "app", name: "Phone", platform: "android", created_at: now, current: false };
const BROWSER = { id: "b1", service: "updates.push.services.mozilla.com", created_at: now, current: true };

const prefs = (over: Partial<NotificationPreferences> = {}): NotificationPreferences => ({
  enabled: true,
  sound: true,
  folders: ["INBOX"],
  updated_at: "",
  pictures: true,
  ...over,
});

const row = () => document.getElementById("setting-mail-conversations");
const toggle = () => screen.getByRole("switch", { name: "Mail from contacts as conversations" });

describe("Settings → Notifications → Mail: contacts as conversations", () => {
  beforeEach(() => {
    h.update.mockReset();
    h.devices = [BROWSER, APP];
  });

  it("is on by default where the Android app gets notifications, and saves a change", () => {
    render(<MailNotifications prefs={prefs()} />);
    expect(row()).not.toBeNull();
    expect(screen.getByText(/Needs pictures in notifications/)).toBeTruthy();
    expect(toggle().getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle());
    expect(h.update).toHaveBeenCalledWith({ mail_conversations: false }, expect.anything());
  });

  it("shows what the server has", () => {
    render(<MailNotifications prefs={prefs({ mail_conversations: false })} />);
    expect(toggle().getAttribute("aria-checked")).toBe("false");
    fireEvent.click(toggle());
    expect(h.update).toHaveBeenCalledWith({ mail_conversations: true }, expect.anything());
  });

  it("is not there without the app", () => {
    h.devices = [BROWSER];
    render(<MailNotifications prefs={prefs()} />);
    expect(row()).toBeNull();
  });

  it("cannot be changed while pictures or mail notifications are off", () => {
    const { unmount } = render(<MailNotifications prefs={prefs({ pictures: false })} />);
    expect(toggle().hasAttribute("disabled")).toBe(true);
    unmount();
    render(<MailNotifications prefs={prefs({ enabled: false })} />);
    expect(toggle().hasAttribute("disabled")).toBe(true);
  });
});
