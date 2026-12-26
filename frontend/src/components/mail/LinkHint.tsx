"use client";

import { createPortal } from "react-dom";
import { AlertTriangle } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import { confirmDialog } from "@/components/shared/confirmStore";
import type { LinkVerdict } from "@/lib/linkCheck";
import type { LinkHintState } from "./mailLinkGuard";

type Translate = ReturnType<typeof useTranslations<"reader.links">>;

/** Longest target shown in the hint; the rest is cut with an ellipsis. */
const MAX_SHOWN = 200;

/** What is wrong with a link, in words (`t`: `useTranslations("reader.links")`); empty when nothing is. */
export function linkWarnings(t: Translate, v: LinkVerdict): string[] {
  const out: string[] = [];
  if (v.textHost) out.push(t("mismatch", { shown: v.textHost, host: v.shownHost }));
  if (v.warning && v.like) out.push(t("lookalike", { host: v.shownHost, like: v.like }));
  else if (v.warning) out.push(t("mixedScript", { host: v.shownHost }));
  if (v.unchecked) out.push(t("unchecked", { host: v.shownHost }));
  return out;
}

/** Asks before a suspicious link opens: what is wrong, and where it goes. True to open it. */
export function confirmSuspiciousLink(t: Translate, v: LinkVerdict): Promise<boolean> {
  return confirmDialog({
    title: t("confirmTitle"),
    message: `${linkWarnings(t, v).join("\n")}\n\n${cut(v.shown)}`,
    confirmLabel: t("confirmGoOn"),
    destructive: true,
  });
}

function cut(s: string): string {
  return s.length > MAX_SHOWN ? `${s.slice(0, MAX_SHOWN)}…` : s;
}

/**
 * Where a link goes, under it: the real target (behind the link proxy, its
 * host as lib/linkCheck shows it) and what is wrong with it. Drawn in the
 * page (a portal), so a mail's styles cannot hide or fake it.
 */
export function LinkHint({ hint }: { hint: LinkHintState }) {
  const t = useTranslations("reader.links");
  if (typeof document === "undefined") return null;
  const { verdict, at } = hint;
  const warnings = linkWarnings(t, verdict);
  const width = Math.min(512, window.innerWidth - 16);
  const left = Math.max(8, Math.min(at.x, window.innerWidth - width - 8));
  const top = Math.min(at.y, window.innerHeight - 80);
  return createPortal(
    <div
      role="tooltip"
      data-testid="link-hint"
      className="pointer-events-none fixed z-[80] rounded-md border border-border bg-popover px-2 py-1 text-xs text-popover-foreground shadow-md"
      style={{ left, top, maxWidth: width }}
    >
      <div className="break-all font-mono">{cut(verdict.shown)}</div>
      {warnings.map((w) => (
        <div key={w} className="mt-0.5 flex items-start gap-1 text-amber-700 dark:text-amber-400">
          <AlertTriangle className="mt-px size-3 shrink-0" aria-hidden />
          <span>{w}</span>
        </div>
      ))}
    </div>,
    document.body,
  );
}
