import { apiPostFormData } from "@/lib/api";
import { translate } from "@/lib/i18n";

/** The server's limit per file (backend routes/attachments.rs MAX_ATTACHMENT_SIZE). */
export const MAX_ATTACHMENT_BYTES = 25 * 1024 * 1024;

export type UploadedAttachment = { id: string; filename: string; content_type: string; size: number };

type Options = {
  /** Asked before each file: false stops (the message they were for is gone). */
  keep?: () => boolean;
  /** Each file once it is on the server, so what went up shows even when a later one fails. */
  onUploaded?: (attachments: UploadedAttachment[]) => void;
};

/**
 * Put files on a draft, one request each: a proxy in front takes each one
 * (nginx in deploy/ and the reverse-proxy examples take 50 MB a request),
 * and a failure names its file. A file over the server's limit is refused
 * before anything goes up.
 */
export async function uploadDraftFiles(draftId: string, files: File[], options: Options = {}): Promise<UploadedAttachment[]> {
  const tooLarge = files.find((f) => f.size > MAX_ATTACHMENT_BYTES);
  if (tooLarge) throw new Error(translate("errors.server")("attachmentTooLarge", { detail: tooLarge.name }));
  const uploaded: UploadedAttachment[] = [];
  for (const file of files) {
    if (options.keep && !options.keep()) break;
    const form = new FormData();
    form.append("file", file);
    let data: { attachments: UploadedAttachment[] };
    try {
      data = await apiPostFormData<{ attachments: UploadedAttachment[] }>(`/drafts/${draftId}/attachments`, form);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      throw new Error(message.includes(file.name) ? message : `${file.name}: ${message}`);
    }
    // The message may have gone while this one went up: then not shown on another.
    if (options.keep && !options.keep()) break;
    uploaded.push(...data.attachments);
    options.onUploaded?.(data.attachments);
  }
  return uploaded;
}
