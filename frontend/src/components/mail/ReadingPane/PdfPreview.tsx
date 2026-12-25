"use client";

import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { Maximize2, Minus, Plus } from "lucide-react";
import type { PDFDocumentProxy, PDFPageProxy, RenderTask, TextLayer } from "pdfjs-dist";
import { useTranslations } from "@/lib/i18n";
import { registerTextLayer, unregisterTextLayer } from "./pdfTextSelection";
import "./pdfTextLayer.css";

/**
 * PDF attachment preview drawn with pdf.js onto canvases, the same on every
 * platform: Chrome's own viewer is blocked in the sandboxed frame, Android
 * Chrome only offers "Open" and the Android app's WebView cannot show PDFs.
 *
 * pdf.js (this module's chunk) and its worker are only downloaded when a PDF
 * is opened. The worker and the data it fetches on demand are served from
 * this origin under /pdfjs/<version>/ (scripts/copy-pdfjs.mjs).
 *
 * Pages are laid out as white placeholders at their size; only pages near the
 * viewport are rendered (and at most MAX_RENDERED of them at a time), others
 * give their canvas back, so long documents do not hold every page in memory.
 *
 * Over each rendered page lies pdf.js' text layer: the page's text as
 * transparent spans where it is drawn, so it can be selected and copied
 * (also the invisible text of a scan made searchable). It is laid out once
 * per page and follows zoom through CSS (--total-scale-factor), and goes
 * with the canvas when the page leaves the viewport.
 */

const BASE_PATH = process.env.NEXT_PUBLIC_BASE_PATH || "";
/** Widest a page is shown at zoom 1 (a page as wide as a desktop dialog is hard to read). */
const MAX_FIT_WIDTH = 1000;
const MIN_ZOOM = 0.5;
const MAX_ZOOM = 4;
const ZOOM_STEP = 1.25;
/** Pages kept rendered at once, the nearest to the current page. */
export const MAX_RENDERED = 8;
/** Canvas size cap in pixels (mobile browsers refuse or crash on larger ones). */
const MAX_CANVAS_PIXELS = 16_777_216;
/** Longer documents are offered as a download (every page is laid out). */
export const MAX_PAGES = 500;
/** Largest image pdf.js decodes, in pixels; larger ones are left out instead of filling memory. */
export const MAX_IMAGE_PIXELS = 67_108_864;
/** Tries more when the server is too busy to convert (429/503 with Retry-After). */
const BUSY_RETRIES = 3;
const MAX_RETRY_WAIT_S = 30;
/** Wait for zoom to settle before redrawing pages at the new size. */
const RERENDER_DELAY_MS = 200;
const PAGE_GAP = 12;
const PADDING = 12;

type Pdfjs = typeof import("pdfjs-dist");

let pdfjsPromise: Promise<Pdfjs> | null = null;

function loadPdfjs(): Promise<Pdfjs> {
  pdfjsPromise ??= import("pdfjs-dist")
    .then((m) => {
      m.GlobalWorkerOptions.workerSrc = `${pdfjsDir(m.version)}/pdf.worker.min.js`;
      return m;
    })
    .catch((e) => {
      pdfjsPromise = null;
      throw e;
    });
  return pdfjsPromise;
}

function pdfjsDir(version: string): string {
  return `${BASE_PATH}/pdfjs/${version}`;
}

function clampZoom(z: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));
}

function releaseTextLayer(holder: HTMLElement) {
  for (const layer of holder.querySelectorAll<HTMLElement>(".textLayer")) unregisterTextLayer(layer);
  holder.replaceChildren();
}

function releaseCanvases(holder: HTMLElement) {
  for (const c of holder.querySelectorAll("canvas")) {
    // A zero-size canvas frees its bitmap right away (Safari keeps it otherwise).
    c.width = 0;
    c.height = 0;
  }
  holder.replaceChildren();
}

type DocState =
  | { status: "loading" }
  | { status: "error" }
  | { status: "tooLong"; numPages: number }
  | { status: "ready"; doc: PDFDocumentProxy; numPages: number; aspect: number };

interface PdfPreviewProps {
  url: string;
  /** The PDF's bytes, when the caller has them (signing, #265): not fetched from `url` then. */
  data?: Uint8Array;
  /** Shown instead of the pages when the PDF cannot be read (encrypted, damaged, not loaded). */
  fallback: ReactNode;
  /** Shown while the PDF is fetched (an office file is converted first, which takes a while). */
  loadingText?: string;
  /** Shown instead of the pages when there are more than MAX_PAGES (default: `fallback`). */
  tooLong?: (numPages: number) => ReactNode;
  /** Drawn over each page, filling it (signing: the stamps placed on it). */
  pageOverlay?: (pageNumber: number) => ReactNode;
  /** The page across the upper third of the view, as it changes. */
  onPageChange?: (pageNumber: number) => void;
}

/**
 * The PDF's bytes. A server too busy to convert (429/503 with Retry-After)
 * is asked again a few times, after the wait it names.
 */
async function fetchPdf(url: string, signal: AbortSignal): Promise<ArrayBuffer> {
  for (let attempt = 0; ; attempt++) {
    const r = await fetch(url, { credentials: "same-origin", signal });
    if (r.ok) return r.arrayBuffer();
    const wait = Number(r.headers.get("retry-after"));
    if ((r.status === 429 || r.status === 503) && attempt < BUSY_RETRIES && wait > 0) {
      await new Promise((resolve) => setTimeout(resolve, Math.min(wait, MAX_RETRY_WAIT_S) * 1000));
      if (signal.aborted) throw new Error("aborted");
      continue;
    }
    throw new Error(`HTTP ${r.status}`);
  }
}

export default function PdfPreview({ url, data: given, fallback, loadingText, tooLong, pageOverlay, onPageChange }: PdfPreviewProps) {
  const t = useTranslations("reader.attachments");
  const [state, setState] = useState<DocState>({ status: "loading" });

  useEffect(() => {
    let cancelled = false;
    let destroy: (() => Promise<void>) | null = null;
    // Closed or moved on: the server stops converting (and counting it).
    const abort = new AbortController();
    (async () => {
      try {
        // pdf.js takes the bytes it is given to its worker: a copy of the caller's.
        const [pdfjs, data] = await Promise.all([loadPdfjs(), given ? given.slice().buffer : fetchPdf(url, abort.signal)]);
        if (cancelled) return;
        const dir = pdfjsDir(pdfjs.version);
        // No onPassword: an encrypted PDF rejects with PasswordException.
        const task = pdfjs.getDocument({
          data: new Uint8Array(data),
          wasmUrl: `${dir}/wasm/`,
          standardFontDataUrl: `${dir}/standard_fonts/`,
          iccUrl: `${dir}/iccs/`,
          enableXfa: false,
          maxImageSize: MAX_IMAGE_PIXELS,
        });
        destroy = () => task.destroy();
        const doc = await task.promise;
        if (cancelled) return;
        if (doc.numPages > MAX_PAGES) {
          setState({ status: "tooLong", numPages: doc.numPages });
          void task.destroy().catch(() => {});
          destroy = null;
          return;
        }
        const first = await doc.getPage(1);
        const vp = first.getViewport({ scale: 1 });
        if (cancelled) return;
        setState({ status: "ready", doc, numPages: doc.numPages, aspect: vp.height / vp.width });
      } catch {
        if (!cancelled) setState({ status: "error" });
      }
    })();
    return () => {
      cancelled = true;
      abort.abort();
      void destroy?.().catch(() => {});
    };
  }, [url, given]);

  if (state.status === "error") return <>{fallback}</>;
  if (state.status === "tooLong") return <>{tooLong ? tooLong(state.numPages) : fallback}</>;
  if (state.status === "loading") {
    return <p className="text-sm text-muted-foreground">{loadingText ?? t("loading")}</p>;
  }
  return <PdfPages doc={state.doc} numPages={state.numPages} firstAspect={state.aspect} pageOverlay={pageOverlay} onPageChange={onPageChange} />;
}

function PdfPages({
  doc,
  numPages,
  firstAspect,
  pageOverlay,
  onPageChange,
}: {
  doc: PDFDocumentProxy;
  numPages: number;
  firstAspect: number;
  pageOverlay?: (pageNumber: number) => ReactNode;
  onPageChange?: (pageNumber: number) => void;
}) {
  const t = useTranslations("reader.attachments");
  const scrollRef = useRef<HTMLDivElement>(null);
  const pageEls = useRef<HTMLElement[]>([]);
  const [containerWidth, setContainerWidth] = useState(0);
  const [zoom, setZoom] = useState(1);
  const zoomRef = useRef(1);
  const pendingAnchor = useRef<{ ratio: number; x: number; y: number } | null>(null);
  const [aspects, setAspects] = useState<Record<number, number>>({ 1: firstAspect });
  const [near, setNear] = useState<Set<number>>(() => new Set([1, 2, 3].filter((n) => n <= numPages)));
  const [current, setCurrent] = useState(1);

  // Fit to the dialog width.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const measure = () => setContainerWidth(el.clientWidth);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const fitWidth = Math.max(100, Math.min(MAX_FIT_WIDTH, (containerWidth || MAX_FIT_WIDTH) - 2 * PADDING));
  const pageWidth = Math.round(fitWidth * zoom);

  // Redraw at the new size only once zooming has settled; meanwhile the
  // canvases are stretched.
  // 0 until the dialog has been measured, then the first size is taken at once.
  const [renderWidth, setRenderWidth] = useState(0);
  useEffect(() => {
    if (renderWidth === pageWidth || containerWidth === 0) return;
    const id = window.setTimeout(() => setRenderWidth(pageWidth), renderWidth === 0 ? 0 : RERENDER_DELAY_MS);
    return () => window.clearTimeout(id);
  }, [pageWidth, renderWidth, containerWidth]);

  const zoomTo = useCallback((next: number, anchor?: { x: number; y: number }) => {
    const z = clampZoom(next);
    const prev = zoomRef.current;
    if (Math.abs(z - prev) < 0.001) return;
    const el = scrollRef.current;
    const a = anchor ?? (el ? { x: el.clientWidth / 2, y: el.clientHeight / 2 } : { x: 0, y: 0 });
    pendingAnchor.current = { ratio: z / prev, ...a };
    zoomRef.current = z;
    setZoom(z);
  }, []);

  // Keep the point under the fingers / pointer / centre where it was.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    const p = pendingAnchor.current;
    if (!el || !p) return;
    pendingAnchor.current = null;
    el.scrollLeft = (el.scrollLeft + p.x) * p.ratio - p.x;
    el.scrollTop = (el.scrollTop + p.y) * p.ratio - p.y;
  }, [zoom]);

  // Ctrl+wheel (and trackpad pinch, which browsers send as ctrl+wheel), and
  // two-finger pinch on touch screens.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const local = (x: number, y: number) => {
      const r = el.getBoundingClientRect();
      return { x: x - r.left, y: y - r.top };
    };
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      zoomTo(zoomRef.current * Math.exp(-e.deltaY * 0.01), local(e.clientX, e.clientY));
    };
    let pinch: { dist: number; zoom: number } | null = null;
    let frame = 0;
    const dist = (ts: TouchList) => Math.hypot(ts[0].clientX - ts[1].clientX, ts[0].clientY - ts[1].clientY);
    const onTouchStart = (e: TouchEvent) => {
      if (e.touches.length === 2) pinch = { dist: dist(e.touches), zoom: zoomRef.current };
    };
    const onTouchMove = (e: TouchEvent) => {
      if (!pinch || e.touches.length !== 2) return;
      e.preventDefault();
      const d = dist(e.touches);
      const mid = local((e.touches[0].clientX + e.touches[1].clientX) / 2, (e.touches[0].clientY + e.touches[1].clientY) / 2);
      const target = pinch.zoom * (d / pinch.dist);
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => zoomTo(target, mid));
    };
    const onTouchEnd = (e: TouchEvent) => {
      if (e.touches.length < 2) pinch = null;
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("touchstart", onTouchStart, { passive: true });
    el.addEventListener("touchmove", onTouchMove, { passive: false });
    el.addEventListener("touchend", onTouchEnd);
    el.addEventListener("touchcancel", onTouchEnd);
    return () => {
      cancelAnimationFrame(frame);
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("touchstart", onTouchStart);
      el.removeEventListener("touchmove", onTouchMove);
      el.removeEventListener("touchend", onTouchEnd);
      el.removeEventListener("touchcancel", onTouchEnd);
    };
  }, [zoomTo]);

  // Pages within a screen above or below the viewport are "near".
  useEffect(() => {
    const root = scrollRef.current;
    if (!root) return;
    pageEls.current = [...root.querySelectorAll<HTMLElement>("[data-page]")];
    if (typeof IntersectionObserver === "undefined") return;
    const nearNow = new Set<number>();
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const n = Number((e.target as HTMLElement).dataset.page);
          if (e.isIntersecting) nearNow.add(n);
          else nearNow.delete(n);
        }
        setNear(new Set(nearNow));
      },
      { root, rootMargin: "100% 0px 100% 0px" },
    );
    for (const el of pageEls.current) io.observe(el);
    return () => io.disconnect();
  }, [numPages]);

  // Page counter: the page across the upper third of the viewport.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    let frame = 0;
    const update = () => {
      const mark = el.scrollTop + el.clientHeight / 3;
      let lo = 0;
      let hi = numPages - 1;
      while (lo < hi) {
        const mid = Math.ceil((lo + hi) / 2);
        const top = pageEls.current[mid]?.offsetTop ?? 0;
        if (top <= mark) lo = mid;
        else hi = mid - 1;
      }
      setCurrent(lo + 1);
    };
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(update);
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      el.removeEventListener("scroll", onScroll);
    };
  }, [numPages]);

  const onPageChangeRef = useRef(onPageChange);
  useEffect(() => {
    onPageChangeRef.current = onPageChange;
  });
  useEffect(() => onPageChangeRef.current?.(current), [current]);

  const rendered = useMemo(() => {
    const nearest = [...near].sort((a, b) => Math.abs(a - current) - Math.abs(b - current) || a - b);
    return new Set(nearest.slice(0, MAX_RENDERED));
  }, [near, current]);

  const onAspect = useCallback((n: number, aspect: number) => {
    setAspects((prev) => (Math.abs((prev[n] ?? 0) - aspect) < 1e-4 ? prev : { ...prev, [n]: aspect }));
  }, []);

  const pages = useMemo(() => Array.from({ length: numPages }, (_, i) => i + 1), [numPages]);

  // The canvases pdf.js keeps for measuring text go with the preview.
  useEffect(
    () => () => {
      void loadPdfjs()
        .then((m) => m.TextLayer.cleanup())
        .catch(() => {});
    },
    [],
  );

  const btn =
    "rounded-full p-1.5 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-30";

  return (
    <div className="relative h-full w-full" data-testid="pdf-preview">
      <div ref={scrollRef} data-preview-scroll="" className="h-full w-full overflow-auto" style={{ touchAction: "pan-x pan-y" }}>
        <div
          className="relative flex w-max min-w-full flex-col items-center"
          style={{ gap: PAGE_GAP, padding: `${PADDING}px ${PADDING}px 64px` }}
        >
          {pages.map((n) => (
            <PdfPage
              key={n}
              doc={doc}
              pageNumber={n}
              width={pageWidth}
              height={Math.round(pageWidth * (aspects[n] ?? firstAspect))}
              renderWidth={renderWidth}
              render={renderWidth > 0 && rendered.has(n)}
              label={t("pdfPage", { page: n, total: numPages })}
              failedText={t("previewFailed")}
              onAspect={onAspect}
              overlay={pageOverlay?.(n)}
            />
          ))}
        </div>
      </div>
      <div className="absolute bottom-3 left-1/2 flex -translate-x-1/2 items-center gap-1 rounded-full border border-border bg-background/90 px-2 py-1 text-xs shadow-lg backdrop-blur">
        <span className="px-1 tabular-nums text-muted-foreground" data-testid="pdf-page-counter">
          {t("pdfPage", { page: current, total: numPages })}
        </span>
        <button
          type="button"
          className={btn}
          onClick={() => zoomTo(zoomRef.current / ZOOM_STEP)}
          disabled={zoom <= MIN_ZOOM}
          title={t("zoomOut")}
          aria-label={t("zoomOut")}
        >
          <Minus className="size-4" />
        </button>
        <button
          type="button"
          className={btn}
          onClick={() => zoomTo(1)}
          title={t("zoomFit")}
          aria-label={t("zoomFit")}
        >
          <Maximize2 className="size-4" />
        </button>
        <button
          type="button"
          className={btn}
          onClick={() => zoomTo(zoomRef.current * ZOOM_STEP)}
          disabled={zoom >= MAX_ZOOM}
          title={t("zoomIn")}
          aria-label={t("zoomIn")}
        >
          <Plus className="size-4" />
        </button>
      </div>
    </div>
  );
}

interface PdfPageProps {
  doc: PDFDocumentProxy;
  pageNumber: number;
  /** CSS size of the page box now (follows zoom immediately). */
  width: number;
  height: number;
  /** CSS width the canvas is drawn for (follows zoom once it settles). */
  renderWidth: number;
  render: boolean;
  label: string;
  failedText: string;
  onAspect: (n: number, aspect: number) => void;
  overlay?: ReactNode;
}

const PdfPage = memo(function PdfPage({
  doc,
  pageNumber,
  width,
  height,
  renderWidth,
  render,
  label,
  failedText,
  onAspect,
  overlay,
}: PdfPageProps) {
  const holderRef = useRef<HTMLDivElement>(null);
  const textRef = useRef<HTMLDivElement>(null);
  const pageRef = useRef<PDFPageProxy | null>(null);
  const [failed, setFailed] = useState(false);
  /** The page's width in PDF points (as shown, rotation applied), once known. */
  const [pointWidth, setPointWidth] = useState(0);

  useEffect(() => {
    const holder = holderRef.current;
    if (!holder) return;
    if (!render) {
      releaseCanvases(holder);
      pageRef.current?.cleanup();
      return;
    }
    let cancelled = false;
    let task: RenderTask | null = null;
    let canvas: HTMLCanvasElement | null = null;
    (async () => {
      try {
        const page = await doc.getPage(pageNumber);
        if (cancelled) return;
        pageRef.current = page;
        const base = page.getViewport({ scale: 1 });
        onAspect(pageNumber, base.height / base.width);
        const scale = renderWidth / base.width;
        const cssArea = renderWidth * base.height * scale;
        const outputScale = Math.min(window.devicePixelRatio || 1, Math.sqrt(MAX_CANVAS_PIXELS / cssArea));
        const viewport = page.getViewport({ scale: scale * outputScale });
        canvas = document.createElement("canvas");
        canvas.width = Math.floor(viewport.width);
        canvas.height = Math.floor(viewport.height);
        canvas.style.display = "block";
        canvas.style.width = "100%";
        canvas.style.height = "100%";
        task = page.render({ canvas, viewport, background: "#ffffff" });
        await task.promise;
        if (cancelled) return;
        // Swap in the finished drawing; the previous one stays up until then.
        releaseCanvases(holder);
        holder.appendChild(canvas);
        canvas = null;
        setFailed(false);
      } catch {
        if (!cancelled) setFailed(true);
      } finally {
        if (canvas) {
          canvas.width = 0;
          canvas.height = 0;
        }
      }
    })();
    return () => {
      cancelled = true;
      task?.cancel();
    };
  }, [doc, pageNumber, render, renderWidth, onAspect]);

  // The text layer, laid out at scale 1 once per page: zoom only changes
  // --total-scale-factor, so a selection survives zooming.
  useEffect(() => {
    const holder = textRef.current;
    if (!holder || !render) return;
    let cancelled = false;
    let layer: TextLayer | null = null;
    (async () => {
      try {
        const [{ TextLayer: TextLayerClass }, page] = await Promise.all([loadPdfjs(), doc.getPage(pageNumber)]);
        if (cancelled) return;
        const viewport = page.getViewport({ scale: 1 });
        setPointWidth(viewport.width);
        const div = document.createElement("div");
        div.className = "textLayer";
        layer = new TextLayerClass({
          textContentSource: page.streamTextContent({ includeMarkedContent: true }),
          container: div,
          viewport,
        });
        await layer.render();
        if (cancelled) return;
        const end = document.createElement("div");
        end.className = "endOfContent";
        div.append(end);
        releaseTextLayer(holder);
        holder.append(div);
        registerTextLayer(div, end);
      } catch {
        // No text to select; the drawing is shown all the same.
      }
    })();
    return () => {
      cancelled = true;
      layer?.cancel();
      releaseTextLayer(holder);
    };
  }, [doc, pageNumber, render]);

  useEffect(() => {
    const holder = holderRef.current;
    return () => {
      if (holder) releaseCanvases(holder);
    };
  }, []);

  const style = { width, height } as CSSProperties & Record<string, string | number>;
  if (pointWidth > 0) style["--total-scale-factor"] = width / pointWidth;

  return (
    <div
      data-page={pageNumber}
      // With stamps on it the page holds controls: a group, not a picture.
      role={overlay ? "group" : "img"}
      aria-label={label}
      className="relative shrink-0 bg-white shadow-md"
      style={style}
    >
      <div ref={holderRef} className="absolute inset-0" />
      <div ref={textRef} className="absolute inset-0" />
      {failed && (
        <p className="absolute inset-0 flex items-center justify-center text-sm text-neutral-500">{failedText}</p>
      )}
      {overlay}
    </div>
  );
});
