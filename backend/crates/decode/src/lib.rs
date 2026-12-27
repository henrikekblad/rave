//! Rave's readers of untrusted files, split out of the server crate
//! (rav-email-server) so they build on their own: the OCR worker's decoders
//! (pictures, scanned PDFs, HEIC, JPEG 2000, PSD, QR codes, Tesseract), the
//! built-in attachment text readers (PDF text layers, Office, OpenDocument,
//! RTF), the picture edits of Files, and the small helpers they share (the
//! plain text of HTML is in rave-text).
//!
//! The module layout follows the server's (`ocr`, `search::builtin`,
//! `files::image_edit`, `search::mime`): the server re-exports
//! each module at its old path, so its `crate::ocr::pdf` and the like are
//! unchanged.

pub mod files {
    pub mod image_edit;
}
pub mod ocr;
pub mod search {
    pub mod builtin;
    pub mod mime;
}

/// The cargo features this crate has code behind, and whether this build
/// has them: the server's test `crate_features_match` checks they follow
/// its own (a feature not forwarded compiles that code out silently).
pub const FEATURES: &[(&str, bool)] = &[("ocr", cfg!(feature = "ocr")), ("heic", cfg!(feature = "heic"))];
