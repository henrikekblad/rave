import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The lazy panels' code is fetched once the page has settled, one part at a
// time and not right after a click or key press (#282): setting up the
// composer's code is a long task, and on a fixed timer it landed in the
// middle of opening a folder.

const { loaded } = vi.hoisted(() => ({ loaded: [] as string[] }));

vi.mock("@/components/mail/ComposeDialog", () => (loaded.push("compose"), { ComposeDialog: () => null }));
vi.mock("@/components/shared/CommandPalette", () => (loaded.push("palette"), { CommandPalette: () => null }));
vi.mock("@/components/shared/GlobalSearch", () => (loaded.push("search"), { GlobalSearch: () => null }));
vi.mock("@/components/calendar/CalendarPanel", () => (loaded.push("calendar"), { CalendarPanel: () => null }));
vi.mock("@/components/contacts/ContactsPanel", () => (loaded.push("contacts"), { ContactsPanel: () => null }));
vi.mock("@/components/tasks/TasksPanel", () => (loaded.push("tasks"), { TasksPanel: () => null }));
vi.mock("@/components/settings/SettingsPanel", () => (loaded.push("settings"), { SettingsPanel: () => null }));
vi.mock("@/components/files/FilesPanel", () => ({ FilesPanel: () => null }));
vi.mock("@/components/notebook/NotesPanel", () => ({ NotesPanel: () => null }));
vi.mock("@/components/chat/ChatPanel", () => ({ ChatPanel: () => null }));

import { usePreloadLazyPanels } from "../LazyPanels";

const ALL = ["compose", "palette", "search", "calendar", "contacts", "tasks", "settings"];

/** Let timers and the imports they start run, `ms` at a time. */
async function run(ms: number) {
  await vi.advanceTimersByTimeAsync(ms);
  // A dynamic import resolves outside the fake clock.
  for (let i = 0; i < 5; i++) await new Promise((r) => setImmediate(r));
}

describe("preloading the lazy panels", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "performance"] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("waits for the page to settle and for a quiet moment after a click, then loads every part", async () => {
    renderHook(() => usePreloadLazyPanels(4000, 2000));
    await run(3000);
    expect(loaded).toEqual([]);
    // A click (a folder opening) just before the preload was due.
    window.dispatchEvent(new Event("pointerdown"));
    await run(1500);
    expect(loaded).toEqual([]);
    await run(1000);
    expect(loaded.length).toBeGreaterThan(0);
    for (let i = 0; i < 20 && loaded.length < ALL.length; i++) await run(10);
    expect([...loaded].sort()).toEqual([...ALL].sort());
  });
});
