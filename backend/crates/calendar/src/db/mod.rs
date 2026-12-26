//! The calendar's tables: events (`calendar`), recurring series and their
//! occurrences (`calendar_series`), and Rave's own calendars (`calendars`).
//! rave-db is re-exported here, so the queries reach the pool and the write
//! transactions as `crate::db::…`, as they did in the server.

pub use rave_db::*;

pub mod calendar;
pub mod calendar_series;
pub mod calendars;
