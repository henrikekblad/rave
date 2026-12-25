"use client";

import { Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { CalendarDays, Download, FilePlus2, FolderInput, Forward, Info, PenLine, Reply, Save, Signature, Trash2, TriangleAlert } from "lucide-react";
import { Dialog } from "@/components/ui/Dialog";
import { Button } from "@/components/ui/button";
import { useConfirm } from "@/components/shared/ConfirmDialog";
import PdfPreview from "@/components/mail/ReadingPane/PdfPreview";
import { SaveEditedDialog } from "@/components/files/SaveEditedDialog";
import { apiPutBytes } from "@/lib/api";
import { errorMessage } from "@/lib/apiErrors";
import { saveUrlAs } from "@/lib/bodyImage";
import { appLocale } from "@/lib/dateLocale";
import { useTranslations } from "@/lib/i18n";
import {
  PdfSignError,
  TEXT_BOX_EM,
  hasDigitalSignature,
  openForStamping,
  pageGeometry,
  shownSize,
  signedFileName,
  stampPdf,
  textWidthEm,
  type OpenedPdf,
} from "@/lib/pdfSign";
import { randomUUID } from "@/lib/uuid";
import { attachToOpenCompose } from "@/hooks/useForwardAsAttachment";
import { invalidateFiles, uploadFileTo } from "@/hooks/useFiles";
import { useReplyActions } from "@/hooks/useReplyActions";
import { useUiStore } from "@/stores/useUiStore";
import type { FileEntry, FileConflictResponse } from "@/types/files";
import type { MessageDetail } from "@/types/message";
import { SignatureChooser, type ChosenSignature } from "./SignatureChooser";
import { StampLayer, centredAt, type Placed, type StampLook, type StampRole } from "./StampLayer";

/** What is signed: a mail attachment (reply or forward with the copy, or keep it in Files) or a file in Files (a new version or a copy). */
export type SignSource =
  | { kind: "attachment"; message: MessageDetail; attachmentId: string; filename: string; url: string; filesOn: boolean }
  | { kind: "file"; file: FileEntry; url: string };

/** The size a new stamp gets, in points of the page (A4 is 595 wide): a signature, initials; the date's font size. */
const SIGNATURE_PT = 170;
const INITIALS_PT = 55;
const DATE_PT = 11;

type Ready = { role: StampRole; look: StampLook; aspect: number };

type Load =
  | { status: "loading" }
  | { status: "error"; reason: "password" | "unreadable" | "fetch" }
  | { status: "ready"; bytes: Uint8Array; opened: OpenedPdf; signed: boolean };

/** Today as digits in the user's date format (2026-12-25, 25.12.2026, 12/25/2026), which Helvetica can write. */
function today(): string {
  return new Date().toLocaleDateString(appLocale(), { year: "numeric", month: "2-digit", day: "2-digit", numberingSystem: "latn" });
}

/**
 * Sign a PDF (#265): place a signature, initials and the date on its pages
 * (a click or tap where it goes; moved and sized after), then reply or
 * forward with the signed copy, keep it in Files (a new version of a file
 * there, or a copy), or download it. The stamping is done here, in the
 * browser (lib/pdfSign); a visual signature, not a digital one, as the dialog
 * says.
 */
export default function PdfSignDialog({ source, onClose, onSent }: { source: SignSource; onClose: () => void; onSent?: () => void }) {
  const t = useTranslations("pdfSign");
  const tc = useTranslations("common");
  const confirm = useConfirm();
  const qc = useQueryClient();
  const { reply, forward } = useReplyActions();
  const filename = source.kind === "file" ? source.file.name : source.filename;
  const [load, setLoad] = useState<Load>({ status: "loading" });
  const [items, setItems] = useState<Placed[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [focusId, setFocusId] = useState<string | null>(null);
  const [armed, setArmed] = useState<Ready | null>(null);
  const [choosing, setChoosing] = useState<"signature" | "initials" | null>(null);
  const [current, setCurrent] = useState(1);
  const [busy, setBusy] = useState(false);
  const [savingCopy, setSavingCopy] = useState<File | null>(null);
  const urls = useRef<string[]>([]);
  const done = useRef(false);

  useEffect(() => {
    const abort = new AbortController();
    (async () => {
      let bytes: Uint8Array;
      try {
        const r = await fetch(source.url, { credentials: "same-origin", signal: abort.signal });
        if (!r.ok) throw new Error(String(r.status));
        bytes = new Uint8Array(await r.arrayBuffer());
      } catch {
        if (!abort.signal.aborted) setLoad({ status: "error", reason: "fetch" });
        return;
      }
      try {
        const opened = await openForStamping(bytes);
        if (!abort.signal.aborted) setLoad({ status: "ready", bytes, opened, signed: hasDigitalSignature(bytes) });
      } catch (e) {
        if (!abort.signal.aborted) setLoad({ status: "error", reason: e instanceof PdfSignError ? e.reason : "unreadable" });
      }
    })();
    return () => abort.abort();
  }, [source.url]);

  useEffect(
    () => () => {
      for (const u of urls.current) URL.revokeObjectURL(u);
    },
    [],
  );

  const opened = load.status === "ready" ? load.opened : null;
  /** Each page's height / width as shown, and its width in points. */
  const shapes = useMemo(() => {
    if (!opened) return [];
    return Array.from({ length: opened.pageCount }, (_, i) => {
      const s = shownSize(pageGeometry(opened.doc.getPage(i)));
      return { shape: s.height / s.width, width: s.width };
    });
  }, [opened]);
  const shapeOf = useCallback((page: number) => shapes[page - 1] ?? { shape: 1.414, width: 595 }, [shapes]);

  const place = useCallback(
    (ready: Ready, page: number, fx: number, fy: number) => {
      const { shape, width } = shapeOf(page);
      const points = ready.role === "signature" ? SIGNATURE_PT : ready.role === "initials" ? INITIALS_PT : DATE_PT * ready.aspect * TEXT_BOX_EM;
      const w = Math.min(0.6, points / width);
      const item: Placed = { id: randomUUID(), role: ready.role, page, look: ready.look, ...centredAt({ w, aspect: ready.aspect }, fx, fy, shape) };
      setItems((all) => [...all, item]);
      setSelected(item.id);
      setFocusId(item.id);
      setArmed(null);
    },
    [shapeOf],
  );

  const chosen = (role: "signature" | "initials", s: ChosenSignature) => {
    setChoosing(null);
    const url = URL.createObjectURL(new Blob([s.png as BlobPart], { type: "image/png" }));
    urls.current.push(url);
    setArmed({ role, aspect: s.aspect, look: { kind: "image", url, png: s.png } });
  };

  const armDate = async () => {
    const text = today();
    const perEm = await textWidthEm(text);
    setArmed({ role: "date", aspect: perEm / TEXT_BOX_EM, look: { kind: "text", text, perEm } });
  };

  const labelOf = (p: Placed) => t(p.role === "signature" ? "stampSignature" : p.role === "initials" ? "stampInitials" : "stampDate", { page: p.page });
  const named = (n: string) => t("signedName", { name: n });

  /** The signed PDF, stamped on a fresh copy of the original each time. */
  const build = async (): Promise<File> => {
    if (load.status !== "ready") throw new Error("not loaded");
    const fresh = await openForStamping(load.bytes);
    const bytes = await stampPdf(
      fresh,
      items.map((p) => ({
        page: p.page,
        x: p.x,
        y: p.y,
        w: p.w,
        aspect: p.aspect,
        stamp: p.look.kind === "image" ? { kind: "image" as const, png: p.look.png } : { kind: "text" as const, text: p.look.text },
      })),
    );
    return new File([bytes as BlobPart], signedFileName(filename, named), { type: "application/pdf" });
  };

  const run = async (action: (file: File) => Promise<void>) => {
    setBusy(true);
    try {
      await action(await build());
    } catch (e) {
      toast.error(t("failed", { error: errorMessage(e) }));
    } finally {
      setBusy(false);
    }
  };

  const finish = () => {
    done.current = true;
    onClose();
  };

  const sendWith = (how: "reply" | "forward") =>
    run(async (file) => {
      if (source.kind !== "attachment") return;
      const message = source.message;
      finish();
      onSent?.();
      if (how === "forward") {
        forward(message, { attachmentId: source.attachmentId, file });
        return;
      }
      await reply(message, { all: false, existing: null });
      await attachToOpenCompose([file], "reply");
    });

  const download = () =>
    run(async (file) => {
      const url = URL.createObjectURL(file);
      saveUrlAs(url, file.name);
      window.setTimeout(() => URL.revokeObjectURL(url), 60_000);
    });

  const saveVersion = () =>
    run(async (file) => {
      if (source.kind !== "file") return;
      const f = source.file;
      const { status } = await apiPutBytes<FileEntry | FileConflictResponse>(
        `/files/${f.id}/content?client=web&note=${encodeURIComponent(t("versionNote"))}`,
        file,
        { "If-Match": `"${f.etag}"` },
        [412],
      );
      invalidateFiles(qc);
      if (status === 412) toast.warning(t("versionConflict"));
      else toast.success(t("savedVersion", { name: f.name }));
      finish();
    });

  const saveCopyNextTo = () =>
    run(async (file) => {
      if (source.kind !== "file") return;
      const saved = await uploadFileTo(source.file.parent_id, file, "web");
      invalidateFiles(qc);
      toast.success(t("savedCopy", { name: saved.name }), {
        action: { label: t("show"), onClick: () => useUiStore.getState().setFilesPlace(saved.parent_id === null ? null : String(saved.parent_id), true) },
      });
      finish();
    });

  const ready = load.status === "ready";
  const canAct = ready && items.length > 0 && !busy;
  const selectedItem = items.find((i) => i.id === selected) ?? null;

  const footer = (
    <div className="flex flex-wrap items-center justify-end gap-2">
      <Button variant="ghost" onClick={() => void download()} disabled={!canAct} data-testid="sign-download">
        <Download />
        {tc("download")}
      </Button>
      {source.kind === "attachment" ? (
        <>
          {source.filesOn && (
            <Button variant="outline" onClick={() => void run(async (file) => setSavingCopy(file))} disabled={!canAct} data-testid="sign-save-to-files">
              <FolderInput />
              {t("saveToFiles")}
            </Button>
          )}
          <Button variant="outline" onClick={() => void sendWith("forward")} disabled={!canAct} data-testid="sign-forward">
            <Forward />
            {t("forward")}
          </Button>
          <Button onClick={() => void sendWith("reply")} disabled={!canAct} data-testid="sign-reply">
            <Reply />
            {t("reply")}
          </Button>
        </>
      ) : (
        <>
          <Button variant="outline" onClick={() => void saveCopyNextTo()} disabled={!canAct} data-testid="sign-save-copy">
            <FilePlus2 />
            {t("saveCopy")}
          </Button>
          <Button onClick={() => void saveVersion()} disabled={!canAct} data-testid="sign-save-version">
            <Save />
            {t("saveVersion")}
          </Button>
        </>
      )}
    </div>
  );

  const toolButton = "inline-flex items-center gap-1.5 rounded-md border border-border px-2.5 py-1.5 text-sm hover:bg-accent disabled:opacity-50";

  return (
    <Dialog
      title={t("title", { name: filename })}
      onClose={onClose}
      size="full"
      mobile="full"
      dismissOnOutside={false}
      initialFocus={false}
      confirmClose={() => (done.current || items.length === 0 ? true : confirm({ message: t("discard"), confirmLabel: t("discardConfirm"), destructive: true }))}
      // Arrow keys and the like stay in here (the preview behind steps through files with them).
      onKeyDown={(e) => e.stopPropagation()}
      onEscapeKeyDown={(e) => {
        if (armed || selected) {
          e.preventDefault();
          setArmed(null);
          setSelected(null);
        }
      }}
      bodyClassName="flex min-h-0 flex-col overflow-hidden p-0"
      testId="pdf-sign-dialog"
      footer={footer}
    >
      <div className="flex shrink-0 flex-col gap-2 border-b border-border px-3 py-2">
        <div className="flex flex-wrap items-center gap-2" role="toolbar" aria-label={t("tools")}>
          <button type="button" className={toolButton} disabled={!ready} onClick={() => setChoosing("signature")} data-testid="sign-tool-signature">
            <Signature className="size-4" />
            {t("signature")}
          </button>
          <button type="button" className={toolButton} disabled={!ready} onClick={() => setChoosing("initials")} data-testid="sign-tool-initials">
            <PenLine className="size-4" />
            {t("initials")}
          </button>
          <button type="button" className={toolButton} disabled={!ready} onClick={() => void armDate()} data-testid="sign-tool-date">
            <CalendarDays className="size-4" />
            {t("date")}
          </button>
          {selectedItem && (
            <button
              type="button"
              className={toolButton}
              onClick={() => {
                setItems((all) => all.filter((i) => i.id !== selectedItem.id));
                setSelected(null);
              }}
              data-testid="sign-remove"
            >
              <Trash2 className="size-4" />
              {t("remove")}
            </button>
          )}
        </div>
        <p className="flex items-start gap-1.5 text-xs text-muted-foreground" role="status">
          {armed ? (
            <>
              <span>{t("placeHint")}</span>
              <button type="button" className="font-medium text-primary underline-offset-2 hover:underline" onClick={() => place(armed, current, 0.5, 0.5)} data-testid="sign-place-here">
                {t("placeOnPage", { page: current })}
              </button>
            </>
          ) : selectedItem ? (
            t("moveHint")
          ) : (
            <>
              <Info className="mt-px size-3.5 shrink-0" aria-hidden />
              {t("visualNote")}
            </>
          )}
        </p>
        {load.status === "ready" && load.signed && (
          <p className="flex items-start gap-1.5 text-xs text-amber-700 dark:text-amber-400" data-testid="sign-already-signed">
            <TriangleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
            {t("alreadySigned")}
          </p>
        )}
      </div>

      <div
        className="relative flex min-h-0 flex-1 items-center justify-center bg-muted/40"
        onPointerDown={(e) => {
          if (!(e.target as HTMLElement).closest("[data-testid=sign-stamp]")) setSelected(null);
        }}
      >
        {load.status === "loading" ? (
          <p className="text-sm text-muted-foreground">{t("loading")}</p>
        ) : load.status === "error" ? (
          <p className="max-w-md p-4 text-center text-sm text-muted-foreground" data-testid="sign-error">
            {load.reason === "password" ? t("passwordProtected") : load.reason === "fetch" ? t("loadFailed") : t("unreadable")}
          </p>
        ) : (
          <Suspense fallback={<p className="text-sm text-muted-foreground">{t("loading")}</p>}>
            <PdfPreview
              url={source.url}
              data={load.bytes}
              fallback={<p className="p-4 text-sm text-muted-foreground">{t("unreadable")}</p>}
              onPageChange={setCurrent}
              pageOverlay={(page) => (
                <StampLayer
                  page={page}
                  shape={shapeOf(page).shape}
                  items={items.filter((i) => i.page === page)}
                  armed={!!armed}
                  selected={selected}
                  focusId={focusId}
                  labelOf={labelOf}
                  removeLabel={t("remove")}
                  onPlace={(p, fx, fy) => armed && place(armed, p, fx, fy)}
                  onSelect={setSelected}
                  onChange={(changed) => setItems((all) => all.map((i) => (i.id === changed.id ? changed : i)))}
                  onRemove={(id) => {
                    setItems((all) => all.filter((i) => i.id !== id));
                    setSelected(null);
                  }}
                />
              )}
            />
          </Suspense>
        )}
      </div>

      {choosing && <SignatureChooser kind={choosing} onChoose={(s) => chosen(choosing, s)} onClose={() => setChoosing(null)} />}
      {savingCopy && (
        <SaveEditedDialog
          file={savingCopy}
          onClose={() => setSavingCopy(null)}
          onSaved={() => {
            setSavingCopy(null);
            finish();
          }}
        />
      )}
    </Dialog>
  );
}
