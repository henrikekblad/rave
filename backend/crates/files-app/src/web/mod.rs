//! Files' routes (#241), each a routes module as in the server (`pub fn
//! routes() -> Routes`), which the server merges in `app_routes` and
//! re-exports at its old `crate::routes::` path:
//!
//! - [`preview`]: the previews' answers (PDF of an office document, JPEG of
//!   a HEIC, PSD or JPEG 2000 picture), shared with mail, Files, chat and
//!   notes.

pub mod preview;
