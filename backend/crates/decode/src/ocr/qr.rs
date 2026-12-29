//! QR codes in a picture or a PDF, for the payment details of invoices
//! (`crate::files::docs::payment`): run only in the OCR worker process
//! (`ocr-worker --kind qr --input image|pdf`, `super::render::qr_codes_in`)
//! under its limits. rxing's QR reader (the decoder of the boarding passes
//! in [`super::barcode`]) finds and decodes them in grey pixels: a
//! picture's pages as decoded for the OCR, a PDF's first [`MAX_PDF_PAGES`]
//! pages rendered at [`PDF_SIDE`] pixels (so codes drawn as vector paths
//! are found too, not only embedded images).

use std::collections::HashSet;

use rxing::{BarcodeFormat, DecodeHints};

use super::decode::{self, DecodeError};
use super::gray::Gray;

/// Pages of a PDF looked at (an invoice's code is on its first page or two).
pub const MAX_PDF_PAGES: usize = 3;
/// Pages of a TIFF looked at.
const MAX_IMAGE_PAGES: usize = 3;
/// The long side of a rendered PDF page, pixels (an A4 page at ~200 dpi: a
/// 2 cm code is ~150 px, 4 px a module).
pub const PDF_SIDE: u32 = 2400;
/// Codes kept at most, and the longest text kept of each (bytes).
pub const MAX_CODES: usize = 16;
pub const MAX_CODE_BYTES: usize = 4096;
/// Pixels handed to the detector at most (bigger pictures are scaled down).
const MAX_PIXELS: u64 = 16_000_000;

/// A code's bytes as text: UTF-8, else ISO 8859-1 (EPC codes may say so).
fn text_of(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

/// The texts of the QR codes in a grey image, added to `out` (not twice).
pub fn decode_gray(g: &Gray, out: &mut Vec<String>) {
    let g = if g.pixels() > MAX_PIXELS { g.clone().limited() } else { g.clone() };
    if g.width < 21 || g.height < 21 {
        return;
    }
    let mut hints = DecodeHints {
        PossibleFormats: Some(HashSet::from([BarcodeFormat::QR_CODE])),
        TryHarder: Some(true),
        // The code's bytes as ISO 8859-1, which maps back to them one to
        // one; `text_of` then reads them as UTF-8 where they are.
        CharacterSet: Some("ISO-8859-1".into()),
        ..Default::default()
    };
    let Ok(found) = rxing::helpers::detect_multiple_in_luma_with_hints(g.data, g.width, g.height, &mut hints) else { return };
    for r in found.into_iter().take(MAX_CODES * 2) {
        let mut bytes = super::barcode::bytes_of(r.getText());
        if bytes.is_empty() {
            continue;
        }
        bytes.truncate(MAX_CODE_BYTES);
        let text = text_of(&bytes);
        if out.len() < MAX_CODES && !out.contains(&text) {
            out.push(text);
        }
    }
}

/// The texts of the QR codes in a picture or PDF `data`.
pub fn codes(data: &[u8], pdf: bool) -> Result<Vec<String>, DecodeError> {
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

    /// A QR code of `text` as a grey image, `scale` pixels a module, with a
    /// quiet zone, on a white page of `page` pixels (0: just the code).
    pub fn qr_image(text: &str, scale: u32, page: u32) -> Gray {
        let code = qrcode::QrCode::new(text.as_bytes()).unwrap();
        let n = code.width() as u32;
        let colors = code.to_colors();
        let side = (n + 8) * scale;
        let size = side.max(page);
        let mut g = Gray::white(size, size);
        let off = (size - side) / 2 + 4 * scale;
        for y in 0..n * scale {
            for x in 0..n * scale {
                if colors[((y / scale) * n + x / scale) as usize] == qrcode::Color::Dark {
                    g.data[((off + y) * size + off + x) as usize] = 0;
                }
            }
        }
        g
    }

    pub fn png(g: &Gray) -> Vec<u8> {
        let img = image::GrayImage::from_raw(g.width, g.height, g.data.clone()).unwrap();
        let mut out = Vec::new();
        image::DynamicImage::ImageLuma8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    /// A one-page A4 PDF with `g` drawn as an image of `pt` points at its
    /// lower right (as invoices place the payment QR code).
    pub fn pdf_with(g: &Gray, pt: i64) -> Vec<u8> {
        use lopdf::{Document, Object, Stream, dictionary};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let img = doc.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => g.width as i64, "Height" => g.height as i64,
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
            g.data.clone(),
        ));
        let content = format!("BT /F1 12 Tf 72 760 Td (Invoice 1001 Example AB) Tj ET q {pt} 0 0 {pt} 420 60 cm /Im0 Do Q");
        let content = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => img }, "Font" => dictionary! { "F1" => font } },
        });
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1 }));
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    const EPC: &str = "BCD\n002\n1\nSCT\n\nExample GmbH\nDE89370400440532013000\nEUR12.50\n\nRF18539007547034\n";

    #[test]
    fn codes_in_a_picture() {
        let picture = png(&qr_image(EPC, 4, 600));
        assert_eq!(codes(&picture, false).unwrap(), [EPC.to_string()]);
        // Two codes on one page: both, once each.
        let mut g = qr_image("first", 4, 0);
        let other = qr_image(r#"{"uqr":1,"iref":"18"}"#, 4, 0);
        let (w, h) = (g.width + other.width, g.height.max(other.height));
        let mut both = Gray::white(w, h);
        for y in 0..g.height {
            both.data[(y * w) as usize..(y * w + g.width) as usize].copy_from_slice(&g.data[(y * g.width) as usize..((y + 1) * g.width) as usize]);
        }
        for y in 0..other.height {
            let row = (y * w + g.width) as usize;
            both.data[row..row + other.width as usize].copy_from_slice(&other.data[(y * other.width) as usize..((y + 1) * other.width) as usize]);
        }
        g = both;
        let mut found = codes(&png(&g), false).unwrap();
        found.sort();
        assert_eq!(found, ["first".to_string(), r#"{"uqr":1,"iref":"18"}"#.to_string()]);
    }

    #[test]
    fn codes_in_a_pdf_page() {
        let pdf = pdf_with(&qr_image(EPC, 6, 0), 140);
        assert_eq!(codes(&pdf, true).unwrap(), [EPC.to_string()]);
    }

    #[test]
    fn nothing_and_damage() {
        assert!(codes(&png(&Gray::white(400, 300)), false).unwrap().is_empty());
        assert!(codes(b"not a picture", false).is_err());
        assert!(codes(b"%PDF-1.7 broken", true).is_err());
        assert_eq!(text_of(&[0x41, 0xe9]), "Aé", "ISO 8859-1 when not UTF-8");
    }
}
