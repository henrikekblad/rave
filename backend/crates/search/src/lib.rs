//! Search and the readers behind it (#241): the per-user Tantivy indexes of
//! mail, chat, Files and the notebook, the text of attachments and files
//! (Rave's own readers, Tika, OCR in the worker process), and the work that
//! shares the worker and its limits: picture and PDF renders, video frames
//! and transcodes, and Office previews through a converter.
//!
//! - [`engine`]: the mail index and the others it opens ([`chat`],
//!   [`files`], [`notebook_index`]), with [`highlight`] for the snippets;
//!   `chat_search` (feature `matrix`) searches the chat index.
//! - [`extract`]: an attachment's text, through [`builtin`] (Rave's
//!   readers; PDFs and the legacy Office files in the worker process) and
//!   [`ocr`] (Tesseract, feature `ocr`; HEIC/HEIF photos with `heic`).
//!   [`attachments`] reads a message's, [`rebuild`] re-reads a mailbox.
//! - [`ocr::render`] and [`ocr::video`]: previews and frames in the worker;
//!   [`video_transcode`]: videos the browser cannot play, made playable;
//!   [`office_preview`]: Office attachments as PDF.
//! - [`query_syntax`]: the search box's tokens, operators and dates, shared
//!   by the mail and Files searches.
//!
//! The server re-exports these at their old paths (`crate::search::*`,
//! `crate::ocr`, `crate::video_transcode`, `crate::office_preview`,
//! `crate::notebook::index`, `crate::matrix::chat_search`) and keeps the
//! mail search (`search::mail`), which reads the mail core, and what keeps
//! the notebook's index in step with its database. The moved code is as it
//! was: the modules below name the crates at the server's paths.

pub mod attachments;
pub mod builtin;
pub mod chat;
#[cfg(feature = "matrix")]
pub mod chat_search;
pub mod engine;
pub mod extract;
pub mod files;
pub mod highlight;
pub mod notebook_index;
pub mod ocr;
pub mod office_preview;
pub mod query_syntax;
pub mod rebuild;
pub mod user_slots;
pub mod video_transcode;

/// Attachment types and text limits (rave-decode), as `crate::search::mime` in the server.
pub use rave_decode::search::mime;

/// This crate as `crate::search`, like in the server.
pub(crate) use crate as search;
/// The configuration (rave-core), as in the server.
pub(crate) use rave_core::config;
/// The per-user databases (rave-db), as in the server.
pub(crate) use rave_db as db;
/// The folders' kinds and flags (rave-db), as in the server.
pub(crate) use rave_db::folder_kind;
/// The user's mailbox over IMAP (rave-mail), as in the server.
pub(crate) use rave_mail::imap;
/// Message snippets and plain text (rave-text), as in the server.
pub(crate) use rave_text::snippet;

/// The cargo features this build has, which the server's must match
/// (`crate_features_tests` there).
pub const FEATURES: &[(&str, bool)] = &[("matrix", cfg!(feature = "matrix")), ("ocr", cfg!(feature = "ocr")), ("heic", cfg!(feature = "heic"))];
