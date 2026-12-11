"use client";

import { useEffect, useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useTranslations } from "@/lib/i18n";

interface LinkDialogProps {
  /** The link the selection already has ("" for none): filled in, and Remove link shown. */
  current: string;
  /** The address, "" to take the link off, or null when cancelled. */
  onDone: (url: string | null) => void;
}

/** Asks for a link's address in the editor (instead of the browser's prompt). */
export function LinkDialog({ current, onDone }: LinkDialogProps) {
  const t = useTranslations("compose.editor");
  const tc = useTranslations("common");
  const [url, setUrl] = useState(current);
  const input = useRef<HTMLInputElement>(null);
  const id = useId();

  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  // Caught first (window, capture phase) and stopped, so Esc does not also
  // reach the compose dialog (which it would close), as in ImageSizeDialog.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      onDone(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onDone]);

  // Rendered inside the compose dialog (not portalled to <body>): a click
  // outside the compose dialog closes it, and that included this one.
  return (
    <div className="fixed inset-0 z-[200] flex items-center justify-center bg-black/50 p-4" onClick={() => onDone(null)}>
      <div
        role="dialog"
        aria-label={t("link")}
        className="w-full max-w-sm rounded-lg border border-border bg-background p-4 shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 className="text-sm font-semibold">{t("link")}</h2>
        <label className="mt-3 block text-xs text-muted-foreground" htmlFor={id}>
          {t("linkPrompt")}
        </label>
        <Input
          ref={input}
          id={id}
          type="text"
          inputMode="url"
          autoComplete="off"
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            // Not a <form>: the editor may sit in one. Enter here sends nothing else.
            e.preventDefault();
            e.stopPropagation();
            if (url.trim()) onDone(url.trim());
          }}
          placeholder="https://"
          className="mt-1"
        />
        <div className="mt-4 flex items-center gap-2">
          {current && (
            <Button type="button" variant="ghost" size="sm" className="text-destructive" onClick={() => onDone("")}>
              {t("removeLink")}
            </Button>
          )}
          <div className="flex-1" />
          <Button type="button" variant="outline" size="sm" onClick={() => onDone(null)}>
            {tc("cancel")}
          </Button>
          <Button type="button" size="sm" disabled={!url.trim()} onClick={() => onDone(url.trim())}>
            {tc("ok")}
          </Button>
        </div>
      </div>
    </div>
  );
}
