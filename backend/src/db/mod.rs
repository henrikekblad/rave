//! The databases: rave-db (`crates/db`, docs/development.md "Backend
//! layout"), re-exported here so `crate::db::…` paths stay as they were, and
//! the tables whose queries need the server's own code: the calendar's (the
//! iCalendar reader expands a series' RDATEs) and the tag and bulk jobs'
//! (their undo reads the job plans).

pub use rave_db::*;

pub mod calendar;
pub mod calendar_series;
pub mod calendars;
pub mod tag_jobs;
