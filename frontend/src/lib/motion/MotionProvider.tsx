"use client";

import { createContext, useContext, useEffect, useMemo, useState } from "react";
import { MotionConfig as FramerMotionConfig } from "framer-motion";
import {
  resolveMotionConfig,
  type AnimationMode,
  type MotionConfig,
} from "@/lib/motion/config";
import { useUiStore } from "@/stores/useUiStore";

type StrictMotionModes = Record<AnimationMode, boolean>;

type MotionContextValue = MotionConfig & {
  strictModes: StrictMotionModes;
};

const MotionContext = createContext<MotionContextValue | null>(null);

function getInitialReducedMotionPreference() {
  if (typeof window === "undefined") {
    return false;
  }

  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function buildStrictModes(mode: AnimationMode): StrictMotionModes {
  return {
    rich: mode === "rich",
    medium: mode === "medium",
    subtle: mode === "subtle",
    off: mode === "off",
  };
}

export function MotionProvider({ children }: { children: React.ReactNode }) {
  const storedMode = useUiStore((s) => s.storedAnimationMode);
  const setAnimationModeState = useUiStore((s) => s.setAnimationModeState);
  const [prefersReducedMotion, setPrefersReducedMotion] = useState(
    getInitialReducedMotionPreference,
  );

  useEffect(() => {
    const mediaQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
    const handleChange = () => setPrefersReducedMotion(mediaQuery.matches);
    mediaQuery.addEventListener("change", handleChange);

    return () => mediaQuery.removeEventListener("change", handleChange);
  }, []);

  const motionConfig = useMemo(
    () => resolveMotionConfig(storedMode, prefersReducedMotion),
    [storedMode, prefersReducedMotion],
  );

  useEffect(() => {
    setAnimationModeState({
      storedMode: motionConfig.storedMode,
      effectiveMode: motionConfig.effectiveMode,
    });
  }, [motionConfig.effectiveMode, motionConfig.storedMode, setAnimationModeState]);

  // Off reaches what does not read the tokens: CSS animations and
  // transitions (dialogs, menus, popovers, Tailwind's animate-*) through
  // `html[data-motion="off"]` in globals.css, which also covers the toasts
  // and dialogs outside this provider, and framer-motion components with
  // transitions of their own through its MotionConfig below.
  useEffect(() => {
    const root = document.documentElement;
    if (motionConfig.isOff) root.dataset.motion = "off";
    else delete root.dataset.motion;
  }, [motionConfig.isOff]);

  const value = useMemo<MotionContextValue>(
    () => ({
      ...motionConfig,
      strictModes: buildStrictModes(motionConfig.effectiveMode),
    }),
    [motionConfig],
  );

  return (
    <MotionContext.Provider value={value}>
      {/* Always the same element, so turning Off on or off (or the stored
          mode arriving after the page loaded) does not remount the app. */}
      <FramerMotionConfig
        reducedMotion={motionConfig.isOff ? "always" : "never"}
        transition={motionConfig.isOff ? { duration: 0 } : undefined}
      >
        {children}
      </FramerMotionConfig>
    </MotionContext.Provider>
  );
}

export function useMotionConfig() {
  const context = useContext(MotionContext);

  if (!context) {
    throw new Error("useMotionConfig must be used within MotionProvider");
  }

  return context;
}
