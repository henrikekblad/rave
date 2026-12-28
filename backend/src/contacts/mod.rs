//! Contacts from CardDAV address books (of calendar & contacts accounts) and
//! from Google accounts.
//!
//! - `carddav` (rave-sync): the protocol, finding address books and reading and writing vCards.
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
//! are `rave-contacts` (crates/contacts), re-exported here. CardDAV
//! (`carddav`), the address books' sync (`address_books`), the writes to
//! the books with the services set up (`books`), Google's People API
//! (`google`), the writes of the contact form and of AI agents (`write`) and
//! the lookups (`lookup`) are `rave-sync` (crates/sync), re-exported here too.

pub use rave_contacts::{book_merge, chat_suggest, csv, duplicates, merge, people, vcard};

/// An account's address books, the writes to a contact's book, Google
/// Contacts, the contact form's and agents' saves and the lookups
/// (rave-sync), at their old paths.
pub use rave_sync::contacts::{address_books, books, google, lookup, write};
