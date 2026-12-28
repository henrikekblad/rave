//! The routes of calendar subscriptions ([`calendar_subscriptions`]:
//! `/api/calendar/subscriptions`) and CalDAV accounts ([`calendar_caldav`]:
//! `/api/calendar/caldav`, with their address books and task lists). Each is
//! a routes module as in the server (`pub fn routes() -> Routes`), which the
//! server merges in `app_routes` and re-exports at its old
//! `crate::routes::` path.

pub mod calendar_caldav;
pub mod calendar_subscriptions;
