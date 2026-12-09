"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { ChevronDown, Forward, Paperclip } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ActionTooltip } from "./ActionTooltip";
import { useMenuKeyboard } from "@/hooks/useMenuKeyboard";
import { useTranslations } from "@/lib/i18n";

const ITEM_CLASS =
  "flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm transition-colors hover:bg-accent focus-visible:bg-accent focus-visible:outline-none active:bg-accent/70 disabled:pointer-events-none disabled:opacity-40";

/**
 * Forward, as a split button: the button forwards as always, its arrow opens
 * a menu with Forward and Forward as attachment.
 */
export function ForwardMenu({
  disabled,
  showLabel,
  size,
  tooltip,
  onForward,
  onForwardAsAttachment,
}: {
  disabled: boolean;
  showLabel: boolean;
  size: "sm" | "icon-sm";
  /** The button's tooltip (with its shortcut). */
  tooltip: string;
  onForward: () => void;
  onForwardAsAttachment: () => void;
}) {
  const t = useTranslations("reader.actions");
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const arrowRef = useRef<HTMLButtonElement>(null);

  const closeAndFocus = useCallback(() => {
    setOpen(false);
    arrowRef.current?.focus();
  }, []);
  useMenuKeyboard(menuRef, open, closeAndFocus);

  useEffect(() => {
    if (!open) return;
    function onDown(e: MouseEvent) {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    }
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [open]);

  const run = (action: () => void) => {
    setOpen(false);
    action();
  };

  const more = t("forwardOptions");
  return (
    <div ref={ref} className="relative flex shrink-0 items-center">
      <ActionTooltip label={tooltip}>
        <Button aria-label={t("forward")} variant="ghost" size={size} className="shrink-0 gap-1.5 rounded-r-none" disabled={disabled} onClick={onForward}>
          <Forward className="size-4" />
          {showLabel && <span>{t("forward")}</span>}
        </Button>
      </ActionTooltip>
      <ActionTooltip label={more}>
        <Button
          ref={arrowRef}
          aria-label={more}
          aria-haspopup="menu"
          aria-expanded={open}
          variant="ghost"
          size="sm"
          className="h-8 w-5 shrink-0 rounded-l-none px-0 has-[>svg]:px-0"
          disabled={disabled}
          onClick={() => setOpen((o) => !o)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && !open) {
              e.preventDefault();
              setOpen(true);
            }
          }}
        >
          <ChevronDown className="size-3.5" />
        </Button>
      </ActionTooltip>

      {open && (
        <div
          ref={menuRef}
          role="menu"
          aria-label={more}
          className="absolute left-0 top-full z-50 mt-1 min-w-[200px] rounded-md border border-border bg-popover py-1 shadow-md"
        >
          <button type="button" role="menuitem" data-menu-item onClick={() => run(onForward)} className={ITEM_CLASS}>
            <Forward className="size-3.5" />
            <span className="flex-1">{t("forward")}</span>
          </button>
          <button type="button" role="menuitem" data-menu-item onClick={() => run(onForwardAsAttachment)} className={ITEM_CLASS}>
            <Paperclip className="size-3.5" />
            <span className="flex-1">{t("forwardAsAttachment")}</span>
          </button>
        </div>
      )}
    </div>
  );
}
