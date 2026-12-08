//! Contacts from CardDAV address books (of calendar & contacts accounts).
//!
//! - [`carddav`]: the protocol, finding address books and reading and writing vCards.
//! - [`vcard`]: what Rave reads of a vCard, surgical edits and new cards.
//! - [`address_books`]: an account's books, their sync and the contacts made
//!   from them (the account itself is `calendar::caldav_accounts`).
//!
//! Contacts themselves are stored by `db::contacts`.

pub mod address_books;
pub mod carddav;
pub mod vcard;
