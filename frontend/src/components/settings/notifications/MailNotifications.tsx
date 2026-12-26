"use client";

import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { useFolders } from "@/hooks/useFolders";
import { useMutedThreads, useUnmuteNow } from "@/hooks/useMute";
import { usePushDevices } from "@/hooks/useSessions";
import type { NotificationPreferences } from "@/hooks/useNotificationPreferences";
import { useUpdateNotificationPreferences } from "@/hooks/useNotificationPreferences";
import { decodeImapUtf7 } from "@/lib/imapUtf7";
import { formatDate } from "@/lib/i18n/format";
import { isNativeApp } from "@/lib/nativeBridge";
import { useTranslations } from "@/lib/i18n";
import { CheckRow, SettingsBlock, SettingsRow } from "../SettingsUi";
import { KindBlock } from "./KindBlock";

/**
 * Mail on Settings → Notifications: on or off, the folders that notify
 * (shared mailboxes' inboxes among them), mail from contacts as conversations
 * in the Android app (only where the app gets notifications), and the
 * conversations muted from their ⋯ menu.
 */
export function MailNotifications({ prefs }: { prefs: NotificationPreferences }) {
  const t = useTranslations("settings.notifications");
  const update = useUpdateNotificationPreferences();
  const { data: foldersData } = useFolders();
  const folders = foldersData?.folders ?? [];
  const { data: devices } = usePushDevices();
  const hasApp = isNativeApp() || !!devices?.some((d) => d.service === "app");
  const save = (data: { enabled?: boolean; folders?: string[]; mail_conversations?: boolean }) =>
    update.mutate(data, { onError: (e) => toast.error(t("updateFailed", { error: e.message })) });
  const toggleFolder = (name: string, add: boolean) =>
    save({ folders: add ? [...prefs.folders, name] : prefs.folders.filter((f) => f !== name) });

  return (
    <KindBlock id="setting-notifications" label={t("enabled")} description={t("enabledDescription")} on={prefs.enabled} onChange={(v) => save({ enabled: v })}>
      <SettingsBlock id="setting-notify-folders" label={t("folders")} description={t("foldersDescription")}>
        <div className="divide-y divide-border">
          {folders.map((folder) => {
            const checked = prefs.folders.includes(folder.name);
            return (
              <CheckRow key={folder.name} checked={checked} disabled={!prefs.enabled} onChange={() => toggleFolder(folder.name, !checked)}>
                {decodeImapUtf7(folder.name)}
              </CheckRow>
            );
          })}
        </div>
      </SettingsBlock>
      {hasApp && (
        <SettingsRow id="setting-mail-conversations" label={t("mailConversations")} description={t("mailConversationsDescription")}>
          <Switch
            aria-label={t("mailConversations")}
            checked={prefs.mail_conversations !== false}
            disabled={!prefs.enabled || prefs.pictures === false}
            onChange={(v) => save({ mail_conversations: v })}
          />
        </SettingsRow>
      )}
      <SettingsRow label={<span className="font-normal text-muted-foreground">{t("rows.mailComesBack")}</span>} />
      <MutedConversations />
    </KindBlock>
  );
}

/** The mail conversations muted from their ⋯ menu, each with Unmute. */
function MutedConversations() {
  const t = useTranslations("settings.notifications");
  const tm = useTranslations("mute");
  const tn = useTranslations("notifications");
  const { data } = useMutedThreads();
  const unmute = useUnmuteNow();
  const threads = data?.threads ?? [];
  return (
    <SettingsBlock
      id="setting-muted-conversations"
      label={t("rows.mutedConversations", { count: threads.length })}
      description={tm("muteHint")}
    >
      {threads.length === 0 ? (
        <p className="text-sm text-muted-foreground" data-testid="mail-muted-empty">
          {t("rows.mutedConversationsNone")}
        </p>
      ) : (
        <ul className="divide-y divide-border rounded-md border border-border" data-testid="mail-muted-list">
          {threads.map((th) => {
            const subject = th.subject || tn("noSubject");
            return (
              <li key={th.thread_id} className="flex items-center gap-3 px-3 py-2" data-testid="mail-muted-row">
                <div className="min-w-0 flex-1">
                  <div className="truncate text-sm">{subject}</div>
                  <div className="text-xs text-muted-foreground">{t("rows.mutedOn", { date: formatDate(new Date(th.muted_at)) })}</div>
                </div>
                <Button variant="outline" size="sm" aria-label={t("rows.unmuteNamed", { name: subject })} onClick={() => unmute({ threadIds: [th.thread_id] })}>
                  {tm("unmute")}
                </Button>
              </li>
            );
          })}
        </ul>
      )}
    </SettingsBlock>
  );
}
