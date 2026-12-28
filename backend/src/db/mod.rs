//! The databases: rave-db (`crates/db`, docs/development.md "Backend
//! layout") and the calendar's tables, in rave-calendar (`crates/calendar`)
//! with the iCalendar code that reads a series' RDATEs, re-exported here so
//! `crate::db::…` paths stay as they were; and the tag and bulk jobs' tables,
//! whose undo reads the job plans of the server.

pub use rave_db::*;

pub use rave_calendar::db::{calendar, calendars};
#[cfg(test)]
pub use rave_calendar::db::calendar_series;

pub mod tag_jobs;

/// RDATE occurrences across the CalDAV store, reminders and free/busy.
#[cfg(test)]
mod calendar_rdate_tests;
