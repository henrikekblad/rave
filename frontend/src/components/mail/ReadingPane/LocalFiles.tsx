"use client";

import { useEffect, useMemo, useState } from "react";
import { FileText, File, FileImage, Mail } from "lucide-react";
import type { MimeFile } from "@/lib/mime";
import { AttachmentPreviewer } from "./AttachmentPreviewer";
import { formatFileSize } from "./utils";

function iconOf(contentType: string) {
  if (contentType === "message/rfc822") return Mail;
  if (contentType.startsWith("image/")) return FileImage;
  if (contentType === "application/pdf" || contentType.startsWith("text/")) return FileText;
  return File;
}

/**
 * Files only this browser has (a decrypted message's, an attached message's):
 * a bar of them, each opening the attachment preview, paged through like a
 * message's attachments. Their blob: URLs are freed when the bar goes.
 */
export function LocalFiles({ files, testId }: { files: MimeFile[]; testId?: string }) {
  const [previewIndex, setPreviewIndex] = useState<number | null>(null);
  const urls = useMemo(
    () => files.map((f) => URL.createObjectURL(new Blob([f.data as BlobPart], { type: f.contentType }))),
    [files],
  );
  useEffect(() => () => urls.forEach((u) => URL.revokeObjectURL(u)), [urls]);
  // As the previewer lists a message's attachments: the id is the position.
  const metas = useMemo(
    () =>
      files.map((f, i) => ({
        id: String(i),
        filename: f.filename,
        content_type: f.contentType,
        size: f.data.length,
        content_id: null,
        inline: false,
      })),
    [files],
  );
  return (
    <>
      <div className="flex shrink-0 flex-wrap gap-2 border-b border-border px-4 py-2" data-testid={testId}>
        {files.map((f, i) => {
          const Icon = iconOf(f.contentType);
          return (
            <button
              key={urls[i]}
              type="button"
              onClick={() => setPreviewIndex(i)}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-md border border-border bg-muted/50 px-2.5 py-1 text-xs text-foreground transition-colors hover:bg-accent active:bg-accent/70"
            >
              <Icon className="size-3.5 shrink-0 text-muted-foreground" />
              <span className="max-w-[200px] truncate">{f.filename}</span>
              <span className="text-muted-foreground">({formatFileSize(f.data.length)})</span>
            </button>
          );
        })}
      </div>
      {previewIndex !== null && (
        <AttachmentPreviewer
          attachments={metas}
          baseUrl=""
          accountId={null}
          initialIndex={previewIndex}
          onClose={() => setPreviewIndex(null)}
          urlOf={(a) => urls[Number(a.id)]}
        />
      )}
    </>
  );
}
