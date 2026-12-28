"use client";

import { useCallback, useState, useRef, useEffect, useMemo } from "react";
import { useMenuKeyboard } from "@/hooks/useMenuKeyboard";
import { menuFitClass, useMenuFit } from "@/hooks/useMenuFit";
import { AnimatePresence } from "framer-motion";
import { FolderInput } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useFolders } from "@/hooks/useFolders";
import { formatFolderName } from "./FolderTree";
import { useUiStore } from "@/stores/useUiStore";
import { createScaleFadeVariants } from "@/lib/motion/variants";
import { AnimatedDiv } from "@/lib/motion/AnimatedDiv";
import { useTranslations } from "@/lib/i18n";
import { ActionTooltip } from "./ActionTooltip";

interface MoveToFolderMenuProps {
  currentFolder: string;
  onMove: (toFolder: string) => void;
  /** Controlled open state (the move shortcut opens the reading pane's menu). */
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  /** Show "Move to..." beside the icon (default), or the icon alone. */
  showLabel?: boolean;
  /** A tooltip on the button (inside an ActionTooltipProvider). */
  tooltip?: string;
}

export function MoveToFolderMenu({
  currentFolder,
  onMove,
  open: openProp,
  onOpenChange,
  showLabel = true,
  tooltip,
}: MoveToFolderMenuProps) {
  const t = useTranslations("moveTo");
  const [openState, setOpenState] = useState(false);
  const open = openProp ?? openState;
  const setOpen = useCallback(
    (next: boolean) => (onOpenChange ? onOpenChange(next) : setOpenState(next)),
    [onOpenChange],
  );
  const containerRef = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), [setOpen]);
  useMenuKeyboard(containerRef, open, close);
  // A long folder list scrolls inside the menu, which fits in the window (#185).
  const fit = useMenuFit(containerRef, open);
  const { data } = useFolders();
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const menuMotionProps = useMemo(() => createScaleFadeVariants(effectiveAnimationMode), [effectiveAnimationMode]);

  const folders =
    data?.folders.filter((f) => f.name !== currentFolder) ?? [];

  // Close dropdown when clicking outside
  useEffect(() => {
    if (!open) return;
    function handleClick(e: MouseEvent) {
      if (
        containerRef.current &&
        !containerRef.current.contains(e.target as Node)
      ) {
        setOpen(false);
      }
    }
    document.addEventListener("mousedown", handleClick);
    return () => document.removeEventListener("mousedown", handleClick);
  }, [open, setOpen]);

  const button = (
    <Button
      aria-label={t("moveTo")}
      aria-expanded={open}
      variant="ghost"
      size={showLabel ? "sm" : "icon-sm"}
      onClick={() => setOpen(!open)}
      className="shrink-0 gap-1.5"
    >
      <FolderInput className="size-4" />
      {showLabel && <span>{t("moveTo")}</span>}
    </Button>
  );

  return (
    <div ref={containerRef} className="relative">
      {tooltip ? <ActionTooltip label={tooltip}>{button}</ActionTooltip> : button}

      <AnimatePresence>
        {open ? (
          <AnimatedDiv
            key="move-to-folder-menu"
            data-testid="move-to-folder-menu-transition"
            variants={menuMotionProps}
            initial="initial"
            animate="animate"
            exit="exit"
            className={`absolute left-0 z-50 min-w-[180px] rounded-md border border-border bg-popover py-1 shadow-md ${menuFitClass(fit)}`}
            style={fit?.style}
          >
            {folders.length === 0 ? (
              <div className="px-3 py-2 text-sm text-muted-foreground">
                {t("noOtherFolders")}
              </div>
            ) : (
              folders.map((folder) => (
                <button
                  key={folder.name}
                  type="button"
                  data-menu-item
                  onClick={() => {
                    onMove(folder.name);
                    setOpen(false);
                  }}
                  className="flex w-full items-center px-3 py-1.5 text-left text-sm transition-colors hover:bg-accent active:bg-accent/70"
                >
                  {formatFolderName(folder.name)}
                </button>
              ))
            )}
          </AnimatedDiv>
        ) : null}
      </AnimatePresence>
    </div>
  );
}
