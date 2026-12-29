"use client";

import { useState } from "react";
import { Popover } from "radix-ui";
import { ChevronDown, EyeOff } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { useUiStore } from "@/stores/useUiStore";
import { Button } from "@/components/ui/button";
import type { ShownTrackers } from "@/lib/blockedTrackers";
import type { BlockedTracker } from "@/types/generated/BlockedTracker";

type Listed = { tracker: BlockedTracker; index: number };

/** The trackers by host, hosts and addresses in the message's order. */
function byHost(trackers: BlockedTracker[]): Map<string, Listed[]> {
  const groups = new Map<string, Listed[]>();
  trackers.forEach((tracker, index) => {
    const group = groups.get(tracker.host);
    if (group) group.push({ tracker, index });
    else groups.set(tracker.host, [{ tracker, index }]);
  });
  return groups;
}

/** One host: its name, and on click what was removed from it. */
function HostRow({
  host,
  group,
  shown,
  onShow,
}: {
  host: string;
  group: Listed[];
  shown: ShownTrackers;
  onShow?: (index: number, tracker: BlockedTracker) => void;
}) {
  const t = useTranslations("reader.trackers");
  const [open, setOpen] = useState(false);
  const service = group[0].tracker.service;
  // No host: an address the proxy cannot load.
  const canShow = !!onShow && !!host;
  return (
    <li className="rounded-md border border-border text-xs">
      <button
        type="button"
        aria-expanded={open}
        className="flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left hover:bg-accent active:bg-accent/70"
        onClick={() => setOpen(!open)}
      >
        <span className="min-w-0 flex-1 truncate font-medium">
          {host || group[0].tracker.url}
          {service && <span className="font-normal text-muted-foreground"> · {service}</span>}
        </span>
        {group.length > 1 && <span className="text-muted-foreground tabular-nums">{group.length}</span>}
        <ChevronDown aria-hidden className={cn("size-4 shrink-0 text-muted-foreground transition-transform", open && "rotate-180")} />
      </button>
      {open && (
        <div className="space-y-2 border-t border-border px-2.5 py-2">
          {canShow && <p className="text-muted-foreground">{t("hint")}</p>}
          <ul className="space-y-3">
            {group.map(({ tracker, index }) => (
              <li key={index}>
                <div className="flex min-h-6 items-center justify-between gap-2">
                  <span>{t(`kind.${tracker.kind}`)}</span>
                  {canShow && (
                    <Button
                      variant="outline"
                      size="sm"
                      className="h-6 shrink-0 text-xs"
                      disabled={shown.has(index)}
                      onClick={() => onShow(index, tracker)}
                    >
                      {shown.has(index) ? t("shown") : t("show")}
                    </Button>
                  )}
                </div>
                <p className="mt-1 text-[11px] break-all text-muted-foreground select-text">{tracker.url}</p>
              </li>
            ))}
          </ul>
        </div>
      )}
    </li>
  );
}

/**
 * On the From line when the image proxy removed tracking images from the
 * message: how many (on phones only the icon, which leaves room for the date),
 * and their hosts on click, each opening to its addresses. The addresses are text,
 * never links: opening one would tell the sender what the proxy kept back.
 * `onShow` puts one image back in the message, by its index; left out while the message's
 * HTML is not on screen.
 */
export function BlockedTrackersMark({
  trackers,
  shown,
  onShow,
}: {
  trackers: BlockedTracker[] | undefined;
  shown: ShownTrackers;
  onShow?: (index: number, tracker: BlockedTracker) => void;
}) {
  const t = useTranslations("reader.trackers");
  const shouldAnimate = useUiStore((s) => s.effectiveAnimationMode) !== "off";
  if (!trackers?.length) return null;
  const label = t("blocked", { count: trackers.length });
  const canShow = !!onShow && trackers.some((tracker) => tracker.host);

  return (
    <Popover.Root>
      <Popover.Trigger asChild>
        <button
          type="button"
          aria-label={label}
          title={label}
          data-testid="blocked-trackers-mark"
          className="flex h-7 min-w-7 shrink-0 items-center justify-center gap-1 rounded-md px-1 text-xs text-muted-foreground tabular-nums hover:bg-accent active:bg-accent/70"
        >
          <EyeOff className="size-4" />
          <span className="hidden sm:inline">{trackers.length}</span>
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          className={cn(
            "z-50 max-h-[min(24rem,var(--radix-popover-content-available-height))] w-80 max-w-[calc(100vw-1rem)] overflow-y-auto rounded-lg border border-border bg-background p-3 shadow-lg",
            shouldAnimate &&
              "duration-150 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95",
          )}
          side="bottom"
          align="end"
          sideOffset={6}
          collisionPadding={8}
        >
          <p className="text-sm font-medium">{label}</p>
          {!canShow && <p className="mt-1 text-xs text-muted-foreground">{t("description")}</p>}
          <ul className="mt-2 space-y-1.5">
            {[...byHost(trackers)].map(([host, group]) => (
              <HostRow key={host} host={host} group={group} shown={shown} onShow={onShow} />
            ))}
          </ul>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
