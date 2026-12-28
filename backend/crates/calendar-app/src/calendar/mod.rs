//! Rave's calendar: events wherever their calendar is ([`events`]), the
//! guests' invitations and answers ([`scheduling`], [`invite`]), calendars
//! shared between users ([`sharing`]), free and busy time ([`freebusy`]),
//! reminders ([`reminders`]) and the refusals as API errors ([`errors`]).
//! The server re-exports this module at its old path (`crate::calendar`).

pub mod errors;
pub mod events;
pub mod freebusy;
pub mod invite;
pub mod reminders;
pub mod scheduling;
pub mod sharing;
/// Other calendars' events through the `remote_events` view (rave-calendar), at its old path.
pub use rave_calendar::store;

// The iCalendar reading and editing, time zones, .ics files, and
// what an event's link may be: rave-calendar (crates/calendar), at their old paths.
pub use rave_calendar::{ical_edit, ics, safe_link, tz};

// CalDAV, Google and Microsoft accounts and ICS subscriptions: rave-sync
// (crates/sync), at their old paths.
pub use rave_sync::calendar::{caldav_accounts, google, graph_accounts, subscriptions};

/// Tells the user's open Rave (every device) that own calendars changed,
/// and every member of those of them shared with others: the calendar view
/// loads again at once.
pub async fn notify(services: &rave_app::Services, user_hash: &str, changed: Option<i64>, also: Option<i64>) {
    let calendars: Vec<i64> = changed.into_iter().chain(also).collect();
    crate::calendar::sharing::changed(&crate::calendar::sharing::Env::of(services), &services.event_bus, user_hash, &calendars, &[]).await;
}

/// Old entries of the calendars' change log go (best effort).
pub fn prune_changes(conn: &rusqlite::Connection) {
    if let Err(e) = crate::db::calendars::prune_changes(conn, chrono::Utc::now().timestamp()) {
        tracing::debug!(error = %e, "Pruning the calendar change log failed");
    }
}
