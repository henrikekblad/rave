/*
 * Pictures of a signature for signing PDFs (#265): drawn on a pad or typed in
 * a handwriting font, as a PNG with a transparent background cut to the ink.
 *
 * The fonts are bundled (public/fonts/signature, SIL Open Font License,
 * OFL-*.txt beside them): Dancing Script and Caveat, Latin and Latin
 * Extended; letters outside those come from the device's own script font.
 * They are loaded with the FontFace API (only when signing), so the address
 * follows the base path.
 */

const BASE_PATH = process.env.NEXT_PUBLIC_BASE_PATH || "";

const LATIN = "U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD";
const LATIN_EXT = "U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C0,U+2113,U+2C60-2C7F,U+A720-A7FF";

export type SignatureFont = "dancing" | "caveat" | "device";

interface FontSpec {
  /** The family the font is registered as (none for the device's own). */
  family: string | null;
  files: string | null;
  /** Size relative to the others, so names come out about as large. */
  scale: number;
}

const FONTS: Record<SignatureFont, FontSpec> = {
  dancing: { family: "Rave Signature Dancing Script", files: "dancing-script", scale: 1 },
  caveat: { family: "Rave Signature Caveat", files: "caveat", scale: 1.12 },
  device: { family: null, files: null, scale: 1 },
};

export const SIGNATURE_FONTS: SignatureFont[] = ["dancing", "caveat", "device"];

/** Ink colours for a signature: black and a pen's blue. */
export const INK_COLORS = ["#111827", "#1d3a8a"] as const;

/** The CSS font-family list of a signature font. */
export function fontFamily(font: SignatureFont): string {
  const family = FONTS[font].family;
  return family ? `"${family}", cursive` : `"Segoe Script", "Bradley Hand", "Snell Roundhand", cursive`;
}

const loaded = new Map<SignatureFont, Promise<void>>();

/** Loads a bundled signature font (once); resolves anyway when it cannot (the fallback is used). */
export function loadSignatureFont(font: SignatureFont): Promise<void> {
  const spec = FONTS[font];
  if (!spec.family || !spec.files || typeof FontFace === "undefined" || typeof document === "undefined") return Promise.resolve();
  let p = loaded.get(font);
  if (!p) {
    const faces = [
      new FontFace(spec.family, `url(${BASE_PATH}/fonts/signature/${spec.files}-latin.woff2) format("woff2")`, { unicodeRange: LATIN }),
      new FontFace(spec.family, `url(${BASE_PATH}/fonts/signature/${spec.files}-latin-ext.woff2) format("woff2")`, { unicodeRange: LATIN_EXT }),
    ];
    p = Promise.all(
      faces.map((f) =>
        f.load().then(
          () => void document.fonts.add(f),
          () => undefined,
        ),
      ),
    ).then(() => undefined);
    loaded.set(font, p);
  }
  return p;
}

/** The part of a canvas with ink on it (alpha above a trace), with `pad` pixels around; null when blank. */
export function inkBounds(canvas: HTMLCanvasElement, pad: number): { x: number; y: number; width: number; height: number } | null {
  const ctx = canvas.getContext("2d");
  if (!ctx || canvas.width === 0 || canvas.height === 0) return null;
  const { data, width, height } = ctx.getImageData(0, 0, canvas.width, canvas.height);
  let x0 = width;
  let y0 = height;
  let x1 = -1;
  let y1 = -1;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (data[(y * width + x) * 4 + 3] > 8) {
        if (x < x0) x0 = x;
        if (x > x1) x1 = x;
        if (y < y0) y0 = y;
        if (y > y1) y1 = y;
      }
    }
  }
  if (x1 < 0) return null;
  const x = Math.max(0, x0 - pad);
  const y = Math.max(0, y0 - pad);
  return { x, y, width: Math.min(width, x1 + pad + 1) - x, height: Math.min(height, y1 + pad + 1) - y };
}

/** The canvas cut to its ink, as a PNG and its size; null when nothing is drawn. */
export async function inkToPng(canvas: HTMLCanvasElement, maxSide = 1600): Promise<{ png: Blob; width: number; height: number } | null> {
  const b = inkBounds(canvas, Math.round(Math.max(canvas.width, canvas.height) * 0.01) + 2);
  if (!b) return null;
  const scale = Math.min(1, maxSide / Math.max(b.width, b.height));
  const out = document.createElement("canvas");
  out.width = Math.max(1, Math.round(b.width * scale));
  out.height = Math.max(1, Math.round(b.height * scale));
  const ctx = out.getContext("2d");
  if (!ctx) return null;
  ctx.drawImage(canvas, b.x, b.y, b.width, b.height, 0, 0, out.width, out.height);
  const png = await new Promise<Blob | null>((resolve) => out.toBlob(resolve, "image/png"));
  return png ? { png, width: out.width, height: out.height } : null;
}

/** A typed signature (a name in a handwriting font) as a PNG; null for an empty name. */
export async function typedSignaturePng(text: string, font: SignatureFont, color: string): Promise<{ png: Blob; width: number; height: number } | null> {
  const name = text.trim();
  if (!name) return null;
  await loadSignatureFont(font);
  const size = Math.round(120 * FONTS[font].scale);
  const css = `${size}px ${fontFamily(font)}`;
  const probe = document.createElement("canvas").getContext("2d");
  if (!probe) return null;
  probe.font = css;
  const width = Math.ceil(probe.measureText(name).width + size);
  const canvas = document.createElement("canvas");
  // Room for flourishes above and below the line; cut to the ink after.
  canvas.width = Math.min(8000, width);
  canvas.height = Math.round(size * 1.9);
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  ctx.font = css;
  ctx.fillStyle = color;
  ctx.textBaseline = "alphabetic";
  ctx.fillText(name, size / 2, Math.round(size * 1.25));
  return inkToPng(canvas);
}

/** Initials of a name ("Alice Example" → "AE"), at most three letters. */
export function initialsOf(name: string): string {
  return name
    .trim()
    .split(/[\s-]+/)
    .filter(Boolean)
    .map((w) => [...w][0]?.toLocaleUpperCase() ?? "")
    .join("")
    .slice(0, 3);
}
