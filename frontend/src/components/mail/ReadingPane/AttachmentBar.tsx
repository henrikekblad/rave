"use client";

import {
  AlertTriangle,
  File,
  FileArchive,
  FileAudio,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
  FolderInput,
  Info,
  Presentation,
  type LucideIcon,
} from "lucide-react";
import type { AttachmentRef } from "@/components/files/SaveToFilesDialog";
import { plainName, riskTexts, riskWarnings } from "@/lib/attachmentRisk";
import { dragOutHandler } from "@/lib/dragOut";
import { useTranslations } from "@/lib/i18n";
import { officeKind } from "@/lib/officeTypes";
import { isSmimePart } from "@/lib/smime";
import { cn } from "@/lib/utils";
import type { MessageDetail } from "@/types/message";
import type { useAttachmentGate } from "./useAttachmentGate";
import { formatFileSize } from "./utils";

function attachmentIcon(contentType: string, filename?: string | null): LucideIcon {
  const office = officeKind(contentType, filename);
  if (office === "spreadsheet") return FileSpreadsheet;
  if (office === "presentation") return Presentation;
  if (office === "document") return FileText;
  if (contentType.startsWith("image/")) return FileImage;
  if (contentType.startsWith("video/")) return FileVideo;
  if (contentType.startsWith("audio/")) return FileAudio;
  if (contentType === "application/pdf") return FileText;
  if (contentType.startsWith("text/")) return FileText;
  if (
    contentType === "application/zip" ||
    contentType === "application/x-zip-compressed" ||
    contentType === "application/x-tar" ||
    contentType === "application/x-gzip" ||
    contentType === "application/x-7z-compressed" ||
    contentType === "application/x-rar-compressed"
  ) return FileArchive;
  return File;
}

/**
 * The message's attachments as chips above its body: a click opens the
 * previewer at that one (`onOpen`), the folder button saves it to Files
 * (`onSaveToFiles`, when Files is on). Inline images, S/MIME parts and a
 * nameless twin of a named part are left out. Nothing when none is left.
 * A risky one (lib/attachmentRisk) has a warning mark with its reasons, and
 * `gate` asks before it is opened, saved or dragged out.
 */
export function AttachmentBar({
  message,
  filesOn,
  onOpen,
  onSaveToFiles,
  gate,
}: {
  message: MessageDetail;
  filesOn: boolean;
  onOpen: (index: number) => void;
  onSaveToFiles: (attachment: AttachmentRef) => void;
  gate: ReturnType<typeof useAttachmentGate>;
}) {
  const t = useTranslations("reader");
  const tr = useTranslations("reader.attachmentRisk");
  if (!message.attachments.some((a) => !a.inline && !isSmimePart(a, message.smime_status))) return null;
  return (
    <div className="flex shrink-0 gap-2 overflow-x-auto border-b border-border px-4 py-2">
      {message.attachments.map((att, i) => {
        // Images shown in the body are not listed again (as in Gmail).
        if (att.inline) return null;
        // Nor an S/MIME signature or encrypted blob: the notice above the body stands for it.
        if (isSmimePart(att, message.smime_status)) return null;
        // A nameless part with the same size as a named one is the same
        // content twice (calendar invitations carry the invite both as a
        // text/calendar body part and as invite.ics).
        if (!att.filename && message.attachments.some((o) => o !== att && o.filename && o.size === att.size)) return null;
        const Icon = attachmentIcon(att.content_type ?? "", att.filename);
        const name = att.filename ?? t("attachments.attachment");
        // Without the characters that reorder a name (invoice<U+202E>fdp.exe).
        const shown = plainName(name);
        const warned = riskWarnings(att).length > 0;
        const reasons = riskTexts(tr, att);
        const RiskIcon = warned ? AlertTriangle : Info;
        const chip = (
          <button
            key={att.id}
            type="button"
            onClick={() => gate.run(att, () => onOpen(i))}
            title={reasons.length > 0 ? reasons.join("\n") : undefined}
            data-risk={warned ? "warning" : reasons.length > 0 ? "notice" : undefined}
            // Dragged out of the browser, the attachment is saved there (#123);
            // a risky one only once it was let through.
            draggable={gate.allowed(att)}
            onDragStart={dragOutHandler({ mime: att.content_type, name, path: `/messages/${encodeURIComponent(message.folder_id)}/${message.uid}/attachments/${encodeURIComponent(att.id)}` })}
            className={cn(
              "inline-flex shrink-0 items-center gap-1.5 rounded-md border border-border bg-muted/50 px-2.5 py-1 text-xs text-foreground transition-colors hover:bg-accent active:bg-accent/70",
              warned && "border-amber-500/70",
              filesOn && "rounded-r-none",
            )}
          >
            <Icon className="size-3.5 shrink-0 text-muted-foreground" />
            <span className="max-w-[200px] truncate">
              {shown}
            </span>
            <span className="text-muted-foreground">
              ({formatFileSize(att.size)})
            </span>
            {reasons.length > 0 && (
              <>
                <RiskIcon
                  className={cn("size-3.5 shrink-0", warned ? "text-amber-600 dark:text-amber-400" : "text-muted-foreground")}
                  aria-hidden
                  data-testid="attachment-risk"
                />
                <span className="sr-only">{reasons.join(". ")}</span>
              </>
            )}
          </button>
        );
        if (!filesOn) return chip;
        return (
          <span key={att.id} className="inline-flex shrink-0">
            {chip}
            <button
              type="button"
              onClick={() => gate.run(att, () => onSaveToFiles({ folder: message.folder_id, uid: message.uid, attachmentId: att.id, filename: name }))}
              className="inline-flex items-center rounded-r-md border border-l-0 border-border bg-muted/50 px-1.5 text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              aria-label={t("attachments.saveToFilesName", { name: shown })}
              title={t("attachments.saveToFiles")}
              data-testid="save-to-files"
            >
              <FolderInput className="size-3.5" />
            </button>
          </span>
        );
      })}
    </div>
  );
}
