//! Calendars, address books and task lists at other servers (#241): what
//! keeps them in step with Rave, and their routes.
//!
//! - [`dav`]: WebDAV for the CalDAV and CardDAV clients (credentials pinned
//!   to the account's origins, Basic and Digest, the XML), with
//!   [`dav::collection`] for a collection's listings, multigets and writes.
//! - [`calendar`]: CalDAV ([`calendar::caldav`]), CalDAV accounts and their
//!   calendars' sync and edits ([`calendar::caldav_accounts`]), and ICS
//!   subscriptions ([`calendar::subscriptions`]).
//! - [`contacts`]: CardDAV ([`contacts::carddav`]) and an account's address
//!   books with the contacts made from them ([`contacts::address_books`]).
//! - [`tasks`]: CalDAV task lists ([`tasks::caldav`]); the accounts are the
//!   `CalDavTasks` backend of rave-tasks.
//! - [`web`]: the routes of subscriptions and CalDAV accounts.
//!
//! The server re-exports what its code uses at the old paths (`crate::dav`,
//! `crate::calendar::{caldav_accounts, subscriptions}`,
//! `crate::contacts::address_books`, `crate::routes::{calendar_subscriptions,
//! calendar_caldav}`, merged in `app_routes`), starts the two services (`subscriptions::init`,
//! `caldav_accounts::init`) and installs the task backends. Google and
//! Microsoft accounts stay in the server for now. The moved code is as it
//! was: the modules below name the crates at the server's paths.

pub mod calendar;
pub mod contacts;
pub mod dav;
pub mod tasks;
pub mod web;

/// The configuration (rave-core), as in the server.
pub(crate) use rave_core::config;
/// Sealed secrets (rave-core), as in the server.
pub(crate) use rave_core::secret_box;
/// The per-user databases (rave-db) and the calendar's tables
/// (rave-calendar), as `crate::db` like in the server.
pub(crate) mod db {
    pub use rave_calendar::db::{calendar, calendar_series};
    pub use rave_db::*;
}

/// The API's errors (rave-core), as `crate::error` like in the server.
pub(crate) use rave_core::error;
/// Route registration (rave-core), as `crate::routes` like in the server.
pub(crate) use rave_core::routes;

/// The signed-in session (rave-core) and, for the tests, the user's data
/// directory (rave-db), as `crate::auth::*` like in the server.
pub(crate) mod auth {
    pub(crate) use rave_core::session;
    #[cfg(test)]
    pub(crate) use rave_db::user_data;
}
