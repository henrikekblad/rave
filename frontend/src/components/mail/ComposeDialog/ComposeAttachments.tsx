"use client";

import { Paperclip, Upload, X } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import type { ComposeAttachment } from "@/stores/useComposeStore";
import { formatFileSize } from "./utils";

/** Over the whole window while files are dragged onto it. */
export function DropOverlay() {
  const t = useTranslations("compose");
  return (
    <div className="absolute inset-0 z-10 flex flex-col items-center justify-center rounded-xl bg-background/90 backdrop-blur-sm">
      <Upload className="size-10 text-primary" />
      <p className="mt-3 text-sm font-medium text-foreground">
        {t("dropFiles")}
      </p>
      <p className="mt-1 text-xs text-muted-foreground">
        {t("dropFilesHint")}
      </p>
    </div>
  );
}

/** The files on the message, each to preview or remove. */
export function AttachmentChips({
  attachments,
  onPreview,
  onRemove,
}: {
  attachments: ComposeAttachment[];
  onPreview: (id: string) => void;
  onRemove: (id: string) => void;
}) {
  const t = useTranslations("compose");
  // Images placed in the text are shown there, not as attachments.
  if (!attachments.some((a) => !a.inline)) return null;
  return (
    <div className="flex max-h-24 flex-wrap gap-2 overflow-y-auto border-b border-border px-4 py-2">
      {attachments.filter((a) => !a.inline).map((att) => (
        <div
          key={att.id}
          className="flex items-center gap-1.5 rounded-md border border-border bg-accent/50 px-2 py-1 text-xs"
        >
          <button
            onClick={() => onPreview(att.id)}
            className="flex items-center gap-1.5 hover:text-foreground"
            title={t("previewAttachment")}
          >
            <Paperclip className="size-3 shrink-0 text-muted-foreground" />
            <span
              className="max-w-[150px] truncate"
              title={att.filename}
            >
              {att.filename}
            </span>
            <span className="text-muted-foreground">
              ({formatFileSize(att.size)})
            </span>
          </button>
          <button
            onClick={() => onRemove(att.id)}
            className="ml-0.5 rounded p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground"
            title={t("removeAttachment")}
          >
            <X className="size-3" />
          </button>
        </div>
      ))}
    </div>
  );
}
