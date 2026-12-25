"use client";

import { useEffect, useRef } from "react";
import { X } from "lucide-react";
import { cn } from "@/lib/utils";
import { TEXT_BASELINE_EM, TEXT_BOX_EM, TEXT_RGB } from "@/lib/pdfSign";

/** What a placed stamp shows. */
export type StampLook =
  | { kind: "image"; url: string; png: Uint8Array }
  | { kind: "text"; text: string; /** Its width in Helvetica per em. */ perEm: number };

export type StampRole = "signature" | "initials" | "date";

/** A stamp on a page, as fractions of the shown page (top left 0,0). */
export interface Placed {
  id: string;
  role: StampRole;
  page: number;
  x: number;
  y: number;
  w: number;
  /** Width / height. */
  aspect: number;
  look: StampLook;
}

/** Narrowest a stamp gets, as a fraction of the page's width. */
const MIN_W = 0.03;
const STEP = 0.005;
const BIG_STEP = 0.05;
const INK = `rgb(${TEXT_RGB.map((c) => Math.round(c * 255)).join(",")})`;

/** The stamp kept on its page: not wider or taller than it, not past its edges. `shape` is the page's height / width. */
export function clampPlaced<T extends Pick<Placed, "x" | "y" | "w" | "aspect">>(p: T, shape: number): T {
  const maxW = Math.min(1, p.aspect * shape);
  const w = Math.min(maxW, Math.max(Math.min(MIN_W, maxW), p.w));
  const h = w / (p.aspect * shape);
  return { ...p, w, x: Math.min(1 - w, Math.max(0, p.x)), y: Math.min(1 - h, Math.max(0, p.y)) };
}

/** A stamp `w` wide with its centre at fx, fy. */
export function centredAt<T extends Pick<Placed, "w" | "aspect">>(p: T, fx: number, fy: number, shape: number): T & { x: number; y: number } {
  const h = p.w / (p.aspect * shape);
  return clampPlaced({ ...p, x: fx - p.w / 2, y: fy - h / 2 }, shape);
}

type Gesture =
  | { kind: "move" | "resize"; id: number; x0: number; y0: number; start: Placed; rect: DOMRect }
  | { kind: "pinch"; dist0: number; start: Placed; rect: DOMRect };

function StampItem({
  item,
  shape,
  selected,
  label,
  removeLabel,
  focus,
  onSelect,
  onChange,
  onRemove,
}: {
  item: Placed;
  shape: number;
  selected: boolean;
  label: string;
  removeLabel: string;
  focus: boolean;
  onSelect: () => void;
  onChange: (p: Placed) => void;
  onRemove: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const pointers = useRef(new Map<number, { x: number; y: number }>());
  const gesture = useRef<Gesture | null>(null);

  // A finger on a stamp moves or sizes it: the preview's pinch-zoom and
  // scrolling (touch listeners on the scroller) do not see it.
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const stop = (e: TouchEvent) => e.stopPropagation();
    el.addEventListener("touchstart", stop, { passive: true });
    el.addEventListener("touchmove", stop, { passive: true });
    return () => {
      el.removeEventListener("touchstart", stop);
      el.removeEventListener("touchmove", stop);
    };
  }, []);

  useEffect(() => {
    if (focus) ref.current?.focus({ preventScroll: false });
  }, [focus]);

  const pageRect = () => ref.current?.parentElement?.getBoundingClientRect() ?? new DOMRect(0, 0, 1, 1);

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if ((e.target as HTMLElement).closest("[data-stamp-remove]")) return;
    if (e.pointerType === "mouse" && e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    onSelect();
    ref.current?.focus({ preventScroll: true });
    e.currentTarget.setPointerCapture(e.pointerId);
    pointers.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    const rect = pageRect();
    if (pointers.current.size === 2) {
      const [a, b] = [...pointers.current.values()];
      gesture.current = { kind: "pinch", dist0: Math.hypot(a.x - b.x, a.y - b.y) || 1, start: item, rect };
    } else if (pointers.current.size === 1) {
      const kind = (e.target as HTMLElement).closest("[data-stamp-resize]") ? "resize" : "move";
      gesture.current = { kind, id: e.pointerId, x0: e.clientX, y0: e.clientY, start: item, rect };
    }
  };

  const onPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!pointers.current.has(e.pointerId)) return;
    pointers.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    const g = gesture.current;
    if (!g) return;
    if (g.kind === "pinch") {
      const [a, b] = [...pointers.current.values()];
      if (!a || !b) return;
      const w = g.start.w * (Math.hypot(a.x - b.x, a.y - b.y) / g.dist0);
      const cx = g.start.x + g.start.w / 2;
      const cy = g.start.y + g.start.w / (g.start.aspect * shape) / 2;
      onChange(centredAt({ ...g.start, w }, cx, cy, shape));
      return;
    }
    if (g.id !== e.pointerId) return;
    const dx = (e.clientX - g.x0) / g.rect.width;
    const dy = (e.clientY - g.y0) / g.rect.height;
    if (g.kind === "move") onChange(clampPlaced({ ...g.start, x: g.start.x + dx, y: g.start.y + dy }, shape));
    else onChange(clampPlaced({ ...g.start, w: g.start.w + dx }, shape));
  };

  const onPointerEnd = (e: React.PointerEvent<HTMLDivElement>) => {
    pointers.current.delete(e.pointerId);
    // The finger left on a pinch moves the stamp on from where it is now.
    const [rest] = [...pointers.current.entries()];
    gesture.current = rest ? { kind: "move", id: rest[0], x0: rest[1].x, y0: rest[1].y, start: item, rect: pageRect() } : null;
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? BIG_STEP : STEP;
    const moves: Record<string, [number, number]> = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] };
    const move = moves[e.key];
    if (move) {
      e.preventDefault();
      onChange(clampPlaced({ ...item, x: item.x + move[0], y: item.y + move[1] }, shape));
    } else if (e.key === "+" || e.key === "=") {
      e.preventDefault();
      onChange(clampPlaced({ ...item, w: item.w * 1.1 }, shape));
    } else if (e.key === "-" || e.key === "_") {
      e.preventDefault();
      onChange(clampPlaced({ ...item, w: item.w / 1.1 }, shape));
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      onRemove();
    }
  };

  return (
    <div
      ref={ref}
      role="button"
      tabIndex={0}
      aria-label={label}
      aria-pressed={selected}
      data-testid="sign-stamp"
      data-role={item.role}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerEnd}
      onPointerCancel={onPointerEnd}
      onFocus={onSelect}
      onKeyDown={onKeyDown}
      onClick={(e) => e.stopPropagation()}
      className={cn(
        "pointer-events-auto absolute cursor-move select-none outline-none",
        selected ? "ring-2 ring-primary ring-offset-1" : "hover:ring-1 hover:ring-primary/50 focus-visible:ring-2 focus-visible:ring-primary",
      )}
      style={{ left: `${item.x * 100}%`, top: `${item.y * 100}%`, width: `${item.w * 100}%`, aspectRatio: String(item.aspect), touchAction: "none" }}
    >
      {item.look.kind === "image" ? (
        // eslint-disable-next-line @next/next/no-img-element -- the signature's own PNG (object URL)
        <img src={item.look.url} alt="" draggable={false} className="pointer-events-none size-full" />
      ) : (
        <svg viewBox={`0 0 ${item.look.perEm} ${TEXT_BOX_EM}`} className="pointer-events-none size-full overflow-visible" aria-hidden>
          <text
            x={0}
            y={TEXT_BASELINE_EM}
            fontSize={1}
            fill={INK}
            fontFamily="Helvetica, Arial, 'Liberation Sans', sans-serif"
            textLength={item.look.perEm}
            lengthAdjust="spacingAndGlyphs"
          >
            {item.look.text}
          </text>
        </svg>
      )}
      {selected && (
        <>
          <button
            type="button"
            data-stamp-remove=""
            onClick={(e) => {
              e.stopPropagation();
              onRemove();
            }}
            className="absolute -right-3 -top-3 flex size-6 items-center justify-center rounded-full border border-border bg-background text-muted-foreground shadow hover:text-destructive"
            title={removeLabel}
            aria-label={removeLabel}
            tabIndex={-1}
          >
            <X className="size-3.5" />
          </button>
          <span
            data-stamp-resize=""
            aria-hidden
            className="absolute -bottom-2 -right-2 size-4 cursor-nwse-resize rounded-sm border-2 border-primary bg-background"
          />
        </>
      )}
    </div>
  );
}

/**
 * The stamps of one page, over it: with a stamp ready (`armed`) a click or
 * tap places it there; a stamp is moved by dragging, sized from its corner
 * or with two fingers, and with the keys when focused (arrows move, Shift
 * for larger steps, + and − size, Delete removes).
 */
export function StampLayer({
  page,
  shape,
  items,
  armed,
  selected,
  focusId,
  labelOf,
  removeLabel,
  onPlace,
  onSelect,
  onChange,
  onRemove,
}: {
  page: number;
  /** The page's height / width as shown. */
  shape: number;
  items: Placed[];
  armed: boolean;
  selected: string | null;
  focusId: string | null;
  labelOf: (p: Placed) => string;
  removeLabel: string;
  onPlace: (page: number, fx: number, fy: number) => void;
  onSelect: (id: string | null) => void;
  onChange: (p: Placed) => void;
  onRemove: (id: string) => void;
}) {
  return (
    <div
      className={cn("absolute inset-0", armed ? "cursor-crosshair" : "pointer-events-none")}
      data-testid={`sign-page-${page}`}
      onClick={
        armed
          ? (e) => {
              const r = e.currentTarget.getBoundingClientRect();
              onPlace(page, (e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height);
            }
          : undefined
      }
    >
      {items.map((it) => (
        <StampItem
          key={it.id}
          item={it}
          shape={shape}
          selected={selected === it.id}
          label={labelOf(it)}
          removeLabel={removeLabel}
          focus={focusId === it.id}
          onSelect={() => onSelect(it.id)}
          onChange={onChange}
          onRemove={() => onRemove(it.id)}
        />
      ))}
    </div>
  );
}
