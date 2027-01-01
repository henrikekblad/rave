"use client";

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ApiRequestError, errorMessage } from "@/lib/apiErrors";

/** The wait after the last change before answers are sent, so a row of clicks goes as one request. */
export const SAVE_DEBOUNCE_MS = 1200;
/**
 * The least time between two requests' starts. The server takes 10 answers
 * and comments a minute from one client address on a poll (and 20 from
 * everyone together, docs/calendar.md): one every 6 seconds stays within it.
 */
export const SAVE_MIN_GAP_MS = 6000;
/** Waits before sending again after the server said "too many" (429). */
export const SAVE_RETRY_MS = [15_000, 30_000, 60_000] as const;

export type SaveState =
  | { kind: "idle" }
  /** A change waits to be sent. */
  | { kind: "pending" }
  | { kind: "saving" }
  | { kind: "saved" }
  /** The server was busy (429): it is sent again by itself shortly. */
  | { kind: "retrying" }
  | { kind: "error"; message: string };

interface Control {
  dirty: boolean;
  inFlight: boolean;
  lastStart: number;
  retries: number;
  timer: ReturnType<typeof setTimeout> | undefined;
}

/**
 * Saves on each change, coalesced (#343): `schedule()` after a change sends
 * `save` once the changes stop for a moment, never more often than the
 * server's per-client limit allows and never two requests at once (a change
 * made while one is on its way goes in the next). "Too many requests" is sent
 * again a little later, a few times; other errors wait for the next change
 * or `retry()`. A page being hidden (tab switched, closed) sends at once,
 * with `leaving` set so the request can outlive the page (`keepalive`).
 */
export function useAutosave(save: (changed: () => boolean, leaving: boolean) => Promise<void>) {
  const saveRef = useRef(save);
  useLayoutEffect(() => {
    saveRef.current = save;
  });
  const [state, setState] = useState<SaveState>({ kind: "idle" });
  const ctl = useRef<Control>({ dirty: false, inFlight: false, lastStart: Number.NEGATIVE_INFINITY, retries: 0, timer: undefined });
  const runRef = useRef<(leaving?: boolean) => Promise<void>>(async () => {});

  const arm = (delay: number) => {
    const c = ctl.current;
    if (c.timer !== undefined) clearTimeout(c.timer);
    c.timer = setTimeout(() => {
      c.timer = undefined;
      void runRef.current();
    }, Math.max(0, delay));
  };
  const gapLeft = () => ctl.current.lastStart + SAVE_MIN_GAP_MS - Date.now();

  useLayoutEffect(() => {
    runRef.current = async (leaving = false) => {
      const c = ctl.current;
      if (c.inFlight || !c.dirty) return;
      c.dirty = false;
      c.inFlight = true;
      c.lastStart = Date.now();
      setState({ kind: "saving" });
      try {
        await saveRef.current(() => c.dirty, leaving);
        c.retries = 0;
        c.inFlight = false;
        if (c.dirty) {
          setState({ kind: "pending" });
          arm(Math.max(SAVE_DEBOUNCE_MS, gapLeft()));
        } else {
          setState({ kind: "saved" });
        }
      } catch (e) {
        c.inFlight = false;
        if (e instanceof ApiRequestError && e.status === 429 && c.retries < SAVE_RETRY_MS.length) {
          c.dirty = true;
          setState({ kind: "retrying" });
          arm(SAVE_RETRY_MS[c.retries++]);
        } else if (c.dirty) {
          // Changed again while this one failed: the next request carries it all.
          setState({ kind: "pending" });
          arm(Math.max(SAVE_DEBOUNCE_MS, gapLeft()));
        } else {
          c.retries = 0;
          setState({ kind: "error", message: errorMessage(e) });
        }
      }
    };
  });

  useEffect(() => {
    const c = ctl.current;
    // Closing a tab hides it first; pagehide also covers a page left for
    // another while still shown (following a link, the back button).
    const send = () => {
      if (!c.dirty || c.inFlight) return;
      if (c.timer !== undefined) clearTimeout(c.timer);
      c.timer = undefined;
      void runRef.current(true);
    };
    const onHide = () => {
      if (document.visibilityState === "hidden") send();
    };
    document.addEventListener("visibilitychange", onHide);
    window.addEventListener("pagehide", send);
    return () => {
      document.removeEventListener("visibilitychange", onHide);
      window.removeEventListener("pagehide", send);
      if (c.timer !== undefined) clearTimeout(c.timer);
    };
  }, []);

  /** A change was made: send it soon. */
  const schedule = () => {
    const c = ctl.current;
    c.dirty = true;
    c.retries = 0;
    setState({ kind: "pending" });
    if (!c.inFlight) arm(Math.max(SAVE_DEBOUNCE_MS, gapLeft()));
  };

  /** Send again after an error. */
  const retry = () => {
    const c = ctl.current;
    c.dirty = true;
    setState({ kind: "pending" });
    if (!c.inFlight) arm(gapLeft());
  };

  return { state, schedule, retry };
}
