"use client";

import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { apiGet, apiPut } from "@/lib/api";
import { useServerCapability } from "@/hooks/usePgp";
import type { AnimationMode } from "@/lib/motion/config";
import type { ReadingPanePosition } from "@/stores/useUiStore";
import type { ReaderSwipeAction, SwipeAction } from "@/lib/swipe";
import type { ShortcutPresetId } from "@/lib/shortcuts/presets";

export interface DisplayPreferences {
  density: "compact" | "comfortable";
  theme: "light" | "dark" | "system";
  language: string;
  compose_format: "html" | "text";
  animation_mode?: AnimationMode | null;
  deep_index: boolean;
  updated_at: string;
  mobile_nav_style?: string | null;
  mobile_nav_tabs?: string | null;
  mobile_compose?: string | null;
  /** What swiping a message row right / left does on a phone (lib/swipe.ts). */
  swipe_right?: SwipeAction;
  swipe_left?: SwipeAction;
  /** The same for an opened message: back to the list, previous or next message. */
  reader_swipe_right?: ReaderSwipeAction;
  reader_swipe_left?: ReaderSwipeAction;
  /** Seconds to wait before actually sending (0 = send immediately). */
  undo_send_delay: number;
  /** How dates are written: the browser's way or ISO (2026-12-03 14:00). */
  date_format?: "browser" | "iso";
  /** Colour palette (lib/palette.ts) and the custom palette's accent and tone. */
  palette?: string;
  custom_accent?: string;
  custom_tint?: string;
  /** Layout: where the reading pane sits, conversations in the list, and
   *  when an opened message is marked read (0 = when opened, -1 = never). */
  reading_pane?: ReadingPanePosition;
  conversation_view?: boolean;
  mark_read_delay?: number;
  /** The archive folder's years in the folder tree (on unless switched off). */
  archive_by_year?: boolean;
  /** The inbox's mail per connected account under it in the folder tree (on unless switched off). */
  inbox_by_account?: boolean;
  /** Automatic email theme, light-designed mail in the dark app theme: dim (default), invert or show. */
  light_emails_dark?: "dim" | "invert" | "show";
  /** Keyboard shortcut set: gmail (default), outlook, thunderbird or off. */
  keyboard_shortcuts?: ShortcutPresetId;
  /** Quick filter chips shown above the list (lib/quickFilters.ts): null = all, "" = none, else a comma list. */
  quick_filters?: string | null;
  /** Where sender images come from (lib/senderImages.ts): a comma list, "" = none. */
  sender_images?: string;
  /** Sender circles in the message list: phones (default on), wider layouts (default off). */
  list_avatars_phone?: boolean;
  list_avatars_wide?: boolean;
}

interface UpdateDisplayPreferences {
  density?: "compact" | "comfortable";
  theme?: "light" | "dark" | "system";
  language?: string;
  compose_format?: "html" | "text";
  animation_mode?: AnimationMode | null;
  deep_index?: boolean;
  mobile_nav_style?: string | null;
  mobile_nav_tabs?: string | null;
  mobile_compose?: string | null;
  swipe_right?: SwipeAction;
  swipe_left?: SwipeAction;
  reader_swipe_right?: ReaderSwipeAction;
  reader_swipe_left?: ReaderSwipeAction;
  undo_send_delay?: number;
  date_format?: "browser" | "iso";
  palette?: string;
  custom_accent?: string;
  custom_tint?: string;
  reading_pane?: ReadingPanePosition;
  conversation_view?: boolean;
  mark_read_delay?: number;
  /** The archive folder's years in the folder tree (on unless switched off). */
  archive_by_year?: boolean;
  /** The inbox's mail per connected account under it in the folder tree (on unless switched off). */
  inbox_by_account?: boolean;
  /** Automatic email theme, light-designed mail in the dark app theme: dim (default), invert or show. */
  light_emails_dark?: "dim" | "invert" | "show";
  keyboard_shortcuts?: ShortcutPresetId;
  /** null goes back to the default (all chips). */
  quick_filters?: string | null;
  sender_images?: string;
  list_avatars_phone?: boolean;
  list_avatars_wide?: boolean;
}

/** Tabs shown next to Mail on phones until the user chooses (Settings › Mobile). */
export const DEFAULT_MOBILE_NAV_TABS = ["calendar"];

/** Safely parse the mobile_nav_tabs JSON array. Never set (null): the default tabs. Malformed input returns []. */
export function parseMobileNavTabs(raw: string | null | undefined): string[] {
  if (raw == null) return [...DEFAULT_MOBILE_NAV_TABS];
  try {
    return JSON.parse(raw);
  } catch {
    return [];
  }
}

/**
 * In the public demo every visitor shares one account, so display choices
 * (theme, density, language, shortcut set, ...) stay in this browser instead
 * of changing the demo for everyone; the server's values are the start.
 */
const DEMO_KEY = "rave-demo-display";

function demoOverrides(): Partial<DisplayPreferences> {
  try {
    return JSON.parse(localStorage.getItem(DEMO_KEY) ?? "{}") as Partial<DisplayPreferences>;
  } catch {
    return {};
  }
}

export function useDisplayPreferences() {
  const demo = useServerCapability("demo", false);
  return useQuery({
    queryKey: ["display-preferences"],
    queryFn: () => apiGet<DisplayPreferences>("/settings/display"),
    // Applied on read, so it holds also when the demo capability arrives
    // after the preferences.
    select: demo ? (prefs: DisplayPreferences) => ({ ...prefs, ...demoOverrides() }) : undefined,
  });
}

export function useUpdateDisplayPreferences() {
  const queryClient = useQueryClient();
  const demo = useServerCapability("demo", false);
  return useMutation({
    mutationFn: async (data: UpdateDisplayPreferences) => {
      const current = queryClient.getQueryData<DisplayPreferences>(["display-preferences"]);
      if (demo && current) {
        try {
          localStorage.setItem(DEMO_KEY, JSON.stringify({ ...demoOverrides(), ...(data as Partial<DisplayPreferences>) }));
        } catch {
          // Storage blocked: nothing to keep the choice in.
        }
        // The server's values stay as they are; a new object re-runs `select`.
        return { ...current };
      }
      return apiPut<DisplayPreferences>(
        "/settings/display",
        data as Record<string, unknown>,
      );
    },
    onSuccess: (result) => {
      queryClient.setQueryData(["display-preferences"], result);
    },
  });
}
