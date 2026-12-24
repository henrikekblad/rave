//! Searchable PDFs (Files: Settings → Files, *Make scans searchable*): a scan
//! or a photo of a document as a PDF that shows the picture as it is and
//! has the text Tesseract read on top of it, invisible, where each word is,
//! so the text can be searched, selected and copied in any PDF reader. A
//! PDF of scanned pages without a text layer gets the same layer added to
//! its pages, and is otherwise left as it was.
//!
//! The text is drawn in text rendering mode 3 (invisible) with Tesseract's
//! glyphless font (`glyphless.ttf`, from Tesseract's `tessdata/pdf.ttf`,
//! Apache-2.0): every character is one CID, its UTF-16 code unit, mapped
//! back to Unicode by a ToUnicode CMap, each glyph half as wide as it is
//! high; a word's horizontal scaling (`Tz`) makes it as wide as on the page.
//! This is the layout of Tesseract's own PDF renderer, built here from the
//! hOCR so that the picture can be the original JPEG's bytes.
//!
//! Pictures: a JPEG goes in as it is (DCTDecode, no new compression; its
//! EXIF orientation as the matrix it is drawn with), HEIC and JPEG 2000 as
//! the worker's JPEG of them, other pictures as a JPEG (quality
//! [`JPEG_QUALITY`]) or, black and white, as 1-bit Flate. The page is the
//! picture at [`PAGE_INCHES`] on its long side (a phone photo or a scan has
//! no reliable resolution).
//!
//! Plain PDF 1.7, not PDF/A: PDF/A-2b would need XMP metadata, an output
//! intent with an ICC profile and a validator in the tests (veraPDF).
//!
//! Everything here is plain Rust on data from the OCR worker process
//! (`super::worker`), tested without the `ocr` feature.

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

use super::gray::Gray;

/// Tesseract's glyphless font (`tessdata/pdf.ttf`, Apache-2.0).
const GLYPHLESS_TTF: &[u8] = include_bytes!("glyphless.ttf");
/// The font's glyph width, thousandths of the font size (`/DW`).
const GLYPH_WIDTH: f64 = 500.0;
/// The long side of a page made from a picture, inches (A4's).
pub const PAGE_INCHES: f64 = 11.69;
/// JPEG quality of a picture that is not a JPEG already.
pub const JPEG_QUALITY: u8 = 80;
/// The resource name of the text layer's font.
const FONT_NAME: &str = "RaveOcrText";

/// A line of text Tesseract found, in the pixels of the image it read (y
/// down): its words, and the font size that spans its letters.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub size: f64,
    pub words: Vec<Word>,
}

/// A word: its text, its left and right edge and its baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub x0: f64,
    pub x1: f64,
    pub baseline: f64,
}

/// The lines of Tesseract's hOCR (`ocr_line` and the other line classes,
/// each with its `ocrx_word`s). Words without text or a box are left out.
#[cfg_attr(not(feature = "ocr"), allow(dead_code))]
pub fn parse_hocr(hocr: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    // The current line: its box, baseline (slope, offset from the box's
    // bottom left) and size.
    let mut line: Option<([f64; 4], f64, f64)> = None;
    let mut rest = hocr;
    while let Some(i) = rest.find("<span") {
        rest = &rest[i..];
        let Some(end) = rest.find('>') else { break };
        let (tag, after) = (&rest[..end], &rest[end + 1..]);
        let class = attr(tag, "class").unwrap_or("");
        let title = attr(tag, "title").unwrap_or("");
        match class {
            "ocr_line" | "ocr_caption" | "ocr_textfloat" | "ocr_header" => {
                let bbox = title_numbers(title, "bbox");
                line = (bbox.len() == 4).then(|| {
                    let b = [bbox[0], bbox[1], bbox[2], bbox[3]];
                    let base = title_numbers(title, "baseline");
                    let (slope, offset) = if base.len() == 2 { (base[0], base[1]) } else { (0.0, 0.0) };
                    let size = title_numbers(title, "x_size").first().copied().filter(|s| *s > 0.0).unwrap_or(b[3] - b[1]);
                    (b, slope, offset, size)
                })
                .map(|(b, slope, offset, size)| {
                    lines.push(Line { size, words: Vec::new() });
                    (b, slope, offset)
                });
                rest = after;
            }
            "ocrx_word" => {
                let close = after.find("</span>").unwrap_or(after.len());
                let text = unescape(&strip_tags(&after[..close]));
                let bbox = title_numbers(title, "bbox");
                if let (Some((lb, slope, offset)), true, false) = (line, bbox.len() == 4, text.trim().is_empty())
                    && let Some(l) = lines.last_mut()
                {
                    let baseline = lb[3] + offset + slope * (bbox[0] - lb[0]);
                    // A baseline outside the word's box is not believed.
                    let baseline = if (bbox[1]..=bbox[3] + (bbox[3] - bbox[1])).contains(&baseline) { baseline } else { bbox[3] };
                    l.words.push(Word { text: text.trim().to_string(), x0: bbox[0], x1: bbox[2], baseline });
                }
                rest = &after[close..];
            }
            _ => rest = after,
        }
    }
    lines.retain(|l| !l.words.is_empty());
    lines
}

/// An attribute of an HTML tag, in single or double quotes.
#[cfg_attr(not(feature = "ocr"), allow(dead_code))]
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        let after = &tag[at + name.len()..];
        let before_ok = at == 0 || tag.as_bytes()[at - 1].is_ascii_whitespace();
        if before_ok && let Some(value) = after.strip_prefix('=') {
            let quote = value.chars().next()?;
            if quote == '\'' || quote == '"' {
                let value = &value[1..];
                return value.find(quote).map(|end| &value[..end]);
            }
        }
        from = at + name.len();
    }
    None
}

/// The numbers after `key` in an hOCR title (`bbox 1 2 3 4; x_wconf 95`).
#[cfg_attr(not(feature = "ocr"), allow(dead_code))]
fn title_numbers(title: &str, key: &str) -> Vec<f64> {
    title
        .split(';')
        .map(str::trim)
        .find_map(|part| part.strip_prefix(key).filter(|r| r.starts_with(' ')).map(|r| r.split_whitespace().filter_map(|n| n.parse::<f64>().ok()).filter(|n| n.is_finite()).collect()))
        .unwrap_or_default()
}

#[cfg_attr(not(feature = "ocr"), allow(dead_code))]
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// hOCR's escapes (Tesseract's `HOcrEscape`) and numeric references.
#[cfg_attr(not(feature = "ocr"), allow(dead_code))]
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let c = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A number for a content stream: at most three decimals, no exponent.
fn num(x: f64) -> String {
    let x = if x.is_finite() { (x * 1000.0).round() / 1000.0 } else { 0.0 };
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { "0".to_string() } else { s.to_string() }
}

fn nums(m: &[f64; 6]) -> String {
    m.iter().map(|x| num(*x)).collect::<Vec<_>>().join(" ")
}

/// The invisible text of `lines` as content-stream operators, in a space
/// whose units are the pixels of the image read and whose y goes up from
/// its bottom (`height` pixels high).
pub fn text_operators(lines: &[Line], height: f64) -> String {
    let mut out = String::from("BT\n3 Tr\n");
    let mut size = f64::NAN;
    for line in lines {
        let n_words = line.words.len();
        let line_size = line.size.max(1.0);
        if line_size != size {
            size = line_size;
            out.push_str(&format!("/{FONT_NAME} {} Tf\n", num(size)));
        }
        for (i, w) in line.words.iter().enumerate() {
            let units: Vec<u16> = w.text.encode_utf16().collect();
            let width = w.x1 - w.x0;
            if units.is_empty() || width <= 0.0 {
                continue;
            }
            let stretch = 100.0 * width / (size * GLYPH_WIDTH / 1000.0 * units.len() as f64);
            let mut hex: String = units.iter().map(|u| format!("{u:04X}")).collect();
            if i + 1 < n_words {
                hex.push_str("0020");
            }
            out.push_str(&format!("{} Tz 1 0 0 1 {} {} Tm <{hex}> Tj\n", num(stretch.clamp(1.0, 10_000.0)), num(w.x0), num(height - w.baseline)));
        }
    }
    out.push_str("ET\n");
    out
}

/// What the image Tesseract read was, against the image as stored: turned
/// clockwise by `quarter_turns` × 90° to stand upright (`up_w` × `up_h`),
/// scaled down to `ocr_w` × `ocr_h` and turned by `deskew` radians (the
/// clean-up's deskew, clockwise, about its centre; 0 when not deskewed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub quarter_turns: u32,
    pub up_w: f64,
    pub up_h: f64,
    pub ocr_w: f64,
    pub ocr_h: f64,
    pub deskew: f64,
}

/// The affine map that `f` is (from three points).
fn affine(f: impl Fn(f64, f64) -> (f64, f64)) -> [f64; 6] {
    let (e, g) = f(0.0, 0.0);
    let (a, b) = f(1.0, 0.0);
    let (c, d) = f(0.0, 1.0);
    [a - e, b - g, c - e, d - g, e, g]
}

/// The matrix from the read image's space (pixels, y up from its bottom)
/// to the page's user space, for an image `raw_w` × `raw_h` pixels drawn
/// with `ctm` (its unit square onto the page).
pub fn text_matrix(ctm: &[f64; 6], raw_w: f64, raw_h: f64, g: &Geometry) -> [f64; 6] {
    let g = *g;
    let [a, b, c, d, e, f] = *ctm;
    affine(move |s, t| {
        // The read image, y down.
        let (x, y) = (s, g.ocr_h - t);
        // Before the deskew: turned back about the centre.
        let (cx, cy) = (g.ocr_w / 2.0, g.ocr_h / 2.0);
        let (cos, sin) = (g.deskew.cos(), g.deskew.sin());
        let (dx, dy) = (x - cx, y - cy);
        let (x, y) = (cx + dx * cos + dy * sin, cy - dx * sin + dy * cos);
        // The upright image at full size.
        let (x, y) = (x * g.up_w / g.ocr_w.max(1.0), y * g.up_h / g.ocr_h.max(1.0));
        // The image as stored (`Gray::rotated` undone).
        let (px, py) = match g.quarter_turns % 4 {
            1 => (y, raw_h - x),
            2 => (raw_w - x, raw_h - y),
            3 => (raw_w - y, x),
            _ => (x, y),
        };
        // Its unit square, then the page.
        let (u, v) = (px / raw_w.max(1.0), 1.0 - py / raw_h.max(1.0));
        (a * u + c * v + e, b * u + d * v + f)
    })
}

/// Clockwise quarter turns that make an image drawn with `ctm` on a page
/// shown turned by `rotate` (its /Rotate) stand as it is shown; `None` for
/// a mirrored or degenerate placement.
pub fn quarter_turns(ctm: &[f64; 6], rotate: i64) -> Option<u32> {
    let det = ctm[0] * ctm[3] - ctm[1] * ctm[2];
    if det <= 0.0 || !det.is_finite() {
        return None;
    }
    // Where the image's top points in user space, then on the shown page
    // (each /Rotate step turns the page clockwise).
    let (mut x, mut y) = (ctm[2], ctm[3]);
    for _ in 0..(rotate.rem_euclid(360) / 90) {
        (x, y) = (y, -x);
    }
    Some(if y.abs() >= x.abs() {
        if y > 0.0 { 0 } else { 2 }
    } else if x > 0.0 {
        1
    } else {
        3
    })
}

/// A page's picture as an image XObject.
#[derive(Debug, Clone)]
pub struct PagePicture {
    pub stream: Stream,
    /// Pixels as stored.
    pub width: u32,
    pub height: u32,
    /// Clockwise quarter turns from as stored to upright (an EXIF orientation).
    pub quarter_turns: u32,
}

impl PagePicture {
    /// A JPEG as it is: `components` 1 (grey) or 3 (colour).
    pub fn jpeg(data: Vec<u8>, width: u32, height: u32, components: u8, quarter_turns: u32) -> Self {
        let space = if components == 1 { "DeviceGray" } else { "DeviceRGB" };
        let mut stream = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => width as i64, "Height" => height as i64,
                "ColorSpace" => space, "BitsPerComponent" => 8, "Filter" => "DCTDecode" },
            data,
        );
        stream.allows_compression = false;
        Self { stream, width, height, quarter_turns }
    }

    /// A black and white page as 1-bit samples, Flate-compressed.
    pub fn bilevel(g: &Gray) -> Self {
        let stride = (g.width as usize).div_ceil(8);
        let mut bits = vec![0u8; stride * g.height as usize];
        for y in 0..g.height as usize {
            for x in 0..g.width as usize {
                if g.data[y * g.width as usize + x] >= 128 {
                    bits[y * stride + x / 8] |= 0x80 >> (x % 8);
                }
            }
        }
        let mut stream = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => g.width as i64, "Height" => g.height as i64,
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 1 },
            bits,
        );
        let _ = stream.compress();
        Self { stream, width: g.width, height: g.height, quarter_turns: 0 }
    }

    /// The picture's size upright, pixels.
    fn upright(&self) -> (u32, u32) {
        if self.quarter_turns % 2 == 1 { (self.height, self.width) } else { (self.width, self.height) }
    }
}

/// Whether a grey page is black and white only (a fax, a bi-level scan).
pub fn is_bilevel(g: &Gray) -> bool {
    g.data.iter().all(|&p| p == 0 || p == 255)
}

/// A page made from a picture, with the text read from it (`None`: none).
pub struct PictureTextPage {
    pub picture: PagePicture,
    pub text: Option<(Vec<Line>, Geometry)>,
}

/// The matrix that draws a picture (as stored, `quarter_turns` from
/// upright) onto a page `w` × `h` points (upright).
fn picture_matrix(quarter_turns: u32, w: f64, h: f64) -> [f64; 6] {
    match quarter_turns % 4 {
        1 => [0.0, -h, w, 0.0, 0.0, h],
        2 => [-w, 0.0, 0.0, -h, w, h],
        3 => [0.0, h, -w, 0.0, w, 0.0],
        _ => [w, 0.0, 0.0, h, 0.0, 0.0],
    }
}

/// The glyphless font's objects in `doc`; returns the Type0 font.
fn add_font(doc: &mut Document) -> ObjectId {
    let mut cid_to_gid = Stream::new(Dictionary::new(), (0..=u16::MAX).flat_map(|_| [0u8, 1u8]).collect());
    let _ = cid_to_gid.compress();
    let cid_to_gid = doc.add_object(cid_to_gid);
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo\n<< /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    // Each code maps to itself; a range may only step its last byte, and a
    // block holds at most 100 ranges.
    for first in (0..256).step_by(100) {
        let end = (first + 100).min(256);
        cmap.push_str(&format!("{} beginbfrange\n", end - first));
        for high in first..end {
            cmap.push_str(&format!("<{high:02X}00> <{high:02X}FF> <{high:02X}00>\n"));
        }
        cmap.push_str("endbfrange\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let mut to_unicode = Stream::new(Dictionary::new(), cmap.into_bytes());
    let _ = to_unicode.compress();
    let to_unicode = doc.add_object(to_unicode);
    let mut file = Stream::new(dictionary! { "Length1" => GLYPHLESS_TTF.len() as i64 }, GLYPHLESS_TTF.to_vec());
    file.allows_compression = false;
    let file = doc.add_object(file);
    let descriptor = doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "GlyphLessFont", "Flags" => 5,
        "FontBBox" => vec![0.into(), 0.into(), (GLYPH_WIDTH as i64).into(), 1000.into()],
        "ItalicAngle" => 0, "Ascent" => 1000, "Descent" => -1, "CapHeight" => 1000, "StemV" => 80, "FontFile2" => file,
    });
    let cid_font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "GlyphLessFont",
        "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 },
        "FontDescriptor" => descriptor, "DW" => GLYPH_WIDTH as i64, "CIDToGIDMap" => cid_to_gid,
    });
    doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "GlyphLessFont", "Encoding" => "Identity-H",
        "DescendantFonts" => vec![Object::Reference(cid_font)], "ToUnicode" => to_unicode,
    })
}

fn content_stream(ops: String) -> Stream {
    let mut s = Stream::new(Dictionary::new(), ops.into_bytes());
    let _ = s.compress();
    s
}

/// `doc` written out.
fn save(doc: &mut Document) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| format!("writing the PDF: {e}"))?;
    Ok(out)
}

/// A PDF of `pages`, one picture each, with their text.
pub fn picture_pdf(pages: Vec<PictureTextPage>) -> Result<Vec<u8>, String> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = add_font(&mut doc);
    let mut kids = Vec::new();
    for page in pages {
        let (up_w, up_h) = page.picture.upright();
        let dpi = (f64::from(up_w.max(up_h)) / PAGE_INCHES).clamp(72.0, 1200.0);
        let (w, h) = (f64::from(up_w) * 72.0 / dpi, f64::from(up_h) * 72.0 / dpi);
        let placement = picture_matrix(page.picture.quarter_turns, w, h);
        let mut ops = format!("q {} cm /Im0 Do Q\n", nums(&placement));
        if let Some((lines, g)) = &page.text {
            let m = text_matrix(&placement, f64::from(page.picture.width), f64::from(page.picture.height), g);
            ops.push_str(&format!("q {} cm\n{}Q\n", nums(&m), text_operators(lines, g.ocr_h)));
        }
        let image = doc.add_object(page.picture.stream);
        let content = doc.add_object(content_stream(ops));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real((w * 1000.0).round() / 1000.0), Object::Real((h * 1000.0).round() / 1000.0)],
            "Contents" => content,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image }, "Font" => dictionary! { FONT_NAME => font } },
        });
        kids.push(Object::Reference(page_id));
    }
    if kids.is_empty() {
        return Err("no pages".into());
    }
    let count = kids.len() as i64;
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let info = doc.add_object(dictionary! { "Producer" => Object::string_literal("Rave (Tesseract OCR)") });
    doc.trailer.set("Info", info);
    save(&mut doc)
}

/// The text of one image on a page of a PDF: where the image is drawn, its
/// size as stored, and the lines read from it.
pub struct ImageText {
    pub placement: [f64; 6],
    pub raw_w: f64,
    pub raw_h: f64,
    pub geometry: Geometry,
    pub lines: Vec<Line>,
}

/// `doc` (a PDF of scanned pages) with `texts` added to its pages, each
/// page's own content untouched (wrapped in `q`/`Q`), written out.
pub fn add_text_layers(mut doc: Document, texts: Vec<(ObjectId, Vec<ImageText>)>) -> Result<Vec<u8>, String> {
    let font = add_font(&mut doc);
    for (page_id, images) in texts {
        let mut ops = String::new();
        for t in images.iter().filter(|t| !t.lines.is_empty()) {
            let m = text_matrix(&t.placement, t.raw_w, t.raw_h, &t.geometry);
            ops.push_str(&format!("q {} cm\n{}Q\n", nums(&m), text_operators(&t.lines, t.geometry.ocr_h)));
        }
        if ops.is_empty() {
            continue;
        }
        // The page's resources as they are (its own or inherited), its own
        // from now on, with the font added.
        let mut resources = match super::pdf::inherited(&doc, page_id, b"Resources") {
            Some(Object::Dictionary(d)) => d.clone(),
            _ => Dictionary::new(),
        };
        let mut fonts = match resources.get(b"Font").ok().map(|f| doc.dereference(f).map(|(_, o)| o.clone())) {
            Some(Ok(Object::Dictionary(d))) => d,
            _ => Dictionary::new(),
        };
        fonts.set(FONT_NAME, Object::Reference(font));
        resources.set("Font", Object::Dictionary(fonts));
        let before = doc.add_object(content_stream("q\n".into()));
        let after = doc.add_object(content_stream(format!("Q\n{ops}")));
        let page = doc.get_dictionary_mut(page_id).map_err(|e| format!("page: {e}"))?;
        let mut contents = vec![Object::Reference(before)];
        match page.get(b"Contents") {
            Ok(Object::Reference(r)) => contents.push(Object::Reference(*r)),
            Ok(Object::Array(a)) => contents.extend(a.iter().cloned()),
            _ => {}
        }
        contents.push(Object::Reference(after));
        page.set("Contents", Object::Array(contents));
        page.set("Resources", Object::Dictionary(resources));
    }
    save(&mut doc)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const HOCR: &str = r#"<div class='ocr_page' id='page_1' title='image ""; bbox 0 0 1000 800; ppageno 0'>
   <div class='ocr_carea' id='block_1_1' title="bbox 100 100 900 300">
    <p class='ocr_par' id='par_1_1' lang='swe' title="bbox 100 100 900 300">
     <span class='ocr_line' id='line_1_1' title="bbox 100 100 600 140; baseline 0.01 -8; x_size 40; x_descenders 8; x_ascenders 10">
      <span class='ocrx_word' id='word_1_1' title='bbox 100 100 300 140; x_wconf 95'>Kvitto</span>
      <span class='ocrx_word' id='word_1_2' title='bbox 320 104 600 136; x_wconf 93'><strong>Smörgås</strong> &amp;</span>
     </span>
     <span class='ocr_caption' id='line_1_2' title="bbox 100 200 400 230; x_size 30">
      <span class='ocrx_word' id='word_1_3' title='bbox 100 200 400 230; x_wconf 90' dir='ltr'>214,40&#39;&lt;</span>
      <span class='ocrx_word' id='word_1_4' title='bbox 410 200 420 230; x_wconf 10'> </span>
     </span>
    </p>
   </div>
  </div>"#;

    #[test]
    fn hocr_lines_and_words() {
        let lines = parse_hocr(HOCR);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].size, 40.0);
        let w: Vec<&str> = lines[0].words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(w, ["Kvitto", "Smörgås &"]);
        // Baseline: the box's bottom (140) and offset -8, sloping 0.01 per pixel.
        assert_eq!(lines[0].words[0].baseline, 132.0);
        assert!((lines[0].words[1].baseline - 134.2).abs() < 1e-9);
        assert_eq!((lines[0].words[1].x0, lines[0].words[1].x1), (320.0, 600.0));
        // No baseline: the box's bottom; blank words left out.
        assert_eq!(lines[1].words.len(), 1);
        assert_eq!(lines[1].words[0].text, "214,40'<");
        assert_eq!(lines[1].words[0].baseline, 230.0);
        assert_eq!(lines[1].size, 30.0);
        assert!(parse_hocr("").is_empty() && parse_hocr("<span class='ocrx_word' title='bbox 1 2 3 4'>x</span>").is_empty());
        assert_eq!(unescape("a &amp;amp; &#x41;&#66; &bogus; & end"), "a &amp; AB &bogus; & end");
    }

    #[test]
    fn numbers_and_text_operators() {
        assert_eq!((num(1.0), num(-0.0001), num(2.5), num(1.23456), num(f64::NAN)), ("1".into(), "0".into(), "2.5".into(), "1.235".into(), "0".into()));
        let lines = parse_hocr(HOCR);
        let ops = text_operators(&lines, 800.0);
        assert!(ops.starts_with("BT\n3 Tr\n/RaveOcrText 40 Tf\n"), "{ops}");
        // "Kvitto" (6 units, then a space): 200 px wide at size 40 is
        // 200 / (40 × 0.5 × 6) = 166.667 %; baseline 800 - 132.
        assert!(ops.contains("166.667 Tz 1 0 0 1 100 668 Tm <004B0076006900740074006F0020> Tj\n"), "{ops}");
        // The line's last word has no space after it; å, ö in UTF-16.
        assert!(ops.contains("<0053006D00F60072006700E5007300200026> Tj\n"), "{ops}");
        assert!(ops.contains("/RaveOcrText 30 Tf\n") && ops.ends_with("ET\n"));
    }

    /// The text layer as Rave's PDF reader (the Files search) finds it.
    pub fn pdf_text(pdf: &[u8]) -> String {
        crate::search::builtin::pdf_text(pdf, 1 << 20, std::time::Instant::now() + std::time::Duration::from_secs(30)).unwrap()
    }

    fn apply(m: &[f64; 6], x: f64, y: f64) -> (f64, f64) {
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn text_lands_where_the_image_shows_it() {
        // An upright scan 1000 × 800 px read at half size, on a page 500 × 400 pt.
        let g = Geometry { quarter_turns: 0, up_w: 1000.0, up_h: 800.0, ocr_w: 500.0, ocr_h: 400.0, deskew: 0.0 };
        let m = text_matrix(&[500.0, 0.0, 0.0, 400.0, 0.0, 0.0], 1000.0, 800.0, &g);
        // The read image's bottom left is the page's; its top right too.
        assert!(close(apply(&m, 0.0, 0.0), (0.0, 0.0)) && close(apply(&m, 500.0, 400.0), (500.0, 400.0)));
        // A photo stored sideways (EXIF: turn 90° clockwise to show), 800 ×
        // 1000 stored, upright 1000 × 800, drawn by its orientation matrix.
        let (w, h) = (500.0, 400.0);
        let place = picture_matrix(1, w, h);
        let g = Geometry { quarter_turns: 1, up_w: 1000.0, up_h: 800.0, ocr_w: 1000.0, ocr_h: 800.0, deskew: 0.0 };
        let m = text_matrix(&place, 800.0, 1000.0, &g);
        // The upright top left (0, 800 in y-up) is the page's top left.
        assert!(close(apply(&m, 0.0, 800.0), (0.0, h)), "{:?}", apply(&m, 0.0, 800.0));
        assert!(close(apply(&m, 1000.0, 0.0), (w, 0.0)));
        // The stored image's top left pixel shows at the top right.
        assert!(close(apply(&place, 0.0, 1.0), (w, h)));
        for turns in 0..4u32 {
            let place = picture_matrix(turns, w, h);
            assert_eq!(quarter_turns(&place, 0), Some(turns), "turns {turns}");
            let (sw, sh) = if turns % 2 == 1 { (800.0, 1000.0) } else { (1000.0, 800.0) };
            let g = Geometry { quarter_turns: turns, up_w: 1000.0, up_h: 800.0, ocr_w: 1000.0, ocr_h: 800.0, deskew: 0.0 };
            let m = text_matrix(&place, sw, sh, &g);
            assert!(close(apply(&m, 0.0, 0.0), (0.0, 0.0)) && close(apply(&m, 1000.0, 800.0), (w, h)), "turns {turns}");
            // Upright text: the read image's x runs along the page's.
            assert!(m[0] > 0.0 && m[1].abs() < 1e-9 && m[3] > 0.0, "turns {turns}: {m:?}");
        }
        // A page shown turned (/Rotate 90) with a plain placement: the image
        // is read turned the same way.
        assert_eq!(quarter_turns(&[595.0, 0.0, 0.0, 842.0, 0.0, 0.0], 90), Some(1));
        assert_eq!(quarter_turns(&[-595.0, 0.0, 0.0, 842.0, 595.0, 0.0], 0), None, "mirrored");
        // Deskewed by a small angle: the centre stays, the corners turn back.
        let g = Geometry { quarter_turns: 0, up_w: 1000.0, up_h: 800.0, ocr_w: 1000.0, ocr_h: 800.0, deskew: 0.05 };
        let m = text_matrix(&[1000.0, 0.0, 0.0, 800.0, 0.0, 0.0], 1000.0, 800.0, &g);
        assert!(close(apply(&m, 500.0, 400.0), (500.0, 400.0)));
        assert!(m[1].abs() > 0.04, "turned: {m:?}");
    }

    #[test]
    fn a_picture_pdf_has_the_picture_and_the_text() {
        let jpeg = crate::files::image_edit::tests::jpeg_with_orientation(1200, 900, 1);
        let lines = parse_hocr(HOCR);
        let g = Geometry { quarter_turns: 0, up_w: 1200.0, up_h: 900.0, ocr_w: 1000.0, ocr_h: 800.0, deskew: 0.0 };
        let pdf = picture_pdf(vec![
            PictureTextPage { picture: PagePicture::jpeg(jpeg.clone(), 1200, 900, 3, 0), text: Some((lines, g)) },
            PictureTextPage { picture: PagePicture::bilevel(&crate::ocr::decode::tests::bars(640, 480)), text: None },
        ])
        .unwrap();
        let doc = Document::load_mem(&pdf).unwrap();
        assert_eq!(doc.get_pages().len(), 2);
        // The JPEG's bytes as they were.
        assert!(pdf.windows(jpeg.len()).any(|w| w == jpeg.as_slice()));
        // The page is A4's long side.
        let first = doc.get_dictionary(*doc.get_pages().get(&1).unwrap()).unwrap();
        let mb = first.get(b"MediaBox").unwrap().as_array().unwrap();
        assert!((mb[2].as_float().unwrap() - 841.68).abs() < 0.01, "{mb:?}");
        // Rave's own PDF reader finds the words (no OCR needed).
        let text = pdf_text(&pdf);
        assert!(text.contains("Kvitto") && text.contains("Smörgås") && text.contains("214,40"), "{text}");
        // And the OCR walk no longer sees a scanned page on the first.
        let pages = crate::ocr::pdf::scanned_pages(&doc, 10);
        assert_eq!(pages.iter().map(|p| p.number).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_scanned_pdf_gets_its_text_on_top() {
        let img = crate::ocr::decode::tests::bars(640, 400);
        let stream = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 640, "Height" => 400, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
            img.data,
        );
        let original = crate::ocr::pdf::tests::pdf_with_images(vec![stream], None);
        let doc = crate::ocr::pdf::load(&original).unwrap();
        let pages = crate::ocr::pdf::image_only_pages(&doc, 10).unwrap();
        assert_eq!(pages[0].placements, vec![[595.0, 0.0, 0.0, 842.0, 0.0, 0.0]]);
        let g = Geometry { quarter_turns: 0, up_w: 640.0, up_h: 400.0, ocr_w: 1000.0, ocr_h: 800.0, deskew: 0.0 };
        let texts = vec![(pages[0].id, vec![ImageText { placement: pages[0].placements[0], raw_w: 640.0, raw_h: 400.0, geometry: g, lines: parse_hocr(HOCR) }])];
        let pdf = add_text_layers(doc, texts).unwrap();
        let text = pdf_text(&pdf);
        assert!(text.contains("Kvitto") && text.contains("Smörgås"), "{text}");
        let doc = crate::ocr::pdf::load(&pdf).unwrap();
        assert_eq!(crate::ocr::pdf::image_only_pages(&doc, 10), Err(crate::ocr::pdf::NotImageOnly::HasText), "made once");
        // The scan is still there, drawn as before.
        let page = doc.get_pages()[&1];
        let content = String::from_utf8_lossy(&doc.get_page_content(page)).into_owned();
        assert!(content.trim_start().starts_with("q") && content.contains("q 595 0 0 842 0 0 cm /Im0 Do Q"), "{content}");
    }
}
