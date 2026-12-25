"use client";

import { lazy, Suspense, useState } from "react";
import { Signature } from "lucide-react";
import { useTranslations } from "@/lib/i18n";
import type { SignSource } from "./PdfSignDialog";

// pdf-lib and pdf.js are large: fetched when Sign is pressed.
const PdfSignDialog = lazy(() => import("./PdfSignDialog"));

/** Whether a file is a PDF that can be signed (#265). */
export function isSignablePdf(contentType: string | null | undefined, filename?: string | null): boolean {
  return (contentType ?? "").split(";")[0].trim().toLowerCase() === "application/pdf" || (!!filename && /\.pdf$/i.test(filename));
}

/**
 * *Sign* in a preview's header for a PDF: opens the signing dialog over it.
 * `onSent`: the reply or forward with the signed copy has opened (the
 * preview closes, for the message to be written).
 */
export function SignPdfButton({ source, onSent }: { source: SignSource; onSent?: () => void }) {
  const t = useTranslations("pdfSign");
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
        title={t("sign")}
        aria-label={t("sign")}
        data-testid="sign-pdf"
      >
        <Signature className="size-4" />
      </button>
      {open && (
        <Suspense fallback={null}>
          <PdfSignDialog source={source} onClose={() => setOpen(false)} onSent={onSent} />
        </Suspense>
      )}
    </>
  );
}
