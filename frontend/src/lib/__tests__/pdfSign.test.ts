import { describe, expect, it } from "vitest";
import { PDFArray, PDFDict, PDFDocument, PDFName, PDFRawStream, PDFRef, PDFStream, decodePDFRawStream, degrees } from "@cantoo/pdf-lib";
import {
  PdfSignError,
  hasDigitalSignature,
  openForStamping,
  shownBox,
  shownToPage,
  signedFileName,
  stampPdf,
  type PageGeometry,
} from "../pdfSign";

/** A 2×1 PNG. */
const PNG = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAD0lEQVR4nGNgAAIBBYP/AAIIAWBVg+MrAAAAAElFTkSuQmCC"), (c) => c.charCodeAt(0));

/**
 * Three pages: A4 upright; 600×800 turned a quarter (Rotate 90) with a crop
 * box at 50,100 of 500×600; and 400×300 turned three quarters.
 */
async function threePages(): Promise<Uint8Array> {
  const doc = await PDFDocument.create();
  doc.addPage([595, 842]);
  const p2 = doc.addPage([600, 800]);
  p2.setRotation(degrees(90));
  p2.setCropBox(50, 100, 500, 600);
  const p3 = doc.addPage([400, 300]);
  p3.setRotation(degrees(270));
  return doc.save();
}

type Matrix = [number, number, number, number, number, number];

/** The page's content as text, every content stream decoded. */
function contentOf(doc: PDFDocument, index: number): string {
  const page = doc.getPage(index);
  const contents = page.node.get(PDFName.of("Contents"));
  const refs = contents instanceof PDFArray ? contents.asArray() : contents ? [contents] : [];
  return refs
    .map((r) => {
      const s = r instanceof PDFRef ? doc.context.lookup(r) : r;
      if (s instanceof PDFRawStream) return new TextDecoder("latin1").decode(decodePDFRawStream(s).decode());
      if (s instanceof PDFStream) return new TextDecoder("latin1").decode(s.getContents());
      return "";
    })
    .join("\n");
}

/** The images the page's resources name. */
function imagesOn(doc: PDFDocument, index: number): string[] {
  const res = doc.getPage(index).node.Resources();
  const xobjects = res?.lookupMaybe(PDFName.of("XObject"), PDFDict);
  if (!xobjects) return [];
  return xobjects
    .keys()
    .filter((k) => {
      const o = xobjects.lookup(k);
      return (o instanceof PDFStream || o instanceof PDFRawStream) && o.dict.get(PDFName.of("Subtype"))?.toString() === "/Image";
    })
    .map((k) => k.toString());
}

/** Where the content draws its image: the unit square through the `cm`s before `Do`, as a box. */
function imageBox(content: string): { x0: number; y0: number; x1: number; y1: number } {
  const m = /q\s+((?:[-\d.]+ [-\d.]+ [-\d.]+ [-\d.]+ [-\d.]+ [-\d.]+ cm\s+)+)\/\S+ Do/.exec(content);
  expect(m, content).not.toBeNull();
  const cms: Matrix[] = [...m![1].matchAll(/([-\d.]+) ([-\d.]+) ([-\d.]+) ([-\d.]+) ([-\d.]+) ([-\d.]+) cm/g)].map((c) => c.slice(1, 7).map(Number) as Matrix);
  // The last cm is the innermost: a point goes through it first.
  const through = (x: number, y: number) =>
    cms.reduceRight(([px, py], [a, b, c, d, e, f]) => [a * px + c * py + e, b * px + d * py + f], [x, y]);
  const corners = [through(0, 0), through(1, 0), through(0, 1), through(1, 1)];
  const xs = corners.map((c) => c[0]);
  const ys = corners.map((c) => c[1]);
  return { x0: Math.min(...xs), y0: Math.min(...ys), x1: Math.max(...xs), y1: Math.max(...ys) };
}

describe("shown page to the page's own coordinates", () => {
  const view = { x: 50, y: 100, width: 500, height: 600 };
  it.each([
    [0, { x: 50, y: 700 }, { x: 550, y: 100 }],
    [90, { x: 50, y: 100 }, { x: 550, y: 700 }],
    [180, { x: 550, y: 100 }, { x: 50, y: 700 }],
    [270, { x: 550, y: 700 }, { x: 50, y: 100 }],
  ])("rotation %i: the shown top left and bottom right corners", (rotation, topLeft, bottomRight) => {
    const g: PageGeometry = { view, rotation };
    const turned = rotation % 180 !== 0;
    const [w, h] = turned ? [600, 500] : [500, 600];
    expect(shownToPage(g, 0, 0)).toEqual(topLeft);
    expect(shownToPage(g, w, h)).toEqual(bottomRight);
  });

  it("a placement's box follows the shown page's width and the stamp's shape", () => {
    expect(shownBox({ view, rotation: 90 }, { x: 0.5, y: 0.2, w: 0.25, aspect: 3 })).toEqual({ u: 300, v: 100, width: 150, height: 50 });
  });
});

describe("stampPdf", () => {
  it("puts the picture on the page it was placed on, where it was placed, as an incremental update", async () => {
    const original = await threePages();
    const opened = await openForStamping(original);
    expect(opened).toMatchObject({ incremental: true, pageCount: 3 });
    const out = await stampPdf(opened, [
      // Page 2 as shown is 600 wide and 500 high: a box at 300,100 of 150×50.
      { page: 2, x: 0.5, y: 0.2, w: 0.25, aspect: 3, stamp: { kind: "image", png: PNG } },
      { page: 3, x: 0.1, y: 0.1, w: 0.3, aspect: 5, stamp: { kind: "text", text: "2026-12-25" } },
      { page: 9, x: 0.1, y: 0.1, w: 0.3, aspect: 5, stamp: { kind: "image", png: PNG } },
    ]);

    // The original bytes are kept, the stamps appended.
    expect(out.length).toBeGreaterThan(original.length);
    expect(out.subarray(0, original.length)).toEqual(original);

    const doc = await PDFDocument.load(out);
    expect(doc.getPageCount()).toBe(3);
    expect(imagesOn(doc, 0)).toEqual([]);
    expect(imagesOn(doc, 1)).toHaveLength(1);
    expect(imagesOn(doc, 2)).toEqual([]);

    // Rotate 90 with the crop box at 50,100: shown x 300..450 is the page's
    // y 400..550, shown y 100..150 its x 150..200.
    const box = imageBox(contentOf(doc, 1));
    expect(box.x0).toBeCloseTo(150, 3);
    expect(box.x1).toBeCloseTo(200, 3);
    expect(box.y0).toBeCloseTo(400, 3);
    expect(box.y1).toBeCloseTo(550, 3);

    expect(contentOf(doc, 2)).toMatch(/\(2026-12-25\) Tj|<[0-9A-F]+> Tj/);
    expect(contentOf(doc, 0)).not.toMatch(/Do|Tj/);
  });

  it("notices a digital signature the PDF already has", async () => {
    const doc = await PDFDocument.create();
    doc.addPage([200, 200]);
    const signed = new Uint8Array([...(await doc.save()), ...new TextEncoder().encode("\n% /ByteRange [0 1 2 3]\n")]);
    expect(hasDigitalSignature(signed)).toBe(true);
    expect(hasDigitalSignature(await threePages())).toBe(false);
  });

  it("refuses a PDF that is not one", async () => {
    await expect(openForStamping(new TextEncoder().encode("hello"))).rejects.toEqual(new PdfSignError("unreadable"));
  });
});

describe("encrypted PDFs", () => {
  async function encrypted(userPassword: string): Promise<Uint8Array> {
    const doc = await PDFDocument.create();
    doc.addPage([200, 200]);
    doc.encrypt({ userPassword, ownerPassword: "owner-secret", permissions: { modifying: false } });
    return doc.save();
  }

  it("one with an open password cannot be signed", async () => {
    await expect(openForStamping(await encrypted("open-me"))).rejects.toEqual(new PdfSignError("password"));
  });

  it("one that only locks its permissions is signed and written anew", async () => {
    const opened = await openForStamping(await encrypted(""));
    expect(opened.incremental).toBe(false);
    const out = await stampPdf(opened, [{ page: 1, x: 0.1, y: 0.1, w: 0.5, aspect: 2, stamp: { kind: "image", png: PNG } }]);
    // Opens without a password now.
    const doc = await PDFDocument.load(out);
    expect(doc.isEncrypted).toBe(false);
    expect(imagesOn(doc, 0)).toHaveLength(1);
  });
});

it("signedFileName", () => {
  const named = (name: string) => `${name} (signed)`;
  expect(signedFileName("Contract.pdf", named)).toBe("Contract (signed).pdf");
  expect(signedFileName("Offer.PDF", named)).toBe("Offer (signed).pdf");
  expect(signedFileName("scan", named)).toBe("scan (signed).pdf");
});
