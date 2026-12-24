"use client";

/**
 * The command palette's context actions (issue #167, board card #245): what
 * can be done with what is open now, listed first under a heading of their
 * own. The component that shows it offers them while it is mounted: the
 * reading pane's action bar for the open message, the selection bar for the
 * selected messages, the task panel for the open task. Each runs that
 * component's own code, as its key does, and shows the key: the shortcut
 * set's (an action of lib/shortcuts/presets, the user's own keys included)
 * or the panel's fixed one (`keys`).
 *
 * Only one context at a time: the selection before the open message (the
 * keys act on the selection then too), and only in the view it belongs to.
 * Prefix modes and context-aware ranking of the other commands are not part
 * of this (board card #224).
 */
import { useEffect, useRef, type ReactNode } from "react";
import type { BindableAction } from "@/lib/shortcuts/presets";
import type { UiState } from "@/stores/useUiStore";

export type PaletteContextKind = "selection" | "message" | "task";

export interface ContextCommand {
  /** Unique within its context. */
  id: string;
  label: string;
  /** Other words that find it (the English label is added by the palette when it differs). */
  keywords?: string[];
  icon: ReactNode;
  /** The shortcut set's action whose keys run it (shown in the palette). */
  shortcut?: BindableAction;
  /** A fixed key of the panel instead (the open task's keys), shown unless shortcuts are off. */
  keys?: string;
  run: () => void;
}

export interface PaletteContext {
  kind: PaletteContextKind;
  /** The heading over its commands ("This message", "3 selected"). */
  heading: string;
  commands: ContextCommand[];
}

/** The view a context belongs to. */
const VIEW: Record<PaletteContextKind, UiState["viewMode"]> = { selection: "mail", message: "mail", task: "tasks" };
/** Which context wins when several are offered. */
const ORDER: PaletteContextKind[] = ["selection", "message", "task"];

const offered: { current: PaletteContext | null }[] = [];

/**
 * Offer these context actions while the component is mounted (the latest
 * render's; null while there is nothing to act on, such as a message still
 * loading).
 */
export function usePaletteContext(context: PaletteContext | null): void {
  const ref = useRef(context);
  useEffect(() => {
    ref.current = context;
  });
  useEffect(() => {
    offered.push(ref);
    return () => {
      const i = offered.indexOf(ref);
      if (i !== -1) offered.splice(i, 1);
    };
  }, []);
}

/** The context the palette lists in this view, or null. */
export function currentPaletteContext(viewMode: UiState["viewMode"]): PaletteContext | null {
  const shown = offered
    .map((ref) => ref.current)
    .filter((c): c is PaletteContext => !!c && c.commands.length > 0 && VIEW[c.kind] === viewMode);
  for (const kind of ORDER) {
    // The latest offered of a kind (a component mounted last is on top).
    const found = shown.filter((c) => c.kind === kind).at(-1);
    if (found) return found;
  }
  return null;
}
