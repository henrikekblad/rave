//! The task boards' code that is not the server's own (#241): with chat
//! (feature `matrix`), the board rooms' side that needs no worker: waking
//! the workers, power levels, making a room and reading its state
//! ([`rooms`]), the cards' comment threads ([`threads`]) and a board's
//! activity log ([`activity`]).
//!
//! The server re-exports these at their old paths
//! (`crate::matrix::{boards, board_comments, board_activity}`). The board
//! worker and what it does live (the event bus, Web Push, the digests'
//! bundles) stay in the server; the data layer is rave-tasks.
//!
//! The moved code is as it was: the modules below name the crates at the
//! server's paths.

/// The per-user database (rave-db), as `crate::db` like in the server.
#[cfg(feature = "matrix")]
pub(crate) use rave_db as db;
/// The API's errors (rave-core), as in the server.
#[cfg(feature = "matrix")]
pub(crate) use rave_core::error;

/// The tasks (rave-tasks), as `crate::tasks` like in the server.
#[cfg(feature = "matrix")]
pub(crate) mod tasks {
    pub use rave_tasks::*;
}

/// The calendar's text (rave-calendar), as `crate::calendar` like in the server.
#[cfg(feature = "matrix")]
pub(crate) mod calendar {
    pub use rave_calendar::ics;
}

/// Chat (rave-chat), as `crate::matrix` like in the server.
#[cfg(feature = "matrix")]
pub(crate) mod matrix {
    pub use rave_chat::*;
}

#[cfg(feature = "matrix")]
pub mod activity;
#[cfg(feature = "matrix")]
pub mod rooms;
#[cfg(feature = "matrix")]
pub mod threads;
