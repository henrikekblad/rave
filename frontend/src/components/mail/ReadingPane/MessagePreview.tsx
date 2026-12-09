"use client";

import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Download } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import { readMessage, type MimeFile } from "@/lib/mime";
import { EmailRenderer } from "../EmailRenderer";
import { formatFileSize } from "./utils";

type Message = ReturnType<typeof readMessage>;

/**
 * An attached message (.eml, message/rfc822) in the attachment preview: its
 * From, To, Cc, Date and Subject, its text or HTML as a message is shown
 * (remote images held back, no scripts), and its own files to save. Read in
 * the browser, so it works for the files of a decrypted message too.
 */
export default function MessagePreview({ url, fallback }: { url: string; fallback: ReactNode }) {
  const [message, setMessage] = useState<Message | null>(null);
  const [failed, setFailed] = useState(false);
  const t = useTranslations("reader.attachments");

  useEffect(() => {
    let cancelled = false;
    fetch(url, { credentials: "same-origin" })
      .then((r) => {
        if (!r.ok) throw new Error(String(r.status));
        return r.text();
      })
      .then((raw) => !cancelled && setMessage(readMessage(raw)))
      .catch(() => !cancelled && setFailed(true));
    return () => {
      cancelled = true;
    };
  }, [url]);

  if (failed) return <>{fallback}</>;
  if (message === null) return <p className="text-sm text-muted-foreground">{t("loading")}</p>;
  return <MessageView message={message} />;
}

function MessageView({ message }: { message: Message }) {
  const th = useTranslations("reader.headers");
  const rows: [string, string | null][] = [
    [th("from"), message.from],
    [th("to"), message.to],
    [th("cc"), message.cc],
    [th("date"), message.date],
    [th("subject"), message.subject],
  ];
  return (
    <div className="flex h-full w-full flex-col bg-background" data-testid="message-preview">
      <dl className="grid shrink-0 grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 border-b border-border px-4 py-3 text-sm">
        {rows
          .filter(([, v]) => v)
          .map(([label, value]) => (
            <div key={label} className="contents">
              <dt className="text-muted-foreground">{label}</dt>
              <dd className="min-w-0 break-words text-foreground">{value}</dd>
            </div>
          ))}
      </dl>
      {message.attachments.length > 0 && <MessageFiles files={message.attachments} />}
      <div className="min-h-0 flex-1 overflow-auto">
        <EmailRenderer html={message.html} text={message.text} blockRemoteResources />
      </div>
    </div>
  );
}

/** The attached message's own files, to save. */
function MessageFiles({ files }: { files: MimeFile[] }) {
  const urls = useMemo(
    () => files.map((f) => URL.createObjectURL(new Blob([f.data as BlobPart], { type: f.contentType }))),
    [files],
  );
  useEffect(() => () => urls.forEach((u) => URL.revokeObjectURL(u)), [urls]);
  return (
    <div className="flex shrink-0 flex-wrap gap-2 border-b border-border px-4 py-2">
      {files.map((f, i) => (
        <a
          key={urls[i]}
          href={urls[i]}
          download={f.filename}
          className="inline-flex items-center gap-1.5 rounded-md border border-border bg-muted/50 px-2.5 py-1 text-xs text-foreground hover:bg-accent"
        >
          <Download className="size-3.5 shrink-0 text-muted-foreground" />
          <span className="max-w-[200px] truncate">{f.filename}</span>
          <span className="text-muted-foreground">({formatFileSize(f.data.length)})</span>
        </a>
      ))}
    </div>
  );
}
