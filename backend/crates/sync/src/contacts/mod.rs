//! Address books at other servers: CardDAV ([`carddav`]) and a CalDAV
//! account's books with the contacts made from them ([`address_books`]),
//! which are rave-contacts' `DavBooks`.
//! The server re-exports them as `crate::contacts::*`.

pub mod address_books;
mod books;
pub mod carddav;

/// A fake CardDAV server, for this crate's tests and the server's.
#[cfg(any(test, feature = "test-support"))]
pub mod fake_carddav;

/// vCards (rave-contacts), as `crate::contacts::vcard` like in the server.
pub(crate) use rave_contacts::vcard;
/// Linked people and duplicates (rave-contacts), for the tests, as in the server.
#[cfg(test)]
pub(crate) use rave_contacts::{duplicates, people};
