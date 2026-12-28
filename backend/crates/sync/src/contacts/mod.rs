//! Address books at other servers: CardDAV ([`carddav`]) and a CalDAV
//! account's books with the contacts made from them ([`address_books`]),
//! which are rave-contacts' `DavBooks`.
//! The server re-exports them as `crate::contacts::*`.

pub mod address_books;
pub mod books;
pub mod carddav;
pub mod google;
pub mod lookup;
pub mod write;

/// A fake CardDAV server, for this crate's tests.
#[cfg(test)]
pub mod fake_carddav;

/// vCards (rave-contacts), as `crate::contacts::vcard` like in the server.
pub(crate) use rave_contacts::vcard;
/// Linked people (rave-contacts), as `crate::contacts::people` like in the server.
pub(crate) use rave_contacts::people;
/// Duplicates, merges and links between books (rave-contacts), for the tests, as in the server.
#[cfg(test)]
pub(crate) use rave_contacts::{book_merge, duplicates, merge};

/// Linking with writes to the books, against the fakes of a CardDAV server
/// and of Google's People API.
#[cfg(test)]
#[path = "book_merge_tests.rs"]
mod book_merge_tests;
