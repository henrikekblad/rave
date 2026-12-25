"use client";

import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { Trash2 } from "lucide-react";
import { Dialog } from "@/components/ui/Dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { INK_COLORS, SIGNATURE_FONTS, fontFamily, initialsOf, loadSignatureFont, typedSignaturePng, type SignatureFont } from "@/lib/signatureImage";
import { fetchPdfSignaturePng, pdfSignatureImageUrl, useKeepPdfSignature, usePdfSignatures, useRemovePdfSignature, type SignatureKind } from "@/hooks/usePdfSignatures";
import { useIdentities } from "@/hooks/useIdentities";
import { SignaturePad, type SignaturePadHandle } from "./SignaturePad";

/** A signature chosen to stamp: its PNG and shape. */
export interface ChosenSignature {
  png: Uint8Array;
  /** Width / height. */
  aspect: number;
}

type Mode = "type" | "draw";

/**
 * Choose a signature (or initials) to stamp: one kept from before, or a new
 * one typed in a handwriting font or drawn on the pad, kept for next time
 * unless unticked. Kept ones can be removed here.
 */
export function SignatureChooser({ kind, onChoose, onClose }: { kind: SignatureKind; onChoose: (s: ChosenSignature) => void; onClose: () => void }) {
  const t = useTranslations("pdfSign");
  const tc = useTranslations("common");
  const saved = usePdfSignatures();
  const keepMutation = useKeepPdfSignature();
  const remove = useRemovePdfSignature();
  const identities = useIdentities();
  const mine = (saved.data ?? []).filter((s) => s.kind === kind);
  const [mode, setMode] = useState<Mode>("type");
  const ownName = identities.data?.find((i) => i.is_default)?.display_name ?? identities.data?.[0]?.display_name ?? "";
  const [text, setText] = useState<string | null>(null);
  const typed = text ?? (kind === "initials" ? initialsOf(ownName) : ownName);
  const [font, setFont] = useState<SignatureFont>("dancing");
  const [color, setColor] = useState<string>(INK_COLORS[0]);
  const [keep, setKeep] = useState(true);
  const [padEmpty, setPadEmpty] = useState(true);
  const [busy, setBusy] = useState(false);
  const pad = useRef<SignaturePadHandle>(null);

  // The bundled fonts, for the choices to show in them.
  useEffect(() => {
    for (const f of SIGNATURE_FONTS) void loadSignatureFont(f);
  }, []);

  const pickSaved = async (id: number, width: number, height: number) => {
    setBusy(true);
    try {
      onChoose({ png: await fetchPdfSignaturePng(id), aspect: width / Math.max(1, height) });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const pickNew = async () => {
    setBusy(true);
    try {
      const made = mode === "type" ? await typedSignaturePng(typed, font, color) : await pad.current?.toPng();
      if (!made) return;
      if (keep) {
        // Not kept (the limit, offline): used all the same, and said.
        await keepMutation.mutateAsync({ kind, source: mode === "type" ? "typed" : "drawn", png: made.png }).catch((e) => toast.error(t("notKept", { error: errorMessage(e) })));
      }
      onChoose({ png: new Uint8Array(await made.png.arrayBuffer()), aspect: made.width / Math.max(1, made.height) });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const ready = mode === "type" ? typed.trim().length > 0 : !padEmpty;
  const tab = (m: Mode, label: string) => (
    <button
      type="button"
      role="tab"
      aria-selected={mode === m}
      onClick={() => setMode(m)}
      className={cn("rounded-md px-3 py-1.5 text-sm font-medium", mode === m ? "bg-accent text-foreground" : "text-muted-foreground hover:text-foreground")}
      data-testid={`signature-mode-${m}`}
    >
      {label}
    </button>
  );

  return (
    <Dialog
      title={kind === "initials" ? t("chooseInitials") : t("chooseSignature")}
      onClose={onClose}
      size="lg"
      testId="signature-chooser"
      footer={
        <div className="flex justify-end gap-2">
          <Button variant="outline" onClick={onClose}>
            {tc("cancel")}
          </Button>
          <Button onClick={() => void pickNew()} disabled={!ready || busy} data-testid="signature-use-new">
            {kind === "initials" ? t("useInitials") : t("useSignature")}
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-4">
        {mine.length > 0 && (
          <section aria-label={t("kept")}>
            <h3 className="mb-2 text-sm font-medium">{t("kept")}</h3>
            <ul className="grid grid-cols-2 gap-2 sm:grid-cols-3">
              {mine.map((s) => (
                <li key={s.id} className="group relative">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void pickSaved(s.id, s.width, s.height)}
                    className="flex h-20 w-full items-center justify-center rounded-md border border-border bg-white p-2 hover:border-primary focus-visible:ring-2 focus-visible:ring-ring"
                    aria-label={t("useKept", { n: mine.indexOf(s) + 1 })}
                    data-testid="signature-kept"
                  >
                    {/* eslint-disable-next-line @next/next/no-img-element -- an API picture */}
                    <img src={pdfSignatureImageUrl(s.id)} alt="" className="max-h-full max-w-full object-contain" draggable={false} />
                  </button>
                  <button
                    type="button"
                    onClick={() => remove.mutate(s.id, { onError: (e) => toast.error(errorMessage(e)) })}
                    className="absolute right-1 top-1 rounded-md bg-background/90 p-1 text-muted-foreground shadow-sm hover:text-destructive"
                    title={t("removeKept")}
                    aria-label={t("removeKept")}
                  >
                    <Trash2 className="size-3.5" />
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}

        <section aria-label={t("new")} className="flex flex-col gap-3">
          {mine.length > 0 && <h3 className="text-sm font-medium">{t("new")}</h3>}
          <div role="tablist" className="flex gap-1">
            {tab("type", t("type"))}
            {tab("draw", t("draw"))}
          </div>

          {mode === "type" ? (
            <div className="flex flex-col gap-3">
              <div>
                <label htmlFor="signature-typed" className="text-sm font-medium">
                  {kind === "initials" ? t("yourInitials") : t("yourName")}
                </label>
                <Input id="signature-typed" className="mt-1.5" value={typed} maxLength={80} onChange={(e) => setText(e.target.value)} autoComplete="name" />
              </div>
              <div role="radiogroup" aria-label={t("font")} className="grid gap-2 sm:grid-cols-3">
                {SIGNATURE_FONTS.map((f) => (
                  <button
                    key={f}
                    type="button"
                    role="radio"
                    aria-checked={font === f}
                    onClick={() => setFont(f)}
                    className={cn(
                      "flex h-16 items-center justify-center overflow-hidden rounded-md border bg-white px-2 text-3xl",
                      font === f ? "border-primary ring-2 ring-primary/30" : "border-border hover:border-muted-foreground/40",
                    )}
                    style={{ fontFamily: fontFamily(f), color }}
                    title={f === "device" ? t("fontDevice") : f === "dancing" ? "Dancing Script" : "Caveat"}
                    data-testid={`signature-font-${f}`}
                  >
                    <span className="truncate">{typed.trim() || t("yourName")}</span>
                  </button>
                ))}
              </div>
            </div>
          ) : (
            <div className="flex flex-col gap-2">
              <SignaturePad ref={pad} color={color} onChange={setPadEmpty} label={t("pad")} />
              <div className="flex justify-end">
                <Button variant="ghost" size="sm" onClick={() => pad.current?.clear()} disabled={padEmpty}>
                  {t("clear")}
                </Button>
              </div>
            </div>
          )}

          <div className="flex flex-wrap items-center justify-between gap-3">
            <div role="radiogroup" aria-label={t("ink")} className="flex items-center gap-2">
              <span className="text-sm text-muted-foreground">{t("ink")}</span>
              {INK_COLORS.map((c, i) => (
                <button
                  key={c}
                  type="button"
                  role="radio"
                  aria-checked={color === c}
                  aria-label={i === 0 ? t("inkBlack") : t("inkBlue")}
                  title={i === 0 ? t("inkBlack") : t("inkBlue")}
                  onClick={() => setColor(c)}
                  className={cn("size-6 rounded-full border-2", color === c ? "border-primary" : "border-transparent")}
                  style={{ backgroundColor: c }}
                />
              ))}
            </div>
            <label className="flex items-center gap-2 text-sm">
              <input type="checkbox" checked={keep} onChange={(e) => setKeep(e.target.checked)} className="size-4" data-testid="signature-keep" />
              {t("keepForNextTime")}
            </label>
          </div>
        </section>
      </div>
    </Dialog>
  );
}
