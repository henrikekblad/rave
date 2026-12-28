//! Search: rave-search's (`crates/search`, docs/development.md "Backend
//! layout") at its old paths, and the mail search, which reads the mail
//! core and stays here.

pub use rave_search::{attachments, builtin, engine, extract, files, highlight, mime, rebuild};
/// The chat index (only chat's code reads it here).
#[cfg(feature = "matrix")]
pub use rave_search::chat;
pub mod mail;
