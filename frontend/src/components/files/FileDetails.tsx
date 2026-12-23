"use client";

import type { ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { toast } from "sonner";
import { AlertTriangle, Download, Mail, MessageCircle, Pin, PinOff, Plus, RotateCcw, ScanText, X } from "lucide-react";
import { openChatHit } from "@/components/chat/ChatSearchHit";
import { Button } from "@/components/ui/button";
import { Chip } from "@/components/ui/Chip";
import {
  downloadFile,
  useFileDetail,
  useFileTag,
  useFileVersions,
  usePinVersion,
  useRestoreVersion,
} from "@/hooks/useFiles";
import { useSearchableCheck } from "@/hooks/useSearchable";
import { errorMessage } from "@/lib/apiErrors";
import { fetchMessageById, showMessage } from "@/lib/openMail";
import { formatDateTime } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { FileEntry, FileVersionEntry } from "@/types/files";
import { RetentionSection } from "./FolderRetention";
import { DocumentSection } from "./DocumentSection";
import { DetailsNavBar, type FileNav } from "./DetailsNav";
import { tagTerm } from "./filterQuery";
import { FileTags, FileTypeIcon, TagMenu, fileSize, useFileTypeLabel } from "./parts";
import { useStartSearchableJob } from "./MakeSearchable";
import { FileTextSection } from "./FileTextSection";
import { PaymentSection } from "./PaymentSection";
import { NameField } from "./NameField";

function when(seconds: number): string {
  return formatDateTime(seconds * 1000);
}

/** "from: mail from Anna, 3 Dec", a link to the message (it may be gone with its mail). */
function SourceLink({ file }: { file: FileEntry }) {
  const t = useTranslations("files.details");
  const src = file.source_message;
  const { data, isError } = useQuery({
    queryKey: ["files", "source", file.id],
    queryFn: () => fetchMessageById(src!.folder_id, src!.uid),
    enabled: !!src,
    retry: false,
    staleTime: 5 * 60_000,
  });
  if (!src) return null;
  if (isError) return <p className="text-xs text-muted-foreground">{t("sourceGone")}</p>;
  if (!data) return <p className="text-xs text-muted-foreground">{t("sourceMail")}</p>;
  const sender = data.from_name || data.from_address;
  return (
    <button
      type="button"
      onClick={() => showMessage(data.folder_name, data.uid)}
      className="inline-flex max-w-full items-center gap-1.5 text-left text-xs text-primary hover:underline"
      data-testid="file-source-link"
    >
      <Mail className="size-3.5 shrink-0" aria-hidden />
      <span className="min-w-0 truncate">{t("sourceFrom", { sender, date: formatDateTime(data.date) })}</span>
    </button>
  );
}

/** "From a chat message", a link to it in the chat (it may be gone with its chat). */
function ChatSourceLink({ file }: { file: FileEntry }) {
  const t = useTranslations("files.details");
  const src = file.source_chat;
  if (!src) return null;
  return (
    <button
      type="button"
      onClick={() => openChatHit({ room: src.room_id, event_id: src.event_id })}
      className="inline-flex max-w-full items-center gap-1.5 text-left text-xs text-primary hover:underline"
      data-testid="file-source-chat-link"
    >
      <MessageCircle className="size-3.5 shrink-0" aria-hidden />
      <span className="min-w-0 truncate">{t("sourceChat")}</span>
    </button>
  );
}

/** `created_by` of a version made by *Make scans searchable* (backend files/searchable.rs). */
export const SEARCHABLE_PDF_BY = "searchable-pdf";

function VersionRow({ file, v }: { file: FileEntry; v: FileVersionEntry }) {
  const t = useTranslations("files.details");
  const restore = useRestoreVersion();
  const pin = usePinVersion();
  // Its note is the name the file had before (receipt.jpg).
  const searchable = v.created_by === SEARCHABLE_PDF_BY;
  const note = searchable && v.note ? t("madeSearchableFrom", { name: v.note }) : v.note;
  return (
    <li className={cn("flex items-start gap-2 px-1 py-2", v.conflict && "rounded bg-amber-500/10 px-2")} data-testid="file-version">
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-1.5 text-sm">
          <span>{when(v.created_at)}</span>
          {v.current && <Chip variant="default">{t("current")}</Chip>}
          {v.conflict && (
            <Chip variant="destructive" icon={<AlertTriangle className="size-3" aria-hidden />}>
              {t("conflict")}
            </Chip>
          )}
          {searchable && (
            <span data-testid="file-version-searchable" title={t("madeSearchableHint")}>
              <Chip variant="muted" icon={<ScanText className="size-3" aria-hidden />}>
                {t("madeSearchable")}
              </Chip>
            </span>
          )}
          {v.pinned && <Pin className="size-3.5 text-muted-foreground" aria-label={t("pinned")} />}
        </div>
        <div className="text-xs text-muted-foreground">
          {fileSize(v.size)}
          {note ? ` · ${note}` : ""}
        </div>
        {v.conflict && <p className="mt-0.5 text-xs text-amber-700 dark:text-amber-400">{t("conflictHint")}</p>}
      </div>
      <div className="flex shrink-0 items-center">
        <Button variant="ghost" size="icon-sm" aria-label={t("downloadVersion", { date: when(v.created_at) })} title={t("downloadVersion", { date: when(v.created_at) })} onClick={() => downloadFile(file, v.id)}>
          <Download className="size-4" />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label={v.pinned ? t("unpin") : t("pin")}
          title={v.pinned ? t("unpinHint") : t("pinHint")}
          aria-pressed={v.pinned}
          onClick={() => pin.mutate({ id: file.id, version: v.id, pinned: !v.pinned })}
        >
          {v.pinned ? <PinOff className="size-4" /> : <Pin className="size-4" />}
        </Button>
        {!v.current && (
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t("restoreVersion", { date: when(v.created_at) })}
            title={t("restoreHint")}
            disabled={restore.isPending}
            onClick={() =>
              restore.mutate(
                { id: file.id, version: v.id },
                { onSuccess: () => toast.success(t("restored", { date: when(v.created_at) })) },
              )
            }
          >
            <RotateCcw className="size-4" />
          </Button>
        )}
      </div>
    </li>
  );
}

/** A section's heading in the details. */
export const DETAILS_HEADING = "text-xs font-medium uppercase tracking-wide text-muted-foreground";

/**
 * The details' frame, the same for My files and a share's recipient: the
 * item's icon and name with Close, the previous and next file (`nav`;
 * `review`: *Done* for a file to review, My files only), and the sections
 * below, scrolled.
 */
export function DetailsFrame({
  file,
  onClose,
  className,
  nav,
  review = true,
  children,
}: {
  file: FileEntry;
  onClose?: () => void;
  className?: string;
  nav: FileNav | null;
  review?: boolean;
  children: ReactNode;
}) {
  const tc = useTranslations("common");
  return (
    <div className={cn("flex min-h-0 flex-col", className)} data-testid="file-details">
      <div className="flex items-start gap-2 border-b border-border px-4 py-3">
        <FileTypeIcon type={file.kind === "folder" ? "folder" : file.file_type} className="mt-0.5 size-5" />
        <h2 className="min-w-0 flex-1 break-words text-sm font-semibold">{file.name}</h2>
        {onClose && (
          <Button variant="ghost" size="icon-sm" aria-label={tc("close")} onClick={onClose}>
            <X className="size-4" />
          </Button>
        )}
      </div>
      {file.kind === "file" && <DetailsNavBar file={file} nav={nav} review={review} />}
      <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-4 py-3">{children}</div>
    </div>
  );
}

/** Name (renamed in place with `editableName`), size, type, where it is, modified and created, in the trash since. */
export function DetailsFacts({ file, where, editableName }: { file: FileEntry; where: string; editableName: boolean }) {
  const t = useTranslations("files.details");
  const typeLabel = useFileTypeLabel();
  return (
    <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1.5 text-sm">
      {editableName && <NameField key={file.id} item={file} />}
      {file.kind === "file" && (
        <>
          <dt className="text-muted-foreground">{t("size")}</dt>
          <dd>{fileSize(file.size)}</dd>
          <dt className="text-muted-foreground">{t("type")}</dt>
          <dd className="truncate">{typeLabel(file.file_type)}</dd>
        </>
      )}
      <dt className="text-muted-foreground">{t("where")}</dt>
      <dd className="truncate" title={where}>
        {where}
      </dd>
      <dt className="text-muted-foreground">{t("modified")}</dt>
      <dd>{when(file.modified_at)}</dd>
      <dt className="text-muted-foreground">{t("created")}</dt>
      <dd>{when(file.created_at)}</dd>
      {file.trashed_at !== null && (
        <>
          <dt className="text-muted-foreground">{t("trashed")}</dt>
          <dd>{when(file.trashed_at)}</dd>
        </>
      )}
    </dl>
  );
}

/**
 * A file's or folder's details beside the list (a sheet on phones): size,
 * dates, where it is, its tags, where it came from (a mail, linked), the
 * text read from it (closed at first) and its versions, each to download, pin or make current again; a conflict
 * version (saved from an older one) is marked. With `nav`, the previous and
 * next file of the list are a click (or `k`, `j`) away; with `onFilter`, a
 * click on a tag, the correspondent or the type searches Files for it.
 */
export function FileDetails({
  id,
  onClose,
  className,
  nav = null,
  onFilter,
}: {
  id: number;
  onClose?: () => void;
  className?: string;
  nav?: FileNav | null;
  onFilter?: (query: string) => void;
}) {
  const t = useTranslations("files.details");
  const tf = useTranslations("files");
  const tc = useTranslations("common");
  const { data, isError, error } = useFileDetail(id);
  const file = data?.file;
  const versions = useFileVersions(file?.kind === "file" ? id : null);
  const tag = useFileTag();
  // Make searchable: a picture or a scanned PDF without text; Read the text
  // again (in the Text section): any scan or picture (the server says which).
  const check = useSearchableCheck(file?.kind === "file" && file.trashed_at === null ? [id] : []);
  const searchable = check.candidates.has(id);
  const makeSearchable = useStartSearchableJob();
  if (isError) return <p className="p-4 text-sm text-muted-foreground">{errorMessage(error)}</p>;
  if (!file) return <div className="p-4 text-sm text-muted-foreground">{tc("loading")}</div>;
  const applied = new Set(file.tags.map((x) => x.id));
  const where = data.path.length ? data.path.map((c) => c.name).join(" / ") : tf("myFiles");

  return (
    <DetailsFrame file={file} onClose={onClose} className={className} nav={nav}>
      <DetailsFacts file={file} where={where} editableName={file.trashed_at === null} />
      <RetentionSection file={file} />
      {file.source === "attachment" && (
        <section>
          <h3 className="mb-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">{t("source")}</h3>
          <SourceLink file={file} />
        </section>
      )}
      {file.source === "chat" && (
        <section>
          <h3 className="mb-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">{t("source")}</h3>
          <ChatSourceLink file={file} />
        </section>
      )}
      <section>
        <h3 className="mb-1.5 text-xs font-medium uppercase tracking-wide text-muted-foreground">{t("tags")}</h3>
        <div className="flex flex-wrap items-center gap-1">
          <FileTags wide tags={file.tags} onRemove={(x) => tag.mutate({ ids: [file.id], tagId: x.id, on: false })} onPick={onFilter && ((x) => onFilter(tagTerm(x)))} />
          <TagMenu
            area="files"
            applied={applied}
            onToggle={(x, on) => tag.mutate({ ids: [file.id], tagId: x.id, on })}
            trigger={
              <button type="button" className="inline-flex items-center gap-1 rounded-full border border-dashed border-muted-foreground/30 px-2 py-0.5 text-xs text-muted-foreground hover:border-primary hover:text-primary">
                <Plus className="size-3" aria-hidden />
                {t("addTag")}
              </button>
            }
          />
        </div>
      </section>
      {file.kind === "file" && file.trashed_at === null && <DocumentSection fileId={file.id} onFilter={onFilter} />}
      {file.kind === "file" && file.trashed_at === null && <PaymentSection fileId={file.id} />}
      {file.kind === "file" && <FileTextSection fileId={file.id} rereadable={check.rereadable.has(id)} />}
      {file.kind === "file" && (
        <section>
          <div className="mb-1 flex items-center justify-between gap-2">
            <h3 className="text-xs font-medium uppercase tracking-wide text-muted-foreground">{t("versions")}</h3>
            <div className="flex items-center gap-1">
              {searchable && (
                <Button
                  variant="outline"
                  size="xs"
                  title={t("makeSearchableHint")}
                  disabled={makeSearchable.pending}
                  onClick={() => makeSearchable.run({ kind: "files", ids: [file.id] })}
                  data-testid="file-make-searchable"
                >
                  <ScanText className="size-3.5" />
                  {tf("searchable.make")}
                </Button>
              )}
              <Button variant="outline" size="xs" onClick={() => downloadFile(file)}>
                <Download className="size-3.5" />
                {tc("download")}
              </Button>
            </div>
          </div>
          {versions.isLoading ? (
            <p className="text-xs text-muted-foreground">{tc("loading")}</p>
          ) : (
            <ul className="divide-y divide-border" aria-label={t("versions")}>
              {(versions.data?.versions ?? []).map((v) => (
                <VersionRow key={v.id} file={file} v={v} />
              ))}
            </ul>
          )}
          <p className="mt-2 text-xs text-muted-foreground">{t("versionsHint")}</p>
        </section>
      )}
    </DetailsFrame>
  );
}
