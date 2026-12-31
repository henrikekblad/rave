"use client";

import { Dialog } from "radix-ui";
import { Maximize2, Minimize2, PanelRight, PictureInPicture2, Trash2, X } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import type { ComposeWindow } from "./useComposeWindow";

/**
 * The title bar: the title and whether the draft is saved, the window buttons
 * (dock, full screen, collapse), Discard on phones and Close. Drag it to move
 * the window on the desktop.
 */
export function ComposeHeader({
  mode,
  win,
  saveError,
  unsaved,
  onDiscard,
}: {
  mode: "new" | "reply" | "forward";
  win: ComposeWindow;
  saveError: string | null;
  unsaved: boolean;
  onDiscard: () => void;
}) {
  const t = useTranslations("compose");
  const tc = useTranslations("common");
  const { isMobile, expanded, setExpanded, floating, pane, canDock, windowed, toWindow, toFull, toPane } = win;
  return (
    <div
      className="flex items-center justify-between border-b border-border px-4 py-3"
      onClick={isMobile && !expanded ? () => setExpanded(true) : undefined}
      onPointerDown={windowed ? floating.dragProps.onPointerDown : undefined}
      onDoubleClick={
        isMobile
          ? undefined
          : (e) => {
              if ((e.target as HTMLElement).closest("button, input, a")) return;
              if (expanded) toWindow();
              else toFull();
            }
      }
      style={isMobile && !expanded ? { cursor: "pointer" } : windowed ? floating.dragProps.style : undefined}
    >
      <div className="flex items-center gap-2">
        <Dialog.Title className="text-sm font-semibold">
          {t("title", { mode })}
        </Dialog.Title>
        {saveError ? (
          <span className="text-xs text-destructive" title={saveError} data-testid="compose-not-saved">
            {t("notSaved")}
          </span>
        ) : (
          unsaved && (
            <span className="size-1.5 rounded-full bg-muted-foreground/50" title={t("unsavedChanges")} />
          )
        )}
      </div>
      <div className="flex items-center gap-1">
        {canDock && (
          <button
            type="button"
            data-testid={pane ? "compose-pop-out" : "compose-dock"}
            onClick={(e) => { e.stopPropagation(); if (pane) toWindow(); else toPane(); }}
            className="hidden md:flex rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
            title={pane ? t("popOut") : t("dockInPane")}
            aria-label={pane ? t("popOut") : t("dockInPane")}
          >
            {pane ? <PictureInPicture2 className="size-4" /> : <PanelRight className="size-4" />}
          </button>
        )}
        <button
          type="button"
          data-testid="compose-maximize"
          onClick={(e) => { e.stopPropagation(); if (expanded) toWindow(); else toFull(); }}
          className="hidden md:flex rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
          title={expanded ? t("minimize") : t("maximize")}
        >
          {expanded ? (
            <Minimize2 className="size-4" />
          ) : (
            <Maximize2 className="size-4" />
          )}
        </button>
        {isMobile && expanded && (
          <button
            onClick={() => setExpanded(false)}
            className="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
            title={t("collapse")}
          >
            <Minimize2 className="size-4" />
          </button>
        )}
        {isMobile && (
          // On phones the footer scrolls sideways and its Discard is off screen.
          <button
            type="button"
            onClick={onDiscard}
            className="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
            title={tc("discard")}
            aria-label={tc("discard")}
            data-testid="compose-discard-header"
          >
            <Trash2 className="size-4" />
          </button>
        )}
        <Dialog.Close asChild>
          <button
            className="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
            title={tc("close")}
          >
            <X className="size-4" />
          </button>
        </Dialog.Close>
      </div>
    </div>
  );
}
