//! Calendars, address books and task lists at other servers (#241): what
//! keeps them in step with Rave, and their routes.
//!
//! - [`dav`]: WebDAV for the CalDAV and CardDAV clients (credentials pinned
//!   to the account's origins, Basic and Digest, the XML), with
//!   [`dav::collection`] for a collection's listings, multigets and writes.
//! - [`calendar`]: CalDAV ([`calendar::caldav`]), CalDAV accounts and their
//!   calendars' sync and edits ([`calendar::caldav_accounts`]), ICS
//!   subscriptions ([`calendar::subscriptions`]), Google accounts and their
//!   calendars ([`calendar::google`]), Microsoft calendars through Graph
//!   ([`calendar::graph`], [`calendar::graph_accounts`]), and an account's
//!   refusals as API errors ([`calendar::errors`]).
//! - [`contacts`]: CardDAV ([`contacts::carddav`]), an account's address
//!   books with the contacts made from them ([`contacts::address_books`]),
//!   Google Contacts ([`contacts::google`]), the writes to a contact's book
//!   ([`contacts::books`]), the contact form's and agents' saves
//!   ([`contacts::write`]) and the lookups ([`contacts::lookup`]).
//! - [`tasks`]: CalDAV task lists ([`tasks::caldav`]) and Google Tasks
//!   ([`tasks::google`]), the backends rave-tasks writes such lists through
//!   ([`tasks::install_backends`]).
//! - [`web`]: the routes of subscriptions, CalDAV accounts and Microsoft
//!   calendars.
//!
//! The server re-exports what its code uses at the old paths (`crate::dav`,
//! `crate::calendar::{caldav_accounts, subscriptions, google, graph_accounts}`,
//! `crate::contacts::{address_books, books, google, write, lookup}`,
//! `crate::tasks::google`, `crate::routes::{calendar_subscriptions,
//! calendar_caldav, calendar_graph}`, merged in `app_routes`), starts the
//! services (`subscriptions::init`, `caldav_accounts::init`, `google::init`,
//! `graph_accounts::init`) and installs the task backends. Google's OAuth
//! callback (`routes::google_calendar`) stays in the server: it shares the
//! fetch accounts' sign-in. The moved code is as it was: the modules below
//! name the crates at the server's paths.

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
    pub use rave_calendar::db::{calendar, calendar_series, calendars};
    pub use rave_db::*;
}

/// Fetch accounts and their OAuth sign-in (rave-fetch), as `crate::fetch` like in the server.
pub(crate) use rave_fetch as fetch;
/// The image proxy (rave-images), as `crate::image_proxy` like in the server.
pub(crate) use rave_images::image_proxy;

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
