//! Two-dimensional barcodes in a picture or a PDF, for the bookings in mail
//! (boarding passes and rail tickets: PDF417, Aztec, QR, Data Matrix; read
//! by `rave_itinerary`): run only in the OCR worker process (`ocr-worker
//! --kind barcodes --input image|pdf`, the server's
//! `ocr::render::barcodes_in`) under its limits. rxing (a pure-Rust port of
//! ZXing, Apache-2.0, no unsafe code; built without its image and client
//! parts) finds and decodes them in grey pixels: a picture's pages as
//! decoded for the OCR, a PDF's first [`MAX_PDF_PAGES`] pages rendered at
//! [`PDF_SIDE`] pixels (so codes drawn as vector paths are found too).
//!
//! A code's content is kept as bytes: the readers give binary content
//! (a UIC rail ticket's compressed records) as ISO 8859-1 text, which maps
//! back to the bytes one to one.

use std::collections::HashSet;

use rxing::{BarcodeFormat, DecodeHints};

use super::decode::{self, DecodeError};
use super::gray::Gray;

/// Pages of a PDF looked at (a boarding pass or ticket is one or two pages).
pub const MAX_PDF_PAGES: usize = 2;
/// Pages of a TIFF looked at.
const MAX_IMAGE_PAGES: usize = 2;
/// The long side of a rendered PDF page, pixels (an A4 page at ~250 dpi: a
/// PDF417 module of 0.25 mm is ~2.5 px).
pub const PDF_SIDE: u32 = 3000;
/// Codes kept at most, and the most bytes kept of each.
pub const MAX_CODES: usize = 8;
pub const MAX_CODE_BYTES: usize = 8192;
/// Pixels handed to the detector at most (bigger pictures are scaled down).
const MAX_PIXELS: u64 = 12_000_000;

/// A decoded code.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Code {
    /// `aztec`, `pdf417`, `qr` or `datamatrix`.
    pub format: String,
    /// Its content, base64 in JSON.
    #[serde(with = "b64")]
    pub data: Vec<u8>,
}

mod b64 {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD.decode(s).map_err(serde::de::Error::custom)
    }
}

fn format_name(f: &BarcodeFormat) -> Option<&'static str> {
    Some(match f {
        BarcodeFormat::AZTEC => "aztec",
        BarcodeFormat::PDF_417 => "pdf417",
        BarcodeFormat::QR_CODE => "qr",
        BarcodeFormat::DATA_MATRIX => "datamatrix",
        _ => return None,
    })
}

/// A code's text as bytes: ISO 8859-1 back to bytes when it is that,
/// else its UTF-8.
pub(super) fn bytes_of(text: &str) -> Vec<u8> {
    if text.chars().all(|c| (c as u32) <= 0xFF) { text.chars().map(|c| c as u8).collect() } else { text.as_bytes().to_vec() }
}

/// The formats rxing finds anywhere in a picture, and those whose
/// detectors start from its centre (Aztec, Data Matrix), which are also
/// looked for in overlapping windows of it: a code in a corner of a page.
const ANYWHERE: [BarcodeFormat; 2] = [BarcodeFormat::PDF_417, BarcodeFormat::QR_CODE];
const CENTRED: [BarcodeFormat; 2] = [BarcodeFormat::AZTEC, BarcodeFormat::DATA_MATRIX];

fn detect(g: &Gray, formats: &[BarcodeFormat], out: &mut Vec<Code>) {
    if g.width < 20 || g.height < 20 {
        return;
    }
    let mut hints = DecodeHints {
        PossibleFormats: Some(formats.iter().cloned().collect::<HashSet<_>>()),
        TryHarder: Some(true),
        // Binary content as ISO 8859-1, which maps back to the bytes.
        CharacterSet: Some("ISO-8859-1".into()),
        ..Default::default()
    };
    let Ok(found) = rxing::helpers::detect_multiple_in_luma_with_hints(g.data.clone(), g.width, g.height, &mut hints) else { return };
    for r in found {
        let Some(format) = format_name(r.getBarcodeFormat()) else { continue };
        let mut data = bytes_of(r.getText());
        if data.is_empty() {
            continue;
        }
        data.truncate(MAX_CODE_BYTES);
        let code = Code { format: format.to_string(), data };
        if out.len() < MAX_CODES && !out.contains(&code) {
            out.push(code);
        }
    }
}

/// The part of `g` at `x`, `y` of `w` × `h` pixels.
fn window(g: &Gray, x: u32, y: u32, w: u32, h: u32) -> Gray {
    let mut data = Vec::with_capacity((w * h) as usize);
    for row in y..y + h {
        let at = (row * g.width + x) as usize;
        data.extend_from_slice(&g.data[at..at + w as usize]);
    }
    Gray { width: w, height: h, data }
}

/// The codes in a grey image, added to `out` (not twice).
pub fn decode_gray(g: &Gray, out: &mut Vec<Code>) {
    let g = if g.pixels() > MAX_PIXELS { scaled(g) } else { g.clone() };
    let all: Vec<BarcodeFormat> = ANYWHERE.iter().chain(&CENTRED).cloned().collect();
    let before = out.len();
    detect(&g, &all, out);
    if out.len() > before || g.width < 200 || g.height < 200 {
        return;
    }
    // Nothing found: the dense dark-and-light patches of the picture (a 2D
    // code is about half dark, text far less), each cut out with a margin.
    for (x, y, w, h) in patches(&g) {
        if out.len() >= MAX_CODES {
            return;
        }
        detect(&window(&g, x, y, w, h), &CENTRED, out);
    }
}

/// Patches looked at, at most.
const MAX_PATCHES: usize = 12;

/// Where `g` has patches as dense as a 2D code: cells (about 1/150 of the
/// short side) a quarter to three quarters dark, joined to their
/// neighbours, as rectangles with a margin of three cells, largest first.
fn patches(g: &Gray) -> Vec<(u32, u32, u32, u32)> {
    let cell = (g.width.min(g.height) / 150).max(6);
    let (cw, ch) = (g.width / cell, g.height / cell);
    if cw < 4 || ch < 4 {
        return Vec::new();
    }
    let mut dense = vec![false; (cw * ch) as usize];
    for cy in 0..ch {
        for cx in 0..cw {
            let mut dark = 0u32;
            for y in cy * cell..(cy + 1) * cell {
                let row = &g.data[(y * g.width + cx * cell) as usize..(y * g.width + (cx + 1) * cell) as usize];
                dark += row.iter().filter(|&&p| p < 128).count() as u32;
            }
            let share = f64::from(dark) / f64::from(cell * cell);
            dense[(cy * cw + cx) as usize] = (0.25..=0.75).contains(&share);
        }
    }
    let mut seen = vec![false; dense.len()];
    let mut found: Vec<(u32, (u32, u32, u32, u32))> = Vec::new();
    for start in 0..dense.len() {
        if !dense[start] || seen[start] {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1, mut n) = (u32::MAX, u32::MAX, 0, 0, 0u32);
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let (x, y) = (i as u32 % cw, i as u32 / cw);
            (x0, y0, x1, y1, n) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y), n + 1);
            // Neighbours within two cells: a code's light modules may leave a cell between.
            for dy in -2i64..=2 {
                for dx in -2i64..=2 {
                    let (nx, ny) = (i64::from(x) + dx, i64::from(y) + dy);
                    if nx < 0 || ny < 0 || nx >= i64::from(cw) || ny >= i64::from(ch) {
                        continue;
                    }
                    let j = (ny as u32 * cw + nx as u32) as usize;
                    if dense[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if n >= 9 {
            let (x0, y0) = (x0.saturating_sub(3) * cell, y0.saturating_sub(3) * cell);
            let (x1, y1) = (((x1 + 4) * cell).min(g.width), ((y1 + 4) * cell).min(g.height));
            found.push((n, (x0, y0, x1 - x0, y1 - y0)));
        }
    }
    found.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    found.into_iter().take(MAX_PATCHES).map(|(_, r)| r).collect()
}

/// `g` scaled down to [`MAX_PIXELS`] (box filter: thin bars stay dark).
fn scaled(g: &Gray) -> Gray {
    let f = (MAX_PIXELS as f64 / g.pixels() as f64).sqrt();
    let (w, h) = (((f64::from(g.width) * f) as u32).max(1), ((f64::from(g.height) * f) as u32).max(1));
    let img = image::GrayImage::from_raw(g.width, g.height, g.data.clone()).expect("a grey image's own size");
    let small = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
    Gray { width: w, height: h, data: small.into_raw() }
}

/// The codes in a picture or PDF `data`.
pub fn codes(data: &[u8], pdf: bool) -> Result<Vec<Code>, DecodeError> {
    let mut out = Vec::new();
    if pdf {
        super::pdf_thumb::pages_gray(data, MAX_PDF_PAGES, PDF_SIDE, &mut |g| {
            decode_gray(&g, &mut out);
            out.len() < MAX_CODES
        })?;
    } else {
        decode::image_pages(data, MAX_IMAGE_PAGES, &mut |g| {
            decode_gray(&g, &mut out);
            out.len() < MAX_CODES
        })?;
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ocr::qr::tests::{pdf_with, png};
    use rxing::Writer;

    /// `text` as a code of `format`, `scale` pixels a module, on white with
    /// a quiet zone.
    pub fn code_image(text: &str, format: BarcodeFormat, scale: u32) -> Gray {
        let hints = rxing::EncodeHints { CharacterSet: Some("ISO-8859-1".into()), ..Default::default() };
        let m = rxing::MultiFormatWriter.encode_with_hints(text, &format, 0, 0, &hints).unwrap();
        let (n, k) = (m.getWidth(), m.getHeight());
        let quiet = 10 * scale;
        let (w, h) = (n * scale + 2 * quiet, k * scale + 2 * quiet);
        let mut g = Gray::white(w, h);
        for y in 0..k * scale {
            for x in 0..n * scale {
                if m.get(x / scale, y / scale) {
                    g.data[((quiet + y) * w + quiet + x) as usize] = 0;
                }
            }
        }
        g
    }

    /// A made-up boarding pass's text (the BCBP format: see rave-itinerary).
    pub const BCBP: &str = "M1EXAMPLE/ALICE MS    EABC123 ARNLHRXY 0123 045Y012A0001 100";

    #[test]
    fn boarding_pass_codes_in_pictures() {
        for (format, name) in [(BarcodeFormat::PDF_417, "pdf417"), (BarcodeFormat::AZTEC, "aztec"), (BarcodeFormat::QR_CODE, "qr")] {
            let got = codes(&png(&code_image(BCBP, format, 4)), false).unwrap();
            assert_eq!(got, [Code { format: name.into(), data: BCBP.as_bytes().to_vec() }], "{name}");
        }
    }

    #[test]
    fn binary_content_and_a_pdf_page() {
        // A rail ticket's bytes (here made up: the container's header and
        // bytes over 0x7f) in an Aztec code, as the tickets carry them.
        let bytes: Vec<u8> = b"#UT01".iter().copied().chain((0u8..=255).cycle().skip(120).take(200)).collect();
        let text: String = bytes.iter().map(|&b| char::from(b)).collect();
        let pdf = pdf_with(&code_image(&text, BarcodeFormat::AZTEC, 4), 140);
        let got = codes(&pdf, true).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].format.as_str(), &got[0].data), ("aztec", &bytes));
        // As JSON (the worker's output) and back.
        let json = serde_json::to_string(&got).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Code>>(&json).unwrap(), got);
    }

    #[test]
    fn nothing_and_damage() {
        assert!(codes(&png(&Gray::white(400, 300)), false).unwrap().is_empty());
        assert!(codes(b"not a picture", false).is_err());
        assert!(codes(b"%PDF-1.7 broken", true).is_err());
        assert_eq!(bytes_of("Aé"), [0x41, 0xe9]);
        assert_eq!(bytes_of("€"), "€".as_bytes());
    }
}
