//! Files' routes (#241), each a routes module as in the server (`pub fn
//! routes() -> Routes`), which the server merges in `app_routes` and
//! re-exports at its old `crate::routes::` path:
//!
//! - [`files`]: `/api/files`, a user's own files and folders, their
//!   versions, trash, tags, previews and quota, and the read-only places
//!   (mail attachments, saving a chat file).
//! - [`files_chat`]: the files posted in the user's chats.
//! - [`files_docs`]: document fields and their rules.
//! - [`files_immich`]: an Immich server's photos.
//! - [`files_import`]: imports (Google Drive, a Takeout archive, Paperless-ngx).
//! - [`files_retention`]: a folder's *Keep files for N years*.
//! - [`files_searchable`]: *Make scans searchable* jobs.
//! - [`files_share`]: sharing with people on the server and public links,
//!   with the public pages' layer (`public_layer`).
//! - [`files_text`]: a file's text as search has it.
//! - [`video_preview`]: a video converted for the browser (Files', and the
//!   answers the server's mail and chat videos share).
//! - [`preview`]: the previews' answers (PDF of an office document, JPEG of
//!   a HEIC, PSD or JPEG 2000 picture), shared with mail, chat and notes.
//!
//! The server keeps saving from mail (`routes::files_save`), the
//! administrators' retention routes, and the routes of people outside Rave
//! (`files_external`, `files_guest`, `files_external_digest`), which use
//! these modules' helpers.

/// The client address and the cookies' `Secure` flag (rave-core), as the
/// server's routes have them.
pub(crate) use rave_core::client_ip::{FromTrustedProxy, secure_cookies};

pub mod files;
pub mod files_chat;
pub mod files_docs;
pub mod files_immich;
pub mod files_import;
pub mod files_retention;
pub mod files_searchable;
pub mod files_share;
pub mod files_text;
pub mod preview;
pub mod video_preview;
