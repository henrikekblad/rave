//! The calendar's routes ([`calendar`]: `/api/calendar` — events,
//! calendars, sharing, held invitations, settings, meeting templates;
//! [`booking`]: booking pages, share links, My bookings and their public
//! side; [`polls`]: meeting polls and their public side). Routes modules as in the server (`pub fn routes() -> Routes`),
//! which the server merges in `app_routes` and re-exports at their old
//! `crate::routes::{calendar, booking}` paths.

pub mod booking;
pub mod calendar;
pub mod polls;
