//! The OCR's decoders and the `ocr-worker` process (`worker`): pictures and
//! scanned PDF pages decoded to grey pixels, Tesseract (feature `ocr`), the
//! searchable PDFs, QR codes and other barcodes, and the JPEG previews. All of it runs in the
//! worker process only; the server's side (starting the worker with its
//! limits, the language settings) is the server's `ocr` module, which
//! re-exports these. See docs/search.md.

pub mod barcode;
pub mod decode;
pub mod gray;
pub mod heif;
pub mod jpx;
pub mod merge;
pub mod order;
pub mod pdf;
pub mod pdf_thumb;
pub mod psd;
pub mod qr;
pub mod searchable;
#[cfg(feature = "ocr")]
pub mod tess;
pub mod worker;

/// Where the language data is looked for when `OCR_TESSDATA` is not set:
/// the Docker image's, then the release tarball's (next to `bin/`).
pub const IMAGE_TESSDATA: &str = "/usr/share/rave/tessdata";

/// The browser previews the worker writes (`ocr-worker --kind jpeg|pdf-jpeg`);
/// the server's `ocr::render` converts with these.
pub mod render {
    /// The long side of a browser preview, pixels (a 48 MP iPhone photo is
    /// 8064 px wide; a screen needs less).
    pub const PREVIEW_SIDE: u32 = 4096;
    /// JPEG quality of a preview.
    pub const PREVIEW_QUALITY: u8 = 85;
}
