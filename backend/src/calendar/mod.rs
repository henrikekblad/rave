//! Rave's calendar: rave-calendar-app (crates/calendar-app), at its old
//! paths (events, scheduling, sharing, invitations, reminders, free/busy,
//! the refusals, and the rave-calendar and rave-sync modules it re-exports).
//! The server keeps what calls into the mail side ([`host`]).

/// The guarded HTTP client for calendar sources (rave-core), at its old path.
pub use rave_core::http;
pub use rave_calendar_app::calendar::*;

pub mod host;
