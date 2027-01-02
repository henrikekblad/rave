"use client";

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AlertTriangle, Languages, Loader2, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { useDisplayPreferences, useUpdateDisplayPreferences } from "@/hooks/useDisplayPreferences";
import { useServerCapability } from "@/hooks/usePgp";
import { useTranslateInfo } from "@/hooks/useTranslate";
import { useLocale, useTranslations } from "@/lib/i18n";
import { detectLanguage, messageText } from "@/lib/translate/detect";
import { bergamotTranslator, failureOf, libreTranslator, type TranslateFailure } from "@/lib/translate/engine";
import { languageName, neverWith, parseNever, translationPath } from "@/lib/translate/languages";
import { translateMessage, type MessageBody } from "@/lib/translate/run";

type Status =
  | { kind: "idle" }
  | { kind: "downloading"; loaded: number; total: number }
  | { kind: "translating" }
  | { kind: "done" }
  | { kind: "error"; failure: TranslateFailure };

/**
 * A message's body with the offer to translate it: when the message is in
 * another language than the interface's and the server's engine has a way
 * from that language, a bar above it offers "Translate from …" and "Never
 * for …"; translated, "Show original" switches back. `children` renders the
 * body it is given (the original or the translation). `localOnly`: a
 * message decrypted in this browser, which is never sent to the server's
 * LibreTranslate (only Bergamot, here, may translate it).
 */
export function TranslatableBody({
  html,
  text,
  localOnly = false,
  children,
}: MessageBody & { localOnly?: boolean; children: (body: MessageBody) => ReactNode }) {
  const t = useTranslations("reader.translate");
  const locale = useLocale();
  const available = useServerCapability("translate", false);
  const { data: prefs } = useDisplayPreferences();
  const updatePrefs = useUpdateDisplayPreferences();
  const offerOn = available && !!prefs && prefs.translate_offer !== false;
  const info = useTranslateInfo(offerOn).data;
  const detected = useMemo(() => (offerOn ? detectLanguage(messageText(html, text)) : null), [offerOn, html, text]);
  const usable = !!info && (info.engine === "bergamot" || !localOnly);
  const path = usable && info && detected ? translationPath(info.pairs, detected, locale, info.engine === "bergamot") : null;
  const never = parseNever(prefs?.translate_never);

  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [translated, setTranslated] = useState<MessageBody | null>(null);
  const [showOriginal, setShowOriginal] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  // A translation still running stops when the message is closed.
  const life = useRef<AbortController>(new AbortController());
  useEffect(() => {
    // Made here (not once): a remount in development runs this again.
    const c = new AbortController();
    life.current = c;
    return () => c.abort();
  }, []);
  const running = useRef<AbortController | null>(null);

  const offered = !!path && !!detected && !never.includes(detected) && !dismissed;
  const language = detected ? languageName(detected, locale) : "";

  const start = async () => {
    if (!info || !path || !detected) return;
    running.current?.abort();
    const ctrl = new AbortController();
    running.current = ctrl;
    life.current.signal.addEventListener("abort", () => ctrl.abort(), { once: true });
    setShowOriginal(false);
    setStatus({ kind: "downloading", loaded: 0, total: 0 });
    try {
      const translator =
        info.engine === "bergamot"
          ? await bergamotTranslator(info, path, (loaded, total) => setStatus({ kind: "downloading", loaded, total }), ctrl.signal)
          : libreTranslator(detected, locale);
      if (ctrl.signal.aborted) return;
      setStatus({ kind: "translating" });
      const out = await translateMessage({ html, text }, translator, (partial) => setTranslated(partial), ctrl.signal);
      setTranslated(out);
      setStatus({ kind: "done" });
    } catch (e) {
      if (ctrl.signal.aborted) return;
      setTranslated(null);
      setStatus({ kind: "error", failure: failureOf(e) });
    }
  };

  const neverFor = () => {
    if (!detected || !prefs) return;
    updatePrefs.mutate(
      { translate_never: neverWith(prefs.translate_never, detected, true) },
      {
        onSuccess: () => toast.success(t("neverSaved", { language: languageName(detected, locale, true) })),
        onError: (e) => toast.error(e.message),
      },
    );
  };

  const showBar = (offered && status.kind === "idle") || status.kind !== "idle";
  const body = translated && !showOriginal ? translated : { html, text };
  const percent = status.kind === "downloading" && status.total > 0 ? Math.floor((status.loaded / status.total) * 100) : null;
  const small = "h-6 text-xs";

  return (
    <>
      {showBar && !(dismissed && status.kind === "idle") && (
        <div
          data-testid="translate-bar"
          className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border bg-muted/50 px-4 py-2 text-xs text-muted-foreground"
        >
          {status.kind === "error" ? (
            <AlertTriangle className="size-4 shrink-0 text-destructive" />
          ) : status.kind === "downloading" || status.kind === "translating" ? (
            <Loader2 className="size-4 shrink-0 animate-spin" />
          ) : (
            <Languages className="size-4 shrink-0" />
          )}
          {status.kind === "idle" && (
            <>
              <Button variant="outline" size="sm" className={small} onClick={() => void start()} data-testid="translate-start">
                {t("translateFrom", { language })}
              </Button>
              <Button variant="ghost" size="sm" className={small} onClick={neverFor} disabled={updatePrefs.isPending}>
                {t("never", { language })}
              </Button>
            </>
          )}
          {status.kind === "downloading" && (
            <span role="status" data-testid="translate-progress">
              {percent === null ? t("preparing") : t("downloading", { percent })}
            </span>
          )}
          {status.kind === "translating" && <span role="status">{t("translating")}</span>}
          {status.kind === "done" && (
            <>
              <span>{showOriginal ? t("original", { language }) : t("translated", { language })}</span>
              <Button variant="outline" size="sm" className={small} onClick={() => setShowOriginal((v) => !v)} data-testid="translate-toggle">
                {showOriginal ? t("showTranslation") : t("showOriginal")}
              </Button>
            </>
          )}
          {status.kind === "error" && (
            <>
              <span role="alert" className="text-foreground">
                {t(`failed.${status.failure}`)}
              </span>
              <Button variant="outline" size="sm" className={small} onClick={() => void start()} data-testid="translate-retry">
                {t("retry")}
              </Button>
            </>
          )}
          {(status.kind === "idle" || status.kind === "error") && (
            <button
              type="button"
              aria-label={t("close")}
              title={t("close")}
              onClick={() => {
                setDismissed(true);
                setStatus({ kind: "idle" });
              }}
              className="ml-auto rounded p-0.5 hover:bg-accent hover:text-foreground"
            >
              <X className="size-3.5" />
            </button>
          )}
        </div>
      )}
      {children(body)}
    </>
  );
}
