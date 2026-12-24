//! The first page of a PDF as a JPEG, for the thumbnails of Files, and its
//! first pages in grey, for the QR codes of invoices (`super::qr`): hayro
//! (the renderer on top of hayro-interpret, which reads the text layers for
//! search) draws it on white. Runs only in the OCR worker process
//! (`ocr-worker --kind pdf-jpeg`, see `super::render::pdf_to_jpeg`) with
//! its limits on memory and time, never in the server process.
//!
//! On top of those: the page is at most [`MAX_PAGE_SIDE`] points on its
//! long side (the largest page the PDF format allows), the image at most
//! [`MAX_SIDE`] pixels on its long side. A PDF that needs a password, is
//! damaged, has no pages, or whose first page is over the limits (or so
//! thin it would be no pixels wide) is unreadable, as is one the renderer
//! panics on.

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use image::{DynamicImage, RgbImage};

use super::decode::DecodeError;
use super::gray::{Gray, luma};

/// The long side of the image, pixels, at most (whatever is asked).
pub const MAX_SIDE: u32 = 1024;
/// The long side of a page rendered in grey (`pages_gray`, for QR codes), at most.
pub const MAX_GRAY_SIDE: u32 = 3000;
/// The long side of the page, points (1/72 inch), at most: 200 inches, the
/// limit of the PDF format.
pub const MAX_PAGE_SIDE: f32 = 14_400.0;

/// Whether `data` is a PDF, from its header (`%PDF-` near the start, as
/// readers accept it).
pub fn is_pdf(data: &[u8]) -> bool {
    data[..data.len().min(1024)].windows(5).any(|w| w == b"%PDF-")
}

/// A page rendered on white, `side` pixels on its long side: (width,
/// height, RGB).
fn render_page(page: &hayro::hayro_syntax::page::Page<'_>, side: u32) -> Result<(u32, u32, Vec<u8>), DecodeError> {
    let bad = |what: &str| DecodeError::Invalid(what.to_string());
    let (w, h) = page.render_dimensions();
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) || w.max(h) > MAX_PAGE_SIDE {
        return Err(DecodeError::Invalid(format!("PDF: a page of {w}x{h} pt")));
    }
    let side = side as f32;
    // hayro rounds the size down: half a pixel more gives the long side in full.
    let scale = (side + 0.5) / w.max(h);
    if w.min(h) * scale < 1.0 {
        return Err(DecodeError::Invalid(format!("PDF: a page of {w}x{h} pt")));
    }
    let pixmap = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let settings = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        hayro::render(page, &RenderCache::new(), &InterpreterSettings::default(), &RenderSettings::default(), &settings)
    }))
    .map_err(|_| bad("PDF: the renderer failed on the page"))?;
    let (pw, ph) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    if pw == 0 || ph == 0 || pw.max(ph) > side as u32 {
        return Err(DecodeError::Invalid(format!("PDF: rendered as {pw}x{ph}")));
    }
    // Premultiplied RGBA over white (the background is opaque, so this only
    // matters if something was left transparent).
    let rgb: Vec<u8> = pixmap.data().iter().flat_map(|p| [p.r, p.g, p.b].map(|c| c.saturating_add(255 - p.a))).collect();
    Ok((pw, ph, rgb))
}

fn open(data: &[u8]) -> Result<Pdf, DecodeError> {
    let bad = |what: &str| DecodeError::Invalid(what.to_string());
    Pdf::new(data.to_vec()).map_err(|e| match e {
        LoadPdfError::Decryption(_) => bad("PDF: encrypted"),
        LoadPdfError::Invalid => bad("PDF: damaged or not a PDF"),
    })
}

/// The first page of the PDF `data` as a JPEG, on white, `max_side` pixels
/// (up to [`MAX_SIDE`]) on its long side.
pub fn first_page_jpeg(data: &[u8], max_side: u32, quality: u8) -> Result<Vec<u8>, DecodeError> {
    let bad = |what: &str| DecodeError::Invalid(what.to_string());
    let pdf = open(data)?;
    let page = pdf.pages().first().ok_or_else(|| bad("PDF: no pages"))?;
    let (pw, ph, rgb) = render_page(page, max_side.clamp(1, MAX_SIDE))?;
    let img = RgbImage::from_raw(pw, ph, rgb).ok_or_else(|| bad("PDF: rendered pixels"))?;
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
    DynamicImage::ImageRgb8(img).write_with_encoder(enc).map_err(|e| DecodeError::Invalid(format!("JPEG: {e}")))?;
    Ok(out)
}

/// The first `max_pages` pages of the PDF `data` rendered in grey on white,
/// `side` pixels (up to [`MAX_GRAY_SIDE`]) on the long side, each passed to
/// `page` (false stops). A page that cannot be rendered is passed over; an
/// error only when none could be.
pub fn pages_gray(data: &[u8], max_pages: usize, side: u32, page: &mut dyn FnMut(Gray) -> bool) -> Result<usize, DecodeError> {
    let pdf = open(data)?;
    let (mut done, mut first_error) = (0usize, None);
    for p in pdf.pages().iter().take(max_pages) {
        match render_page(p, side.clamp(1, MAX_GRAY_SIDE)) {
            Ok((w, h, rgb)) => {
                done += 1;
                let data = rgb.as_chunks::<3>().0.iter().map(|&[r, g, b]| luma(r, g, b)).collect();
                if !page(Gray { width: w, height: h, data }) {
                    break;
                }
            }
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    match first_error {
        Some(e) if done == 0 => Err(e),
        None if done == 0 => Err(DecodeError::Invalid("PDF: no pages".into())),
        _ => Ok(done),
    }
}

// Also built with the feature `test-support`: the server's tests use the
// fixtures and helpers here.
#[cfg(any(test, feature = "test-support"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
pub mod tests {
    use super::*;
    use lopdf::{Document, Object, Stream, dictionary};

    pub fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/testdata/pdf/{name}", concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))).unwrap()
    }

    /// A one-page PDF of the given size, its page filled black.
    pub fn sized_page(w: i64, h: i64) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let content = doc.add_object(Stream::new(dictionary! {}, format!("0 0 0 rg 0 0 {w} {h} re f").into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
        });
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1 }));
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn the_first_page_on_white_at_the_long_side() {
        let jpeg = first_page_jpeg(&fixture("page.pdf"), 256, 80).unwrap();
        let img = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        // A4 portrait: 595x842 pt.
        assert_eq!((img.width(), img.height()), (181, 256));
        let px = |x, y| img.get_pixel(x, y).0;
        let near = |p: [u8; 3], want: [u8; 3]| p.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 40);
        assert!(near(px(20, 20), [0, 0, 0]), "the black top half: {:?}", px(20, 20));
        assert!(near(px(5, 250), [255, 255, 255]), "unpainted is white: {:?}", px(5, 250));
        assert!(near(px(160, 235), [255, 0, 0]), "the red square: {:?}", px(160, 235));
    }

    #[test]
    fn the_size_asked_is_capped() {
        let jpeg = first_page_jpeg(&sized_page(800, 400), 100_000, 80).unwrap();
        let img = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (MAX_SIDE, MAX_SIDE / 2));
    }

    #[test]
    fn pages_over_the_limits_are_refused() {
        assert!(first_page_jpeg(&sized_page(14_400, 14_400), 256, 80).is_ok(), "the largest page the format allows");
        assert!(matches!(first_page_jpeg(&sized_page(20_000, 300), 256, 80), Err(DecodeError::Invalid(_))));
        // So thin it would be no pixels wide.
        assert!(matches!(first_page_jpeg(&sized_page(14_000, 2), 256, 80), Err(DecodeError::Invalid(_))));
    }

    #[test]
    fn encrypted_damaged_and_other_files_are_refused() {
        assert!(matches!(first_page_jpeg(&fixture("locked.pdf"), 256, 80), Err(DecodeError::Invalid(e)) if e.contains("encrypted")));
        let page = fixture("page.pdf");
        for data in [&b"%PDF-1.7 broken"[..], b"", b"GIF89a", &page[..40]] {
            assert!(first_page_jpeg(data, 256, 80).is_err());
        }
        // Cut short: what can be repaired may still show; no panic either way.
        let _ = first_page_jpeg(&page[..page.len() / 2], 256, 80);
        assert!(is_pdf(&page) && !is_pdf(b"GIF89a") && !is_pdf(b""));
    }
}
