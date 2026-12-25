"use client";

import { useMemo, type ComponentProps } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { AttachmentPreviewer } from "@/components/mail/ReadingPane/AttachmentPreviewer";
import { editImageFile, fileContentUrl, fileHeicPreviewUrl, filePreviewUrl, fileThumbUrl, fileVideoUrl, invalidateFiles } from "@/hooks/useFiles";
import { ApiRequestError, errorMessage } from "@/lib/apiErrors";
import { isEditableImage } from "@/lib/imageEdit";
import { useTranslations } from "@/lib/i18n";
import { useUiStore } from "@/stores/useUiStore";
import { useServerCapability } from "@/hooks/usePgp";
import { useEditFile } from "@/hooks/useEditor";
import { EditButton } from "./EditButton";
import { SignPdfButton, isSignablePdf } from "@/components/pdfsign/SignPdfButton";
import { thumbFit, useThumbCaps } from "./FileGrid";
import type { Attachment } from "@/types/message";
import type { FileEntry } from "@/types/files";

/** Where a viewer and the thumbnails get a file: My files', or a share's for its recipient (`guestFileUrls`). */
export interface FileUrls {
  /** The file itself, to show (the version in the address, so a new one is loaded again). */
  view: (f: FileEntry) => string;
  /** Download; by default `view`'s. */
  download?: (f: FileEntry) => string;
  /** An office file converted to PDF. */
  officePdf: (f: FileEntry) => string;
  /** A HEIC, PSD or JPEG 2000 picture as JPEG. */
  heicJpg: (f: FileEntry) => string;
  /** A video the browser cannot play, converted. */
  video: (f: FileEntry) => string;
  /** The grid's thumbnail. */
  thumb: (f: FileEntry) => string;
}

function withVersion(url: string, etag: string | undefined): string {
  return etag ? `${url}${url.includes("?") ? "&" : "?"}v=${encodeURIComponent(etag)}` : url;
}

/** My files' addresses. */
export const MY_FILE_URLS: FileUrls = {
  view: (f) => withVersion(fileContentUrl(f.id), f.etag),
  officePdf: (f) => filePreviewUrl(f.id),
  heicJpg: (f) => withVersion(fileHeicPreviewUrl(f.id), f.etag),
  video: (f) => fileVideoUrl(f.id),
  thumb: (f) => fileThumbUrl(f),
};

type PreviewerProps = ComponentProps<typeof AttachmentPreviewer>;

/**
 * Files in the attachment viewer (images, PDF in pdf.js, office files
 * converted to PDF, video, text; otherwise Download), stepping through
 * `files`, from `urls`: the one viewer of My files and of a share's
 * recipient. `onShow` hears of each file shown (the first one too).
 * `embedded`: in the page (the preview pane); `onExpand` opens the overlay.
 * `imageEdit` and `actions` come from My files only.
 */
export function FileViewer({
  files,
  initial,
  onClose,
  onShow,
  embedded = false,
  onExpand,
  urls,
  imageEdit,
  actions,
}: {
  files: FileEntry[];
  initial: number;
  onClose: () => void;
  onShow?: (id: number) => void;
  embedded?: boolean;
  onExpand?: () => void;
  urls: FileUrls;
  imageEdit?: (file: FileEntry) => ReturnType<NonNullable<PreviewerProps["imageEdit"]>>;
  actions?: (file: FileEntry) => ReturnType<NonNullable<PreviewerProps["actions"]>>;
}) {
  const officePreview = useServerCapability("office_preview", false);
  const heicPreview = useServerCapability("heic_preview", false);
  const videoTranscode = useServerCapability("video_transcode", false);
  const videoThumbs = useServerCapability("video_thumbs", false);
  const thumbCaps = useThumbCaps();
  const fileOf = (a: Attachment) => files.find((f) => String(f.id) === a.id);
  const attachments = useMemo<Attachment[]>(
    () =>
      files
        .filter((f) => f.kind === "file")
        .map((f) => ({ id: String(f.id), filename: f.name, content_type: f.mime || "application/octet-stream", size: f.size, content_id: null, inline: false })),
    [files],
  );
  const index = Math.max(0, attachments.findIndex((a) => a.id === String(initial)));
  if (attachments.length === 0) return null;
  // Each of the list's attachments is one of `files`.
  const of = (a: Attachment) => fileOf(a)!;
  return (
    <AttachmentPreviewer
      attachments={attachments}
      baseUrl=""
      accountId={null}
      initialIndex={index}
      onClose={onClose}
      onShow={onShow && ((a) => onShow(Number(a.id)))}
      officePreview={officePreview}
      heicPreview={heicPreview}
      videoTranscode={videoTranscode}
      embedded={embedded}
      onExpand={onExpand}
      urlOf={(a) => urls.view(of(a))}
      downloadUrlOf={urls.download && ((a) => urls.download!(of(a)))}
      officeUrlOf={(a) => urls.officePdf(of(a))}
      videoUrlOf={(a) => urls.video(of(a))}
      heicUrlOf={(a) => urls.heicJpg(of(a))}
      // The strip's tiles: the grid's thumbnails (cached with them), not the files.
      thumbUrlOf={(a) => {
        const file = fileOf(a);
        return file && thumbFit(file, thumbCaps) ? urls.thumb(file) : null;
      }}
      // A video's thumbnail is its poster (and gives the player its shape before Play).
      posterUrlOf={(a) => {
        const file = fileOf(a);
        return file && videoThumbs ? urls.thumb(file) : null;
      }}
      imageEdit={imageEdit && ((a) => imageEdit(of(a)))}
      actions={actions && ((a) => actions(of(a)))}
    />
  );
}

/**
 * A file of My files in the viewer ([`FileViewer`]), with the other files
 * of the list to step through, *Sign* for a PDF (#265) and *Edit* when an editor takes it. A
 * picture has quick edits (#107) saved as a new version of it; not
 * `embedded` (the preview pane).
 */
export function FilePreview({
  files,
  initial,
  onClose,
  onShow,
  embedded = false,
  onExpand,
}: {
  files: FileEntry[];
  initial: number;
  onClose: () => void;
  onShow?: (id: number) => void;
  embedded?: boolean;
  onExpand?: () => void;
}) {
  const { editorOf, edit } = useEditFile();
  const t = useTranslations("reader.image");
  const qc = useQueryClient();
  return (
    <FileViewer
      files={files}
      initial={initial}
      onClose={onClose}
      onShow={onShow}
      embedded={embedded}
      onExpand={onExpand}
      urls={MY_FILE_URLS}
      imageEdit={(file) => {
        if (embedded || !isEditableImage(file.mime, file.name)) return null;
        return {
          kind: "version",
          save: async (ops) => {
            try {
              const saved = await editImageFile(file.id, file.etag, ops);
              invalidateFiles(qc);
              if (saved.id === file.id) toast.success(t("savedVersion"));
              else
                toast.success(t("savedNext", { name: saved.name }), {
                  action: { label: t("show"), onClick: () => useUiStore.getState().setFilesPlace(saved.parent_id === null ? null : String(saved.parent_id), true) },
                });
              return true;
            } catch (e) {
              toast.error(errorMessage(e));
              // Changed meanwhile: the edit is kept as a conflict version (in Versions).
              if (e instanceof ApiRequestError && e.status === 412) {
                invalidateFiles(qc);
                return true;
              }
              return false;
            }
          },
        };
      }}
      actions={(file) => (
        <>
          {isSignablePdf(file.mime, file.name) && <SignPdfButton source={{ kind: "file", file, url: MY_FILE_URLS.view(file) }} />}
          {editorOf(file.name) && (
            <EditButton
              name={file.name}
              onEdit={() => {
                onClose();
                void edit({ kind: "file", file });
              }}
            />
          )}
        </>
      )}
    />
  );
}
