//! Rave's contacts without the server around them: what Rave reads of a
//! vCard and how it edits one (`vcard`), contacts as CSV (`csv`), what is
//! kept of the address books and the contacts made from their cards
//! (`address_books`), likely duplicates (`duplicates`), merging contacts of
//! Rave's own with the merge log and undo (`merge`), contacts of different
//! books linked as one person (`people`), links that fill in both books or
//! move into one (`book_merge`), people in chats who look like a contact
//! (`chat_suggest`), and the dispatch of writes to a contact's book
//! (`books`).
//!
//! The server re-exports these at their old paths (`crate::contacts::vcard`
//! and the like). CardDAV and Google's People API, the sync, the routes, the
//! MCP tools and the CardDAV server stay there: the writes to a book reach
//! them through [`books::GoogleBooks`] and [`books::DavBooks`].

/// The per-user database (`rave-db`), as `crate::db` like in the server.
pub(crate) use rave_db as db;

pub mod address_books;
pub mod book_merge;
pub mod books;
pub mod chat_suggest;
pub mod csv;
pub mod duplicates;
pub mod merge;
pub mod people;
pub mod vcard;
