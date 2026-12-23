"use client";

import { Download, Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { DETAILS_HEADING, DetailsFacts, DetailsFrame } from "@/components/files/FileDetails";
import type { FileNav } from "@/components/files/DetailsNav";
import { DocumentFieldsView } from "@/components/files/DocumentSection";
import { FileTextSection } from "@/components/files/FileTextSection";
import { PaymentSection } from "@/components/files/PaymentSection";
import { FileTags, TagMenu } from "@/components/files/parts";
import { guestPaymentPath, guestTextPath, useGuestDetails } from "@/hooks/useGuestShare";
import { errorMessage } from "@/lib/apiErrors";
import { formatDateTime } from "@/lib/i18n/format";
import { useTranslations } from "@/lib/i18n";
import type { FileEntry } from "@/types/files";
import type { MessageTag } from "@/types/generated/MessageTag";
import { toFileEntry } from "./guestEntry";

/**
 * An item's details for a share's recipient: the details of Files
 * (`DetailsFrame`, `DetailsFacts`, the Text section), read only. Its
 * tags with the ones the share lets them set (`allowedTags`), the document
 * fields and the payment details found in it (read only) while the share
 * shows them (never notes), the text the owner's
 * search read from it, and how many versions it has with Download. No
 * rename, retention, source, review or version actions.
 */
export function GuestFileDetails({
  share,
  id,
  where,
  tags,
  allowedTags,
  onTag,
  onDownload,
  onClose,
  nav = null,
  className,
}: {
  share: string;
  id: number;
  /** Where it is, from the share's item down. */
  where: string;
  /** The allowed tags on it. */
  tags: MessageTag[];
  allowedTags: MessageTag[];
  onTag: (tag: MessageTag, on: boolean) => void;
  /** Download it (and mark it seen). */
  onDownload: (file: FileEntry) => void;
  onClose?: () => void;
  nav?: FileNav | null;
  className?: string;
}) {
  const t = useTranslations("files.details");
  const tv = useTranslations("guest.view");
  const tc = useTranslations("common");
  const { data: d, isError, error } = useGuestDetails(share, id);
  if (isError) return <p className="p-4 text-sm text-muted-foreground">{errorMessage(error)}</p>;
  if (!d) return <div className="p-4 text-sm text-muted-foreground">{tc("loading")}</div>;
  const file = toFileEntry(d.item, tags);
  const applied = new Set(tags.map((x) => x.id));
  return (
    <DetailsFrame file={file} onClose={onClose} className={className} nav={nav} review={false}>
      <DetailsFacts file={file} where={where} editableName={false} />
      {file.kind === "file" && (tags.length > 0 || allowedTags.length > 0) && (
        <section>
          <h3 className={`mb-1.5 ${DETAILS_HEADING}`}>{t("tags")}</h3>
          <div className="flex flex-wrap items-center gap-1">
            <FileTags wide tags={tags} onRemove={(x) => onTag(x, false)} />
            {allowedTags.length > 0 && (
              <TagMenu
                area="files"
                choices={allowedTags}
                applied={applied}
                onToggle={onTag}
                trigger={
                  <button type="button" className="inline-flex items-center gap-1 rounded-full border border-dashed border-muted-foreground/30 px-2 py-0.5 text-xs text-muted-foreground hover:border-primary hover:text-primary">
                    <Plus className="size-3" aria-hidden />
                    {t("addTag")}
                  </button>
                }
              />
            )}
          </div>
        </section>
      )}
      {file.kind === "file" && d.fields_shown && <DocumentFieldsView doc={d.item.document} fields={d.fields} />}
      {file.kind === "file" && d.fields_shown && <PaymentSection fileId={file.id} path={guestPaymentPath(share, file.id)} readOnly />}
      {file.kind === "file" && <FileTextSection fileId={file.id} rereadable={false} path={guestTextPath(share, file.id)} />}
      {file.kind === "file" && (
        <section data-testid="guest-details-versions">
          <div className="mb-1 flex items-center justify-between gap-2">
            <h3 className={DETAILS_HEADING}>{t("versions")}</h3>
            <Button variant="outline" size="xs" onClick={() => onDownload(file)}>
              <Download className="size-3.5" />
              {tc("download")}
            </Button>
          </div>
          <p className="text-sm">{tv("versionCount", { count: d.versions })}</p>
          {d.version_at !== null && <p className="text-xs text-muted-foreground">{tv("currentVersion", { date: formatDateTime(d.version_at * 1000) })}</p>}
        </section>
      )}
    </DetailsFrame>
  );
}
