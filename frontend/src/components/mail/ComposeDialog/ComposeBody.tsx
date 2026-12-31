"use client";

import { useMemo } from "react";
import dynamic from "next/dynamic";
import { toast } from "sonner";
import { cn } from "@/lib/utils";
import { useTranslations } from "@/lib/i18n";
import { useComposeStore } from "@/stores/useComposeStore";
import { useUiStore } from "@/stores/useUiStore";
import { getMotionTokens } from "@/lib/motion/config";
import { sanitizeHtml } from "@/lib/sanitize";
import { stripRemoteResources } from "@/lib/remoteResources";
import { picturesFrom, plainToHtml } from "./utils";

const RichTextEditor = dynamic(
  () => import("@/components/mail/RichTextEditor").then((mod) => mod.RichTextEditor),
  { ssr: false }
);

/**
 * The text: the rich-text editor, or a plain textarea where a pasted picture
 * turns the message into rich text.
 */
export function ComposeBody({
  demo,
  imageSources,
  onImageUpload,
}: {
  demo: boolean;
  imageSources: { files: boolean; immich: boolean };
  onImageUpload: (file: File) => Promise<string | null>;
}) {
  const t = useTranslations("compose");
  const { to, subject, body, isHtml, setField, setIsHtml } = useComposeStore();
  return (
    <div data-compose-body className="flex flex-1 flex-col min-h-0">
      {isHtml ? (
        <RichTextEditor
          content={body}
          onChange={(html) => setField("body", html)}
          onImageUpload={demo ? undefined : onImageUpload}
          imageUploadLocked={demo}
          imageSources={imageSources}
          placeholder={t("bodyPlaceholder")}
          className="flex-1 overflow-auto"
          templates={{ to, subject, onSubject: (s) => setField("subject", s) }}
        />
      ) : (
        <textarea
          value={body}
          onChange={(e) => setField("body", e.target.value)}
          onPaste={(e) => {
            // A picture pasted into a plain-text mail: the mail becomes rich text with the
            // picture where the cursor was (plain text cannot hold one).
            const pictures = demo ? [] : picturesFrom(e.clipboardData);
            if (pictures.length === 0) return;
            e.preventDefault();
            const at = e.currentTarget.selectionStart ?? body.length;
            const before = body.slice(0, at);
            const after = body.slice(e.currentTarget.selectionEnd ?? at);
            void (async () => {
              const urls = (await Promise.all(pictures.map((f) => onImageUpload(f)))).filter((u): u is string => !!u);
              if (urls.length === 0) return;
              const imgs = urls.map((u) => `<p><img src="${u.replace(/"/g, "&quot;")}" alt=""></p>`).join("");
              setField("body", plainToHtml(before) + imgs + (after ? plainToHtml(after) : ""));
              setIsHtml(true);
              toast.info(t("switchedToRichForPicture"));
            })();
          }}
          placeholder={t("bodyPlaceholder")}
          className="flex-1 resize-none overflow-auto bg-transparent px-4 py-3 text-sm outline-none placeholder:text-muted-foreground/50"
        />
      )}
    </div>
  );
}

/** The quoted original of a reply, folded away under "···". */
export function ComposeQuote({
  expanded: quoteExpanded,
  setExpanded: setQuoteExpanded,
}: {
  expanded: boolean;
  setExpanded: (update: (v: boolean) => boolean) => void;
}) {
  const t = useTranslations("compose");
  const { quotedHtml, quotedText, isHtml } = useComposeStore();
  const effectiveAnimationMode = useUiStore((s) => s.effectiveAnimationMode);
  const shouldAnimate = effectiveAnimationMode !== "off";
  const motionTokens = useMemo(() => getMotionTokens(effectiveAnimationMode), [effectiveAnimationMode]);
  // The quoted original is mail HTML shown in the app's own document: sanitize it.
  // One object per quote: React 19 writes the HTML again for a new object, dropping a selection in it.
  const quoteInner = useMemo(
    () => ({ __html: quotedHtml ? sanitizeHtml(stripRemoteResources(quotedHtml).cleaned) : "" }),
    [quotedHtml],
  );
  if (!(quotedHtml || quotedText)) return null;
  return (
    <div className="px-4 pb-2">
      <button
        type="button"
        onClick={() => setQuoteExpanded((v) => !v)}
        className="rounded px-1.5 py-0.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
        aria-expanded={quoteExpanded}
        aria-label={quoteExpanded ? t("hideQuoted") : t("showQuoted")}
      >
        <span className="tracking-widest">···</span>
      </button>
      <div
        className={cn(
          "overflow-hidden",
          shouldAnimate && "transition-[max-height]",
          quoteExpanded ? "max-h-48" : "max-h-0",
        )}
        style={shouldAnimate ? { transitionDuration: `${motionTokens.duration.normal * 1000}ms` } : undefined}
      >
        <div className="mt-2 overflow-y-auto border-l-2 border-border pl-3 text-sm text-muted-foreground" style={{ maxHeight: "11rem" }}>
          {isHtml && quotedHtml ? (
            <div
              className="mail-rich prose prose-sm max-w-none dark:prose-invert"
              dangerouslySetInnerHTML={quoteInner}
            />
          ) : (
            <pre className="whitespace-pre-wrap font-sans text-xs">{quotedText}</pre>
          )}
        </div>
      </div>
    </div>
  );
}
