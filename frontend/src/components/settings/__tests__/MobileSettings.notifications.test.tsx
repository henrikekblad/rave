import { fireEvent, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderWithIntl } from "@/test/intl";
import { MobileSettings } from "../MobileSettings";

/** Settings → Mobile, Notification buttons (#170): which buttons a mail notification has, in order. */

const updatePrefs = vi.fn();
const prefs = vi.hoisted(() => ({ notification_actions: undefined as string | undefined }));
vi.mock("@/hooks/useDisplayPreferences", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/hooks/useDisplayPreferences")>()),
  useDisplayPreferences: () => ({ data: prefs, isLoading: false }),
  useUpdateDisplayPreferences: () => ({ mutate: updatePrefs }),
}));
vi.mock("@/hooks/useChat", () => ({ useChatConnected: () => false }));
vi.mock("@/hooks/useFiles", () => ({ useFilesEnabled: () => false }));
vi.mock("@/hooks/useNotebook", () => ({ useNotebookEnabled: () => false }));

const button = (n: number) => screen.getByRole("combobox", { name: `Button ${n}` }) as HTMLSelectElement;
const saved = () => updatePrefs.mock.calls.at(-1)?.[0];

beforeEach(() => {
  updatePrefs.mockClear();
  prefs.notification_actions = undefined;
});

describe("notification buttons in Settings → Mobile (#170)", () => {
  it("are Reply, Mark as read and Archive by default; browsers show the two without Reply", () => {
    renderWithIntl(<MobileSettings />);
    expect([button(1).value, button(2).value, button(3).value]).toEqual(["reply", "read", "archive"]);
    expect([...button(1).options].map((o) => o.textContent)).toEqual(["None", "Reply", "Mark as read", "Archive", "Delete"]);
    expect(screen.getByTestId("notification-actions-browser").textContent).toBe(
      "Browsers show Mark as read, Archive (no quick reply, two buttons at most).",
    );
  });

  it("puts Delete in Archive's place", () => {
    renderWithIntl(<MobileSettings />);
    fireEvent.change(button(3), { target: { value: "delete" } });
    expect(saved()).toEqual({ notification_actions: "reply,read,delete" });
  });

  it("swaps when an action another button has is picked, and None closes up", () => {
    prefs.notification_actions = "reply,read,archive";
    renderWithIntl(<MobileSettings />);
    fireEvent.change(button(1), { target: { value: "archive" } });
    expect(saved()).toEqual({ notification_actions: "archive,read,reply" });
    fireEvent.change(button(2), { target: { value: "none" } });
    expect(saved()).toEqual({ notification_actions: "reply,archive" });
  });

  it("shows a stored choice, and says when browsers get no buttons", () => {
    prefs.notification_actions = "reply";
    renderWithIntl(<MobileSettings />);
    expect([button(1).value, button(2).value, button(3).value]).toEqual(["reply", "none", "none"]);
    expect(screen.getByTestId("notification-actions-browser").textContent).toBe("Browsers show no buttons.");
  });

  it("Reset goes back to the default", () => {
    prefs.notification_actions = "delete";
    renderWithIntl(<MobileSettings />);
    fireEvent.click(screen.getByRole("button", { name: /reset/i }));
    expect(saved()).toEqual(expect.objectContaining({ notification_actions: "reply,read,archive" }));
  });
});
