"use client";

import { useState } from "react";
import { useFloatingWindow } from "@/hooks/useFloatingWindow";
import { getComposePlacement, useComposeAnchor, useElementRect } from "@/lib/composePlacement";
import { useIsMobile } from "@/hooks/useIsMobile";

/**
 * Where compose is on screen: a bottom sheet or full screen on phones; on the
 * desktop a movable window, full screen, or docked over the reading pane.
 */
export function useComposeWindow(isOpen: boolean) {
  const isMobile = useIsMobile();
  const [expanded, setExpanded] = useState(false);
  // Desktop: a movable, resizable window over the app, not a modal dialog, so
  // other mail can be read and copied from while writing.
  const { attachWindow, ...floating } = useFloatingWindow("compose", 640, 620);
  // "Compose in: Reading pane": the draft covers the mail view's reading
  // pane. Without one on screen (other views) it is a window as usual.
  const [inPane, setInPane] = useState(false);
  const composeAnchor = useComposeAnchor();
  const paneRect = useElementRect(!isMobile && inPane ? composeAnchor : null);
  const pane = !isMobile && inPane && paneRect !== null;
  const canDock = !isMobile && composeAnchor !== null;
  const windowed = !isMobile && !expanded && !pane;
  // Each compose opens where Settings → Composing says (desktop only); set
  // while rendering the open, so it never shows in the wrong place first.
  const [placedOpen, setPlacedOpen] = useState(false);
  if (isOpen !== placedOpen) {
    setPlacedOpen(isOpen);
    if (isOpen && !isMobile) {
      const where = getComposePlacement();
      setInPane(where === "pane");
      setExpanded(where === "full");
    }
  }
  const toWindow = () => { setInPane(false); setExpanded(false); };
  const toFull = () => { setInPane(false); setExpanded(true); };
  const toPane = () => { setInPane(true); setExpanded(false); };

  return { isMobile, expanded, setExpanded, attachWindow, floating, paneRect, pane, canDock, windowed, toWindow, toFull, toPane };
}

export type ComposeWindow = ReturnType<typeof useComposeWindow>;
