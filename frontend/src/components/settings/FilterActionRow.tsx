"use client";

import { useState } from "react";
import { Folder, Trash2 } from "lucide-react";
import type { FilterAction, SaveFilesOptions } from "@/types/filter";
import { useFileDetail } from "@/hooks/useFiles";
import { SAVE_FILES, saveFilesAction, saveFilesOptions } from "@/lib/filterSaveFiles";
import { FolderPickerDialog } from "@/components/files/FolderPickerDialog";
import { SAVED_FROM_MAIL } from "@/components/files/SaveToFilesDialog";
import { cn } from "@/lib/utils";
import { decodeImapUtf7 } from "@/lib/imapUtf7";
import { useTranslations } from "@/lib/i18n";
import type { Webhook } from "@/hooks/useWebhooks";

/** The action that sends a matching message's sender and subject to one of the user's webhooks. */
export const NOTIFY_WEBHOOK = "notify_webhook" as const;

/** What the dialog knows of the webhooks (`useFilterWebhooks`). */
export interface FilterWebhooks {
  /** Webhooks are on on this server. */
  available: boolean;
  /** Those that take mail from filter rules (`message.filtered`); undefined while loading. */
  hooks: Webhook[] | undefined;
}

// One action of a filter rule in its dialog (FilterRuleDialog): its type and what it needs.

// ---------------------------------------------------------------------------
// Save attachments to Files: folder, which attachments, tag
// ---------------------------------------------------------------------------

const SELECT_CLASS = "rounded-md border border-border bg-background px-2 py-1.5 text-sm focus:outline-none focus:ring-2 focus:ring-primary/50";

function SaveFilesFields({
  action,
  tags,
  onChange,
}: {
  action: FilterAction;
  tags: { id: string; name: string }[];
  onChange: (a: FilterAction) => void;
}) {
  const t = useTranslations("settings.filters");
  const tf = useTranslations("files");
  const options = saveFilesOptions(action);
  const [picking, setPicking] = useState(false);
  const set = (o: SaveFilesOptions) => onChange(saveFilesAction(o));
  const chosen = options.folder_id !== undefined && options.folder_id > 0 ? options.folder_id : null;
  const { data: detail, isError } = useFileDetail(chosen);
  // No folder: *Saved from mail* (made when missing); 0: the top of My files.
  const folderName =
    options.folder_id === undefined ? SAVED_FROM_MAIL
    : options.folder_id === 0 ? tf("myFiles")
    : isError || detail?.file.trashed_at ? t("saveFiles.folderGone")
    : (detail?.file.name ?? "…");
  return (
    <>
      <button
        type="button"
        onClick={() => setPicking(true)}
        title={t("saveFiles.folder")}
        aria-label={`${t("saveFiles.folder")}: ${folderName}`}
        data-testid="save-files-folder"
        className={cn(SELECT_CLASS, "inline-flex max-w-56 items-center gap-1.5 hover:bg-accent")}
      >
        <Folder className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
        <span className="truncate">{folderName}</span>
      </button>
      <select
        value={options.kinds}
        onChange={(e) => set({ ...options, kinds: e.target.value as SaveFilesOptions["kinds"] })}
        aria-label={t("saveFiles.kinds")}
        className={SELECT_CLASS}
      >
        <option value="pdf">{t("saveFiles.kindPdf")}</option>
        <option value="pdf_images">{t("saveFiles.kindPdfImages")}</option>
        <option value="all">{t("saveFiles.kindAll")}</option>
      </select>
      <select
        value={options.tag_id ?? ""}
        onChange={(e) =>
          set({
            kinds: options.kinds,
            ...(options.folder_id !== undefined ? { folder_id: options.folder_id } : {}),
            ...(e.target.value ? { tag_id: e.target.value } : {}),
          })
        }
        aria-label={t("saveFiles.tag")}
        className={SELECT_CLASS}
      >
        <option value="">{t("saveFiles.noTag")}</option>
        {tags.map((tag) => (
          <option key={tag.id} value={tag.id}>{tag.name}</option>
        ))}
      </select>
      <p className="basis-full text-xs text-muted-foreground">{t("saveFiles.hint")}</p>
      {picking && (
        <FolderPickerDialog
          title={t("saveFiles.chooseFolder")}
          confirmLabel={t("saveFiles.useFolder")}
          initial={chosen}
          testId="save-files-folder-picker"
          onClose={() => setPicking(false)}
          onPick={(folder) => {
            setPicking(false);
            // The top of My files is 0 (no folder at all is *Saved from mail*).
            set({ ...options, folder_id: folder ?? 0 });
          }}
        />
      )}
    </>
  );
}

// ---------------------------------------------------------------------------
// Notify a webhook: which one
// ---------------------------------------------------------------------------

function NotifyWebhookFields({
  action,
  webhooks,
  onChange,
}: {
  action: FilterAction;
  webhooks: FilterWebhooks;
  onChange: (a: FilterAction) => void;
}) {
  const t = useTranslations("settings.filters");
  const hooks = webhooks.hooks ?? [];
  const value = action.action_value ?? "";
  const known = hooks.some((h) => h.id === value);
  return (
    <>
      {hooks.length > 0 || value ? (
        <select
          value={value}
          onChange={(e) => onChange({ ...action, action_value: e.target.value || null })}
          aria-label={t("notifyWebhook.webhook")}
          className={SELECT_CLASS}
          data-testid="notify-webhook-select"
        >
          {!value && <option value="">{t("notifyWebhook.webhook")}</option>}
          {/* A hook deleted or unticked since the rule was saved: shown, so the rule can be changed. */}
          {value && !known && webhooks.hooks !== undefined && <option value={value}>{t("notifyWebhook.unknown")}</option>}
          {hooks.map((h) => (
            <option key={h.id} value={h.id}>{h.enabled ? h.name : t("notifyWebhook.off", { name: h.name })}</option>
          ))}
        </select>
      ) : null}
      {webhooks.hooks !== undefined && hooks.length === 0 && (
        <span className="text-xs text-muted-foreground" data-testid="notify-webhook-none">
          {t("notifyWebhook.none")}{" "}
          <a href="#/settings/webhooks" className="text-primary hover:underline">{t("notifyWebhook.setUp")}</a>
        </span>
      )}
      <p className="basis-full text-xs text-muted-foreground">{t("notifyWebhook.hint")}</p>
    </>
  );
}

// ---------------------------------------------------------------------------
// ActionRow
// ---------------------------------------------------------------------------

export function ActionRow({
  action,
  folders,
  tags,
  onChange,
  onRemove,
  canRemove,
  filesEnabled = false,
  webhooks = { available: false, hooks: undefined },
}: {
  action: FilterAction;
  folders: string[];
  tags: { id: string; name: string }[];
  onChange: (a: FilterAction) => void;
  onRemove: () => void;
  canRemove: boolean;
  /**
   * Files is on: "Save attachments to Files" is offered, also for a
   * server-side Sieve script (a comment there; Rave does the saving).
   */
  filesEnabled?: boolean;
  /** Webhooks are on: "Notify a webhook" is offered, also for a server-side Sieve script (a comment there too). */
  webhooks?: FilterWebhooks;
}) {
  const t = useTranslations("settings.filters");
  const offerSaveFiles = filesEnabled || action.action_type === SAVE_FILES;
  const offerNotify = webhooks.available || action.action_type === NOTIFY_WEBHOOK;
  return (
    <div className="flex flex-wrap items-center gap-2">
      <select
        value={action.action_type}
        onChange={(e) => {
          const type = e.target.value as FilterAction["action_type"];
          onChange(
            type === SAVE_FILES ? saveFilesAction({ kinds: "pdf" })
            // The only webhook there is, if there is one.
            : type === NOTIFY_WEBHOOK ? { action_type: type, action_value: webhooks.hooks?.length === 1 ? webhooks.hooks[0].id : null }
            : { action_type: type, action_value: null },
          );
        }}
        aria-label={t("actionType")}
        className="rounded-md border border-border bg-background px-2 py-1.5 text-sm focus:outline-none focus:ring-2 focus:ring-primary/50"
      >
        <option value="move">{t("actions.move")}</option>
        <option value="mark_read">{t("actions.markRead")}</option>
        <option value="mark_starred">{t("actions.markStarred")}</option>
        <option value="delete">{t("actions.delete")}</option>
        {/* In Sieve mode a tag is written as `addflag "<keyword>"`. */}
        <option value="tag">{t("actions.tag")}</option>
        <option value="forward">{t("actions.forward")}</option>
        {offerSaveFiles && <option value={SAVE_FILES}>{t("actions.saveFiles")}</option>}
        {offerNotify && <option value={NOTIFY_WEBHOOK}>{t("actions.notifyWebhook")}</option>}
      </select>

      {action.action_type === SAVE_FILES && <SaveFilesFields action={action} tags={tags} onChange={onChange} />}
      {action.action_type === NOTIFY_WEBHOOK && <NotifyWebhookFields action={action} webhooks={webhooks} onChange={onChange} />}

      {action.action_type === "move" && (
        <select
          value={action.action_value ?? ""}
          onChange={(e) => onChange({ ...action, action_value: e.target.value || null })}
          aria-label={t("actionFolder")}
          className="rounded-md border border-border bg-background px-2 py-1.5 text-sm focus:outline-none focus:ring-2 focus:ring-primary/50"
        >
          <option value="">{t("selectFolder")}</option>
          {folders.map((f) => (
            <option key={f} value={f}>{decodeImapUtf7(f)}</option>
          ))}
        </select>
      )}

      {action.action_type === "tag" && (
        <select
          value={action.action_value ?? ""}
          onChange={(e) => onChange({ ...action, action_value: e.target.value || null })}
          aria-label={t("actionTag")}
          className="rounded-md border border-border bg-background px-2 py-1.5 text-sm focus:outline-none focus:ring-2 focus:ring-primary/50"
        >
          <option value="">{t("selectTag")}</option>
          {tags.map((tag) => (
            <option key={tag.id} value={tag.id}>{tag.name}</option>
          ))}
        </select>
      )}

      {action.action_type === "forward" && (
        <input
          type="email"
          value={action.action_value ?? ""}
          onChange={(e) => onChange({ ...action, action_value: e.target.value || null })}
          placeholder="email@example.com"
          aria-label={t("forwardTo")}
          className="flex-1 min-w-44 rounded-md border border-border bg-background px-2 py-1.5 text-sm focus:outline-none focus:ring-2 focus:ring-primary/50"
        />
      )}

      {canRemove && (
        <button
          type="button"
          onClick={onRemove}
          className="text-muted-foreground hover:text-destructive"
          aria-label={t("removeAction")}
        >
          <Trash2 className="size-3.5" />
        </button>
      )}
    </div>
  );
}
