"use client";

import { useLayoutEffect, useState, type CSSProperties, type RefObject } from "react";

/** Room (px) below the anchor under which a menu opens upwards when there is more room above. */
const ROOM_BELOW = 240;

export interface MenuFit {
  /** The menu opens above its anchor (`bottom-full`) instead of below it. */
  up: boolean;
  /** The menu's max height: from its anchor to the window's edge, less a margin. */
  maxHeight: number;
  /** `maxHeight` as a style for the menu (which also needs `overflow-y-auto`). */
  style: CSSProperties;
}

/**
 * A drop-down menu that hangs under a button (`absolute top-full`) and fits
 * in the window (#185): it gets a max height from the bottom of its anchor
 * (the button or its wrapper) to the bottom of the visible viewport, less a
 * margin, so a long list (folders, tags) scrolls inside the menu instead of
 * running off the window. With little room below and more above (a toolbar
 * near the bottom, a phone's keyboard up) it opens upwards instead. Measured
 * when the menu opens and again when the window or the visual viewport
 * changes; null while closed.
 */
export function useMenuFit(
  anchorRef: RefObject<HTMLElement | null>,
  open: boolean,
  { gap = 4, margin = 8, min = 120 }: { gap?: number; margin?: number; min?: number } = {},
): MenuFit | null {
  const [fit, setFit] = useState<{ up: boolean; maxHeight: number } | null>(null);

  useLayoutEffect(() => {
    if (!open) return;
    const viewport = typeof window !== "undefined" ? window.visualViewport : null;
    const measure = () => {
      const anchor = anchorRef.current;
      if (!anchor) return;
      const r = anchor.getBoundingClientRect();
      const top = viewport ? viewport.offsetTop : 0;
      const bottom = viewport ? viewport.offsetTop + viewport.height : window.innerHeight;
      const below = bottom - r.bottom - gap - margin;
      const above = r.top - top - gap - margin;
      const up = below < ROOM_BELOW && above > below;
      const maxHeight = Math.max(min, Math.floor(up ? above : below));
      setFit((old) => (old && old.up === up && old.maxHeight === maxHeight ? old : { up, maxHeight }));
    };
    measure();
    window.addEventListener("resize", measure);
    viewport?.addEventListener("resize", measure);
    viewport?.addEventListener("scroll", measure);
    return () => {
      window.removeEventListener("resize", measure);
      viewport?.removeEventListener("resize", measure);
      viewport?.removeEventListener("scroll", measure);
    };
  }, [anchorRef, open, gap, margin, min]);

  if (!open || !fit) return null;
  return { ...fit, style: { maxHeight: fit.maxHeight } };
}

/** The classes of a menu placed by `useMenuFit`: below or above its anchor, scrolling inside. */
export function menuFitClass(fit: MenuFit | null, gapClass: { below: string; above: string } = { below: "top-full mt-1", above: "bottom-full mb-1" }): string {
  return `${fit?.up ? gapClass.above : gapClass.below} overflow-y-auto overscroll-contain`;
}
