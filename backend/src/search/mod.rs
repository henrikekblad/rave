//! Search: rave-search's (`crates/search`, docs/development.md "Backend
//! layout") at its old paths, and the mail search, which reads the mail
//! core and stays here.

pub use rave_search::{attachments, builtin, chat, engine, extract, files, highlight, mime, rebuild};
pub mod mail;
