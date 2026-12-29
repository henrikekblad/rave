"use client";

import { Popover } from "radix-ui";
import { EyeOff } from "lucide-react";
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

/**
 * On the From line when the image proxy removed tracking images from the
 * message: how many (on phones only the icon, which leaves room for the date),
 * and their addresses on click. The addresses are text,
 * never links: opening one would tell the sender what the proxy kept back.
 * `onShow` puts one image back in the message; left out while the message's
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
          <p className="mt-1 text-xs text-muted-foreground">{canShow ? t("hint") : t("description")}</p>
          {[...byHost(trackers)].map(([host, group]) => (
            <div key={host} className="mt-2 border-t border-border pt-2 text-xs">
              {host && (
                <p className="font-medium break-all">
                  {host}
                  {group[0].tracker.service && (
                    <span className="font-normal text-muted-foreground"> · {group[0].tracker.service}</span>
                  )}
                </p>
              )}
              <ul className="mt-1 space-y-2">
                {group.map(({ tracker, index }) => (
                  <li key={index} className="flex items-start gap-2">
                    <div className="min-w-0 flex-1">
                      <p>{t(`kind.${tracker.kind}`)}</p>
                      <p className="text-[11px] break-all text-muted-foreground select-text">{tracker.url}</p>
                    </div>
                    {/* No host: an address the proxy cannot load. */}
                    {onShow && host && (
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
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
