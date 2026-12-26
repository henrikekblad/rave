//! Contacts from CardDAV address books (of calendar & contacts accounts) and
//! from Google accounts.
//!
//! - [`carddav`]: the protocol, finding address books and reading and writing vCards.
//! - [`vcard`]: what Rave reads of a vCard, surgical edits and new cards.
//! - [`csv`]: contacts as CSV (Google, Outlook and spreadsheet layouts).
//! - [`address_books`]: an account's books, their sync and the contacts made
//!   from them (the account itself is `calendar::caldav_accounts`).
//! - [`books`]: writes to the book a contact is kept in, Google's or CardDAV's.
//! - [`duplicates`]: likely duplicate contacts (Contacts → Duplicates).
//! - [`merge`]: merging contacts of Rave's own, the merge log and undo.
//! - [`people`]: contacts of different address books linked as one person.
//! - [`book_merge`]: a link that fills in both books or moves into one.
//! - [`chat_suggest`]: people in chats who look like a contact (links to suggest).
//! - [`google`]: Google Contacts of a connected Google account (People API),
//!   one address book per account, kept as vCards made by Rave.
//! - [`write`]: saving and deleting a contact, for the web and AI agents.
//! - [`lookup`]: the Contacts list and address autocomplete, for the web and AI agents.
//!
//! Contacts themselves are stored by `db::contacts`.
//!
//! `vcard`, `csv`, `duplicates`, `merge`, `people`, `book_merge`,
//! `chat_suggest`, what `address_books` keeps and the dispatch of `books`
//! are `rave-contacts` (crates/contacts), re-exported here; the protocols
//! (CardDAV, Google's People API), the sync, and the writes of the contact
//! form and of AI agents stay in the server.

pub mod address_books;
pub mod books;
pub mod carddav;
pub mod google;
pub mod lookup;
pub mod write;

pub use rave_contacts::{book_merge, chat_suggest, csv, duplicates, merge, people, vcard};

/// Linking with writes to the books, against the fakes of a CardDAV server
/// and of Google's People API (the server's clients).
#[cfg(test)]
#[path = "book_merge_tests.rs"]
mod book_merge_tests;
