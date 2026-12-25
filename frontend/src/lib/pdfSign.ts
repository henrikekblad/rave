/*
 * Signing a PDF (#265): pictures of a signature or initials and the date
 * stamped onto its pages, in the browser, with pdf-lib (@cantoo/pdf-lib,
 * MIT). A visual signature, not a cryptographic one: the server only ever
 * gets the finished file.
 *
 * Places are kept as the page is shown (pdf.js: the page's view box with its
 * rotation applied, top left 0,0, as fractions of its width and height), and
 * turned into the page's own coordinates here, so a stamp lands where it was
 * put on a turned page too.
 *
 * The file is saved as an incremental update when it can be: the original
 * bytes stay as they were and the stamps are appended, so a digital
 * signature the PDF already has still verifies for the part it signed. A PDF
 * encrypted without an open password (only its permissions locked) is
 * written anew, unencrypted.
 */

import type { PDFDocument as PDFDocumentType, PDFFont, PDFImage, PDFPage } from "@cantoo/pdf-lib";

type PdfLib = typeof import("@cantoo/pdf-lib");

let pdfLibPromise: Promise<PdfLib> | null = null;

/** pdf-lib, fetched once when first needed (its chunk is large). */
export function loadPdfLib(): Promise<PdfLib> {
  pdfLibPromise ??= import("@cantoo/pdf-lib").catch((e) => {
    pdfLibPromise = null;
    throw e;
  });
  return pdfLibPromise;
}

/** Why a PDF cannot be signed here. */
export class PdfSignError extends Error {
  constructor(public readonly reason: "password" | "unreadable") {
    super(reason);
    this.name = "PdfSignError";
  }
}

/** What is stamped: a PNG (a signature, initials) or a line of text (the date). */
export type Stamp = { kind: "image"; png: Uint8Array } | { kind: "text"; text: string };

/** A stamp on a page, as shown: fractions of the shown page, top left 0,0. */
export interface Placement {
  /** 1-based. */
  page: number;
  /** Left and top edge. */
  x: number;
  y: number;
  /** Width, as a fraction of the page's width. */
  w: number;
  /** Width / height of the stamp (its height follows). */
  aspect: number;
  stamp: Stamp;
}

/** A text stamp's box in ems of its font size: this high, the baseline this far down. */
export const TEXT_BOX_EM = 1.15;
export const TEXT_BASELINE_EM = 0.93;
/** The colour text is stamped in (a dark blue, as ink). */
export const TEXT_RGB: [number, number, number] = [0.08, 0.16, 0.42];

/** A box in a page's own coordinates (PDF points). */
export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** A page as pdf.js shows it: its view box (crop box within the media box) and rotation (0, 90, 180, 270). */
export interface PageGeometry {
  view: Box;
  rotation: number;
}

function normalRotation(angle: number): number {
  return ((Math.round(angle / 90) * 90) % 360 + 360) % 360;
}

function intersect(a: Box, b: Box): Box {
  const x = Math.max(a.x, b.x);
  const y = Math.max(a.y, b.y);
  const right = Math.min(a.x + a.width, b.x + b.width);
  const top = Math.min(a.y + a.height, b.y + b.height);
  // No overlap (a broken crop box): the media box, as pdf.js does.
  if (right <= x || top <= y) return b;
  return { x, y, width: right - x, height: top - y };
}

/** The page as shown: pdf.js' view box is the crop box clipped to the media box. */
export function pageGeometry(page: PDFPage): PageGeometry {
  return { view: intersect(page.getCropBox(), page.getMediaBox()), rotation: normalRotation(page.getRotation().angle) };
}

/** The shown page's size in points (width and height swap on a quarter turn). */
export function shownSize(g: PageGeometry): { width: number; height: number } {
  const turned = g.rotation === 90 || g.rotation === 270;
  return turned ? { width: g.view.height, height: g.view.width } : { width: g.view.width, height: g.view.height };
}

/**
 * A point on the shown page (points from its top left, y down) in the
 * page's own coordinates (y up), for each rotation pdf.js applies.
 */
export function shownToPage(g: PageGeometry, u: number, v: number): { x: number; y: number } {
  const { x, y, width: w, height: h } = g.view;
  switch (g.rotation) {
    case 90:
      return { x: x + v, y: y + u };
    case 180:
      return { x: x + w - u, y: y + v };
    case 270:
      return { x: x + w - v, y: y + h - u };
    default:
      return { x: x + u, y: y + h - v };
  }
}

/** A placement's box on the shown page, in points. */
export function shownBox(g: PageGeometry, p: Pick<Placement, "x" | "y" | "w" | "aspect">): { u: number; v: number; width: number; height: number } {
  const size = shownSize(g);
  const width = p.w * size.width;
  return { u: p.x * size.width, v: p.y * size.height, width, height: width / p.aspect };
}

/** Whether the PDF already carries a digital signature (a signature dictionary's /ByteRange). */
export function hasDigitalSignature(bytes: Uint8Array): boolean {
  const needle = [0x2f, 0x42, 0x79, 0x74, 0x65, 0x52, 0x61, 0x6e, 0x67, 0x65]; // "/ByteRange"
  outer: for (let i = bytes.indexOf(needle[0]); i !== -1 && i <= bytes.length - needle.length; i = bytes.indexOf(needle[0], i + 1)) {
    for (let j = 1; j < needle.length; j++) if (bytes[i + j] !== needle[j]) continue outer;
    return true;
  }
  return false;
}

/** An opened PDF to stamp, and whether it is saved as an incremental update. */
export interface OpenedPdf {
  doc: PDFDocumentType;
  incremental: boolean;
  pageCount: number;
}

/**
 * The PDF opened for stamping: for an incremental update when it is not
 * encrypted, else decrypted with the empty password (a PDF that only locks
 * its permissions). Throws PdfSignError("password") for one that needs a
 * password to open, PdfSignError("unreadable") for one pdf-lib cannot read.
 */
export async function openForStamping(bytes: Uint8Array): Promise<OpenedPdf> {
  const { PDFDocument, EncryptedPDFError, PDFRef } = await loadPdfLib();
  // pdf-lib keeps the bytes for the incremental save: its own copy.
  const copy = bytes.slice();
  try {
    const doc = await PDFDocument.load(copy, { forIncrementalUpdate: true, updateMetadata: false });
    return { doc, incremental: true, pageCount: doc.getPageCount() };
  } catch (e) {
    if (!(e instanceof EncryptedPDFError)) throw new PdfSignError("unreadable");
  }
  let doc: PDFDocumentType;
  try {
    doc = await PDFDocument.load(bytes.slice(), { password: "", updateMetadata: false });
  } catch {
    throw new PdfSignError("password");
  }
  // Decrypted, pdf-lib drops the trailer's /Encrypt but keeps its dictionary,
  // which makes the saved file read as encrypted again: it goes too.
  const encrypt = (await PDFDocument.load(bytes.slice(), { ignoreEncryption: true, updateMetadata: false })).context.trailerInfo.Encrypt;
  if (encrypt instanceof PDFRef) doc.context.delete(encrypt);
  return { doc, incremental: false, pageCount: doc.getPageCount() };
}

/** The width of `text` in Helvetica at size 1 (a text stamp's box is this wide per em). */
export async function textWidthEm(text: string): Promise<number> {
  const { PDFDocument, StandardFonts } = await loadPdfLib();
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  return font.widthOfTextAtSize(winAnsi(font, text), 1);
}

/** `text` with what Helvetica (WinAnsi) cannot write left out. */
function winAnsi(font: PDFFont, text: string): string {
  const ok = new Set(font.getCharacterSet());
  return [...text].filter((c) => ok.has(c.codePointAt(0)!)).join("");
}

/** Stamps the placements onto the opened PDF and returns its bytes. */
export async function stampPdf(opened: OpenedPdf, placements: Placement[]): Promise<Uint8Array> {
  const { StandardFonts, degrees, rgb } = await loadPdfLib();
  const { doc } = opened;
  const images = new Map<Uint8Array, PDFImage>();
  let font: PDFFont | null = null;
  for (const p of placements) {
    if (p.page < 1 || p.page > opened.pageCount) continue;
    const page = doc.getPage(p.page - 1);
    const g = pageGeometry(page);
    const box = shownBox(g, p);
    const rotate = degrees(g.rotation);
    if (p.stamp.kind === "image") {
      let image = images.get(p.stamp.png);
      if (!image) {
        image = await doc.embedPng(p.stamp.png);
        images.set(p.stamp.png, image);
      }
      // drawImage turns around its bottom left corner: the shown box's bottom left.
      const at = shownToPage(g, box.u, box.v + box.height);
      page.drawImage(image, { x: at.x, y: at.y, width: box.width, height: box.height, rotate });
    } else {
      font ??= await doc.embedFont(StandardFonts.Helvetica);
      const text = winAnsi(font, p.stamp.text);
      const perEm = font.widthOfTextAtSize(text, 1);
      if (!text || perEm <= 0) continue;
      const size = box.width / perEm;
      const at = shownToPage(g, box.u, box.v + TEXT_BASELINE_EM * size);
      page.drawText(text, { x: at.x, y: at.y, size, font, color: rgb(...TEXT_RGB), rotate });
    }
  }
  // Forms keep the look they have (pdf-lib would redraw every field otherwise).
  return opened.incremental ? doc.save({ updateFieldAppearances: false }) : doc.save({ updateFieldAppearances: false, useObjectStreams: false });
}

/** "Contract.pdf" → "Contract (signed).pdf" with the translated `named` ("{name} (signed)"). */
export function signedFileName(filename: string, named: (name: string) => string): string {
  const dot = filename.toLowerCase().endsWith(".pdf") ? filename.length - 4 : filename.length;
  return `${named(filename.slice(0, dot) || "document")}.pdf`;
}
