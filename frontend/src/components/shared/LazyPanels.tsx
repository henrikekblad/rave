"use client";

/**
 * The calendar, contacts, tasks, settings, composer, command palette and global search, loaded on
 * first use instead of with the mail view: together they (with TipTap, cmdk
 * and the calendar code) made up much of the JavaScript the first paint
 * waited for. After the mail view has loaded they are fetched in the
 * background, so opening one is still instant.
 */

import dynamic from "next/dynamic";
import { useEffect, useState } from "react";
import { useUiStore } from "@/stores/useUiStore";
import { useComposeStore } from "@/stores/useComposeStore";
import { usePaletteKeysInUse } from "@/lib/shortcuts/useShortcutBindings";
import { handleAssetLoadFailure, isAssetLoadError } from "@/lib/appBuild";

/**
 * A part of the app loaded on first use, tried again until it comes: loaded while
 * the server restarts (a proxy answering 502), the import failed once and the
 * view kept its spinner for good. Waits 1, 2, 4 … up to 15 s between tries, and
 * tries at once when the browser comes back online or the tab is shown again.
 * A chunk the server no longer has (a new version was deployed) reloads the
 * page once into the new version (lib/appBuild), or offers to while a
 * message is being written.
 */
export function retryImport<T>(load: () => Promise<T>): () => Promise<T> {
  return () =>
    new Promise<T>((resolve) => {
      let wait = 1000;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const again = () => {
        if (timer) clearTimeout(timer);
        timer = undefined;
        attempt();
      };
      const done = () => {
        if (typeof window === "undefined") return;
        window.removeEventListener("online", again);
        document.removeEventListener("visibilitychange", onVisible);
      };
      const onVisible = () => {
        if (document.visibilityState === "visible" && timer) again();
      };
      const attempt = () => {
        load().then(
          (v) => {
            done();
            resolve(v);
          },
          (e: unknown) => {
            // A new build is out: reloads into it (once), or offers to.
            if (isAssetLoadError(e) && typeof window !== "undefined") void handleAssetLoadFailure();
            timer = setTimeout(again, wait);
            wait = Math.min(wait * 2, 15_000);
          },
        );
      };
      if (typeof window !== "undefined") {
        window.addEventListener("online", again);
        document.addEventListener("visibilitychange", onVisible);
      }
      attempt();
    });
}

const loadCalendar = retryImport(() => import("@/components/calendar/CalendarPanel").then((m) => m.CalendarPanel));
const loadContacts = retryImport(() => import("@/components/contacts/ContactsPanel").then((m) => m.ContactsPanel));
const loadTasks = retryImport(() => import("@/components/tasks/TasksPanel").then((m) => m.TasksPanel));
const loadFiles = retryImport(() => import("@/components/files/FilesPanel").then((m) => m.FilesPanel));
const loadNotes = retryImport(() => import("@/components/notebook/NotesPanel").then((m) => m.NotesPanel));
const loadChat = retryImport(() => import("@/components/chat/ChatPanel").then((m) => m.ChatPanel));
const loadSettings = retryImport(() => import("@/components/settings/SettingsPanel").then((m) => m.SettingsPanel));
const loadCompose = retryImport(() => import("@/components/mail/ComposeDialog").then((m) => m.ComposeDialog));
const loadPalette = retryImport(() => import("@/components/shared/CommandPalette").then((m) => m.CommandPalette));
const loadGlobalSearch = retryImport(() => import("@/components/shared/GlobalSearch").then((m) => m.GlobalSearch));

function PanelLoading() {
  return (
    <div className="flex h-full w-full items-center justify-center">
      <div className="size-6 animate-spin rounded-full border-2 border-muted border-t-primary" />
    </div>
  );
}

export const CalendarPanel = dynamic(loadCalendar, { ssr: false, loading: PanelLoading });
export const ContactsPanel = dynamic(loadContacts, { ssr: false, loading: PanelLoading });
export const TasksPanel = dynamic(loadTasks, { ssr: false, loading: PanelLoading });
export const FilesPanel = dynamic(loadFiles, { ssr: false, loading: PanelLoading });
export const NotesPanel = dynamic(loadNotes, { ssr: false, loading: PanelLoading });
export const ChatPanel = dynamic(loadChat, { ssr: false, loading: PanelLoading });
export const SettingsPanel = dynamic(loadSettings, { ssr: false, loading: PanelLoading });
const ComposeDialogImpl = dynamic(loadCompose, { ssr: false });
const CommandPaletteImpl = dynamic(loadPalette, { ssr: false });
const GlobalSearchImpl = dynamic(loadGlobalSearch, { ssr: false });

/** Mounted from its first opening on (so closing animations and state still work). */
function useOpenedOnce(open: boolean): boolean {
  const [opened, setOpened] = useState(open);
  if (open && !opened) setOpened(true);
  return opened || open;
}

export function ComposeDialog() {
  const opened = useOpenedOnce(useComposeStore((s) => s.isOpen));
  return opened ? <ComposeDialogImpl /> : null;
}

export function CommandPalette() {
  const opened = useOpenedOnce(useUiStore((s) => s.commandPaletteOpen));
  // Mounted (closed) while a palette command has a key of its own: it runs them.
  const keys = usePaletteKeysInUse();
  return opened || keys ? <CommandPaletteImpl /> : null;
}

export function GlobalSearch() {
  const opened = useOpenedOnce(useUiStore((s) => s.globalSearchOpen));
  return opened ? <GlobalSearchImpl /> : null;
}

/** How long after a click or a key press the preloading waits (the work it set off, such as a folder opening, comes first). */
const PRELOAD_QUIET_MS = 2000;
/** A part that has not arrived by then (offline: retryImport keeps trying) does not hold up the next. */
const PRELOAD_NEXT_AFTER_MS = 10_000;

/**
 * Fetch the lazy panels' code once the page has settled: one part at a time,
 * while the browser is idle and not within `quietMs` of the last click or key
 * press. Setting up a part's code (the composer's TipTap above all) is a long
 * task; all of them at once on a fixed timer landed in the middle of opening
 * a folder and its newest message (#282).
 */
export function usePreloadLazyPanels(delayMs = 4000, quietMs = PRELOAD_QUIET_MS): void {
  useEffect(() => {
    const queue = [loadCompose, loadPalette, loadGlobalSearch, loadCalendar, loadContacts, loadTasks, loadSettings];
    let lastInput = -Infinity;
    const onInput = () => {
      lastInput = performance.now();
    };
    const opts = { capture: true, passive: true } as const;
    window.addEventListener("pointerdown", onInput, opts);
    window.addEventListener("keydown", onInput, opts);
    const whenIdle = (cb: () => void): (() => void) => {
      if (typeof window.requestIdleCallback === "function") {
        const id = window.requestIdleCallback(cb, { timeout: 2000 });
        return () => window.cancelIdleCallback(id);
      }
      const id = setTimeout(cb, 1);
      return () => clearTimeout(id);
    };
    let stopped = false;
    let cancel = () => {};
    const next = () => {
      if (stopped || queue.length === 0) return;
      const wait = lastInput + quietMs - performance.now();
      if (wait > 0) {
        const t = setTimeout(next, wait);
        cancel = () => clearTimeout(t);
        return;
      }
      cancel = whenIdle(() => {
        // Clicked or typed while waiting for idle time: wait again.
        if (lastInput + quietMs > performance.now()) return next();
        const load = queue.shift()!;
        let t: ReturnType<typeof setTimeout> | undefined;
        void Promise.race([
          load().catch(() => {}),
          new Promise<void>((resolve) => {
            t = setTimeout(resolve, PRELOAD_NEXT_AFTER_MS);
          }),
        ]).then(() => {
          clearTimeout(t);
          next();
        });
      });
    };
    const start = setTimeout(next, delayMs);
    return () => {
      stopped = true;
      clearTimeout(start);
      cancel();
      window.removeEventListener("pointerdown", onInput, opts);
      window.removeEventListener("keydown", onInput, opts);
    };
  }, [delayMs, quietMs]);
}
