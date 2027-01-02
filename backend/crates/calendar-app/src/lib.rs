//! Rave's calendar as a feature (#241): events wherever their calendar is,
//! the guests' invitations and answers, calendars shared between users,
//! free and busy time, reminders, and the calendar's routes.
//!
//! - [`calendar`]: events ([`calendar::events`]: Rave's own calendars, a
//!   calendar another user shares, Google, Microsoft and CalDAV), the
//!   scheduling of invitations ([`calendar::scheduling`]: planned, queued in
//!   the outbox, held for a sign-in, deferred, the answers that come back),
//!   invitations in mail ([`calendar::invite`]), sharing
//!   ([`calendar::sharing`]), free/busy ([`calendar::freebusy`]), reminders
//!   pushed ([`calendar::reminders`]) and the refusals as API errors
//!   ([`calendar::errors`]).
//! - [`booking`]: booking pages and calendar share links (#263): pages,
//!   slots, bookings and their mails, the limits per page and address.
//! - [`polls`]: meeting polls (#328): proposed times, answers, picking the
//!   time (by the organiser or by itself), and the sweep of reminders,
//!   deadlines and old polls ([`polls::sweep::spawn`], started by `main`).
//! - [`caldav_server`]: Rave as a CalDAV server (#15) for phones and
//!   desktop calendar apps, below `/dav/principals/` and `/dav/calendars/`
//!   ([`caldav_server::handle`]), and `/.well-known/caldav`
//!   ([`caldav_server::well_known`]); the server's `/dav` dispatcher checks
//!   the app password and calls in. A meeting a client writes is sent with
//!   the user's kept login (`rave_app::Services::logins`).
//! - [`web`]: the routes of `/api/calendar` ([`web::calendar`]) and of
//!   booking pages, share links and My bookings, with their public side
//!   ([`web::booking`]), and of meeting polls ([`web::polls`]).
//! - [`letter`]: the layout of the mails to people about a time (a
//!   booking's booker): plain text with an HTML part that says the same.
//! - [`mail_text`]: the texts of the mails to bookers, their guests and
//!   the people in a poll, in the language they used on the page (else
//!   the owner's), one catalog per interface language.
//! - [`host`]: what the calendar needs of the server ([`host::CalendarHost`]:
//!   an answer mailed to the organizer). Mail queued in the outbox rings the
//!   user's outbox worker through `rave_app::Services::outbox`; mail sent
//!   for a booking page's owner uses their login from
//!   `rave_app::Services::logins`.
//!
//! The server re-exports these at their old paths (`crate::calendar`,
//! `crate::booking`, `crate::caldav_server`,
//! `crate::routes::{calendar, booking}`, merged in
//! `app_routes`), installs the host
//! (`hosts::install_all`) and starts what runs in the background
//! (`calendar::scheduling::configure`, `scheduling::shared::set_env`,
//! `calendar::reminders::spawn`). Feature functions take
//! [`rave_app::Services`] (the server passes `AppServices::base()`). The
//! moved code is as it was: the modules below name the crates at the
//! server's paths.

pub mod booking;
pub mod caldav_server;
pub mod calendar;
pub mod host;
pub mod letter;
pub mod mail_text;
pub mod polls;
pub mod web;

/// The cargo features this crate has code behind, and whether this build
/// has them (the server's `crate_features_match` compares them with its own).
pub const FEATURES: &[(&str, bool)] = &[("matrix", cfg!(feature = "matrix")), ("ocr", cfg!(feature = "ocr"))];

/// The per-user databases (rave-db) and the calendar's tables
/// (rave-calendar), as `crate::db` like in the server.
pub(crate) mod db {
    pub use rave_calendar::db::{calendar, calendar_series, calendars};
    pub use rave_db::*;
}

/// The API's errors (rave-core), as `crate::error` like in the server.
pub(crate) use rave_core::error;
/// Route registration (rave-core), as `crate::routes` like in the server.
pub(crate) use rave_core::routes;
/// The user's activity log (rave-fetch), as `crate::activity_log` like in the server.
pub(crate) use rave_fetch::activity_log;

/// The signed-in session and app passwords (rave-core), as
/// `crate::auth::{session, app_tokens}` like in the server.
pub(crate) mod auth {
    pub(crate) use rave_core::{app_tokens, session};
}

/// The configuration (rave-core), as `crate::config` like in the server.
pub(crate) use rave_core::config;
/// WebDAV's XML and namespaces (rave-sync), as `crate::dav` like in the server.
pub(crate) use rave_sync::dav;
/// WebDAV paths and XML (rave-files), as `crate::webdav` like in the server.
pub(crate) use rave_files::webdav;
