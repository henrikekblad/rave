"use client";

import { useEffect, useRef } from "react";
import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { apiGet, apiPut } from "@/lib/api";
import { browserTimeZone, forgetLocalQuietHours, localQuietHours } from "@/lib/doNotDisturb";
import { translate } from "@/lib/i18n";

export interface NotificationPreferences {
  enabled: boolean;
  sound: boolean;
  folders: string[];
  updated_at: string;
  /** Chat messages notify (Settings → Chat); apart from mail's `enabled`. */
  chat_enabled?: boolean;
  /** Networks whose chats do not notify (`matrix`: rooms not bridged). */
  chat_muted_networks?: string[];
  /** Network logins whose chats do not notify: `<network>:<login id>`, lower case. */
  chat_muted_logins?: string[];
  /** Pictures in notifications: the sender's picture and a chat picture's thumbnail (on unless off; older servers leave it out). */
  pictures?: boolean;
  /** The Android app shows mail from a contact with a photo as a conversation (on unless off; needs `pictures`; older servers leave it out). */
  mail_conversations?: boolean;
  /** Calendar and task reminders notify; until set, as `enabled` (older servers leave it out: use `enabled`). */
  reminders_enabled?: boolean;
  /** Shared boards notify (each board's level apart); until set, as `enabled`. */
  boards_enabled?: boolean;
  /** Notices about the account (new access, a token ending, a webhook turned off); until set, as `enabled`. */
  notices_enabled?: boolean;
  /** Do not disturb, on the server for every device (older servers leave it out). */
  dnd?: DoNotDisturb;
  /** Do not disturb was ever saved (a browser brings its old local quiet hours over only when not). */
  dnd_saved?: boolean;
}

/** Do not disturb: no notifications between `start` and `end` ("HH:MM"; overnight when start is later). */
export interface DoNotDisturb {
  on: boolean;
  start: string;
  end: string;
  /** The zone the times are in when the calendar has none (the browser's when saved). */
  tz?: string;
  /** "Mute everything for a while": quiet until then (ms), window on or not. */
  until?: number;
}

export interface DoNotDisturbChange {
  on?: boolean;
  start?: string;
  end?: string;
  tz?: string;
  /** Until then (ms, at most 8 days ahead); 0 ends it. */
  until?: number;
}

interface UpdateNotificationPreferences {
  enabled?: boolean;
  sound?: boolean;
  folders?: string[];
  chat_enabled?: boolean;
  chat_muted_networks?: string[];
  chat_muted_logins?: string[];
  pictures?: boolean;
  mail_conversations?: boolean;
  reminders_enabled?: boolean;
  boards_enabled?: boolean;
  notices_enabled?: boolean;
  dnd?: DoNotDisturbChange;
}

export function useNotificationPreferences() {
  return useQuery({
    queryKey: ["notification-preferences"],
    queryFn: () => apiGet<NotificationPreferences>("/settings/notifications"),
  });
}

export function useUpdateNotificationPreferences() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (data: UpdateNotificationPreferences) =>
      apiPut<NotificationPreferences>(
        "/settings/notifications",
        data as Record<string, unknown>,
      ),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["notification-preferences"] });
    },
  });
}

/** A send of the browser's old quiet hours is under way (two callers mounted at once send one). */
let quietHoursSending = false;

/**
 * At app start: quiet hours this browser kept before they moved to the
 * server are sent there (when Do not disturb was never saved; else the old
 * copy just goes), so they hold without a visit to Settings → Notifications.
 * Once per mount, one send at a time whoever calls it; the local copy goes
 * when it is on the server, so later calls find nothing. A failed send is
 * tried again at the next start.
 */
export function useImportLocalQuietHours(prefs: NotificationPreferences | undefined) {
  const { mutateAsync } = useUpdateNotificationPreferences();
  const looked = useRef(false);
  const known = !!prefs?.dnd;
  const saved = !!prefs?.dnd_saved;
  useEffect(() => {
    // Older servers keep no Do not disturb: nothing to send it to.
    if (looked.current || !known) return;
    looked.current = true;
    const local = localQuietHours();
    if (!local) return;
    if (saved) {
      // Already set for every device: the old local copy goes.
      forgetLocalQuietHours();
      return;
    }
    if (quietHoursSending) return;
    quietHoursSending = true;
    // The promise settles also when the caller is gone by then.
    mutateAsync({ dnd: { on: true, start: local.start, end: local.end, tz: browserTimeZone() } })
      .then(() => {
        forgetLocalQuietHours();
        toast(translate("settings.notifications")("doNotDisturbImported"));
      })
      .catch(() => {
        // Kept locally: tried again at the next start.
      })
      .finally(() => {
        quietHoursSending = false;
      });
  }, [known, saved, mutateAsync]);
}
