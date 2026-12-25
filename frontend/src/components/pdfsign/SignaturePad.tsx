"use client";

import { forwardRef, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState } from "react";
import { useTranslations } from "@/lib/i18n";
import { inkToPng } from "@/lib/signatureImage";

type Point = { x: number; y: number };

/** What the pad gives its owner. */
export interface SignaturePadHandle {
  /** The ink as a PNG cut to it (transparent background), at twice the pad's size; null when empty. */
  toPng: () => Promise<{ png: Blob; width: number; height: number } | null>;
  clear: () => void;
}

/** How much larger the PNG is drawn than the pad shows (a signature is often stamped larger). */
const EXPORT_SCALE = 2;

function drawStrokes(ctx: CanvasRenderingContext2D, strokes: Point[][], scale: number, color: string) {
  ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
  ctx.strokeStyle = color;
  ctx.fillStyle = color;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.lineWidth = 2.6 * scale;
  for (const s of strokes) {
    if (s.length === 1) {
      ctx.beginPath();
      ctx.arc(s[0].x * scale, s[0].y * scale, 1.4 * scale, 0, Math.PI * 2);
      ctx.fill();
      continue;
    }
    ctx.beginPath();
    ctx.moveTo(s[0].x * scale, s[0].y * scale);
    // Through the midpoints, so the line is smooth rather than a polygon.
    for (let i = 1; i < s.length - 1; i++) {
      const mx = (s[i].x + s[i + 1].x) / 2;
      const my = (s[i].y + s[i + 1].y) / 2;
      ctx.quadraticCurveTo(s[i].x * scale, s[i].y * scale, mx * scale, my * scale);
    }
    const last = s[s.length - 1];
    ctx.lineTo(last.x * scale, last.y * scale);
    ctx.stroke();
  }
}

/**
 * A pad to draw a signature on with a finger, a pen or the mouse (pointer
 * events; the page does not scroll while drawing on it). The strokes are kept
 * in CSS pixels and drawn again at the screen's resolution when the pad
 * changes size, and at twice the size for the PNG.
 */
export const SignaturePad = forwardRef<SignaturePadHandle, { color: string; onChange?: (empty: boolean) => void; label: string }>(function SignaturePad(
  { color, onChange, label },
  ref,
) {
  const t = useTranslations("pdfSign");
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const strokes = useRef<Point[][]>([]);
  const drawing = useRef<{ id: number; stroke: Point[] } | null>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [empty, setEmpty] = useState(true);

  const redraw = useCallback(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    drawStrokes(ctx, strokes.current, canvas.width / Math.max(1, size.width), color);
  }, [color, size.width]);

  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const measure = () => setSize({ width: canvas.clientWidth, height: canvas.clientHeight });
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(measure);
    ro.observe(canvas);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || size.width === 0) return;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.round(size.width * dpr);
    canvas.height = Math.round(size.height * dpr);
    redraw();
  }, [size, redraw]);

  const changed = (isEmpty: boolean) => {
    setEmpty(isEmpty);
    onChange?.(isEmpty);
  };

  useImperativeHandle(
    ref,
    () => ({
      toPng: async () => {
        if (strokes.current.length === 0 || size.width === 0) return null;
        const out = document.createElement("canvas");
        out.width = Math.round(size.width * EXPORT_SCALE);
        out.height = Math.round(size.height * EXPORT_SCALE);
        const ctx = out.getContext("2d");
        if (!ctx) return null;
        drawStrokes(ctx, strokes.current, EXPORT_SCALE, color);
        return inkToPng(out);
      },
      clear: () => {
        strokes.current = [];
        redraw();
        changed(true);
      },
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `changed` only sets state and calls onChange
    [color, size, redraw],
  );

  const at = (e: React.PointerEvent<HTMLCanvasElement>): Point => {
    const r = e.currentTarget.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };

  return (
    <div className="relative">
      <canvas
        ref={canvasRef}
        aria-label={label}
        role="img"
        data-testid="signature-pad"
        className="block h-44 w-full cursor-crosshair rounded-md border border-dashed border-border bg-white"
        style={{ touchAction: "none" }}
        onPointerDown={(e) => {
          if (e.button !== 0 && e.pointerType === "mouse") return;
          e.currentTarget.setPointerCapture(e.pointerId);
          const stroke = [at(e)];
          drawing.current = { id: e.pointerId, stroke };
          strokes.current.push(stroke);
          redraw();
        }}
        onPointerMove={(e) => {
          const d = drawing.current;
          if (!d || d.id !== e.pointerId) return;
          const events = typeof e.nativeEvent.getCoalescedEvents === "function" ? e.nativeEvent.getCoalescedEvents() : [];
          const r = e.currentTarget.getBoundingClientRect();
          if (events.length > 0) for (const c of events) d.stroke.push({ x: c.clientX - r.left, y: c.clientY - r.top });
          else d.stroke.push(at(e));
          redraw();
        }}
        onPointerUp={(e) => {
          if (drawing.current?.id !== e.pointerId) return;
          drawing.current = null;
          changed(false);
        }}
        onPointerCancel={() => {
          drawing.current = null;
          changed(strokes.current.length === 0);
        }}
      />
      {/* The line to sign on, as on paper. */}
      <div aria-hidden className="pointer-events-none absolute inset-x-6 bottom-10 border-b border-neutral-300" />
      {empty && (
        <p aria-hidden className="pointer-events-none absolute inset-x-0 top-1/2 -translate-y-1/2 text-center text-sm text-neutral-400">
          {t("drawHere")}
        </p>
      )}
    </div>
  );
});
