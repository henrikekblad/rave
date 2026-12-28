//! The calendar's routes ([`calendar`]: `/api/calendar` — events,
//! calendars, sharing, held invitations, settings, meeting templates). A
//! routes module as in the server (`pub fn routes() -> Routes`), which the
//! server merges in `app_routes` and re-exports at its old
//! `crate::routes::calendar` path.

pub mod calendar;
