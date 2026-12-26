"use client";

import { useEffect, useState } from "react";
import { Eye } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import type { FileEntry } from "@/types/files";
import { FilePreview, FileViewer, type FileUrls } from "./FilePreview";
import { PANE_PREVIEW_MIN } from "./panes";

/** A file stays selected this long before the pane loads it (arrow keys held down do not fetch every file passed). */
export const PANE_SETTLE_MS = 150;

/**
 * The preview pane of Files (desktop, toggled in the toolbar): the one file
 * selected, shown in the page beside the list and its details, as
 * Paperless-ngx shows a document beside its fields. A folder, several items
 * or nothing selected: a line saying so. Nothing is fetched until a file
 * has been selected a moment; `suspended` (the full preview open over it)
 * shows nothing, so the file is not held twice. With `urls`, a share's
 * files for its recipient (read only); `onShow` hears of each file shown.
 * `detailsShown`: the details beside it are on, so with no file shown they
 * show a folder (the one selected, or the one open) and say what there is
 * to say: no line here then, only for several items selected.
 */
export function FilePreviewPane({
  selection,
  detailsShown = false,
  onExpand,
  suspended = false,
  urls,
  onShow,
}: {
  /** The selected items (the list's current version of each). */
  selection: FileEntry[];
  /** The details pane is on (showing a folder when no file is selected). */
  detailsShown?: boolean;
  /** Open the full preview of this file. */
  onExpand: (file: FileEntry) => void;
  suspended?: boolean;
  urls?: FileUrls;
  onShow?: (id: number) => void;
}) {
  const t = useTranslations("files.previewPane");
  const file = selection.length === 1 && selection[0].kind === "file" ? selection[0] : null;
  // The file shown: the selected one once it has stayed selected a moment.
  const [shownId, setShownId] = useState<number | null>(null);
  const fileId = file?.id ?? null;
  useEffect(() => {
    const timer = setTimeout(() => setShownId(fileId), fileId === null ? 0 : PANE_SETTLE_MS);
    return () => clearTimeout(timer);
  }, [fileId]);
  const shown = file && file.id === shownId ? file : null;

  const note =
    selection.length > 1 ? t("many", { count: selection.length }) : file || detailsShown ? null : selection.length === 0 ? t("none") : t("folder");

  return (
    <section className="flex min-h-0 flex-1 flex-col overflow-hidden border-l border-border bg-background"
      // Never narrower than this: the list and the details give way first (and anything wider is clipped, not drawn over them).
      style={{ minWidth: PANE_PREVIEW_MIN }} aria-label={t("label")} data-files-preview-pane="" data-testid="files-preview-pane">
      {note !== null ? (
        <div className="flex w-full flex-1 flex-col items-center justify-center gap-2 p-6 text-center text-sm text-muted-foreground" data-testid="files-preview-pane-empty">
          <Eye className="size-6 opacity-50" aria-hidden />
          <p>{note}</p>
        </div>
      ) : shown && !suspended ? (
        urls ? (
          <FileViewer key={shown.id} embedded urls={urls} files={[shown]} initial={shown.id} onClose={() => undefined} onShow={onShow} onExpand={() => onExpand(shown)} />
        ) : (
          <FilePreview key={shown.id} embedded files={[shown]} initial={shown.id} onClose={() => undefined} onShow={onShow} onExpand={() => onExpand(shown)} />
        )
      ) : null}
    </section>
  );
}
