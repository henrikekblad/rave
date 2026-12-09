"use client";

import { useEffect, useState, type ReactNode } from "react";
import { useTranslations } from "@/lib/i18n";
import { readMessage } from "@/lib/mime";
import { EmailRenderer } from "../EmailRenderer";
import { LocalFiles } from "./LocalFiles";

type Message = ReturnType<typeof readMessage>;

/**
 * An attached message (.eml, message/rfc822) in the attachment preview: its
 * From, To, Cc, Date and Subject, its text or HTML as a message is shown
 * (remote images held back, no scripts), and its own files, each opening
 * a preview of its own. Read in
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
      {message.attachments.length > 0 && <LocalFiles files={message.attachments} />}
      <div data-preview-scroll="" className="min-h-0 flex-1 overflow-auto">
        <EmailRenderer html={message.html} text={message.text} blockRemoteResources />
      </div>
    </div>
  );
}
