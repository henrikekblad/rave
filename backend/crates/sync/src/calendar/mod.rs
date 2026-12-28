//! Other servers' calendars: CalDAV ([`caldav`]) and the accounts that keep
//! their calendars in step ([`caldav_accounts`], with their events changed
//! through [`caldav_accounts::edit`]), and ICS subscriptions
//! ([`subscriptions`]). The server re-exports them as `crate::calendar::*`.

pub mod caldav;
pub mod caldav_accounts;
pub mod errors;
pub mod google;
pub mod graph;
pub mod graph_accounts;
pub mod subscriptions;

/// The guarded HTTP client for calendar sources (rave-core), as `crate::calendar::http` like in the server.
pub(crate) use rave_core::http;
/// iCalendar read and edited, feeds and the remote events' store (rave-calendar), as in the server.
pub(crate) use rave_calendar::{feed, ical_edit, ics, safe_link, store, tz};
