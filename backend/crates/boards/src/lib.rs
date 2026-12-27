//! The task boards' code that is not the server's own (#241): the tasks'
//! and boards' operations with the API's errors as the web and AI agents
//! use them ([`ops`]), their routes ([`web`]: `/api/tasks`), and, with chat
//! (feature `matrix`), the board rooms' side that needs no worker: waking
//! the workers, power levels, making a room and reading its state
//! ([`rooms`]), the cards' comment threads ([`threads`]) and a board's
//! activity log ([`activity`]).
//!
//! The server re-exports these at their old paths (`crate::tasks::ops`,
//! `crate::routes::{tasks, task_marks, task_comments, task_seen, boards}`,
//! `crate::matrix::{boards, board_comments, board_activity}`) and installs
//! its side ([`host::BoardsHost`]: who may read a mail folder, Google
//! Tasks, the event bus, the chat routes' slow-request log). The CalDAV and
//! Google sync of task lists (the server's `tasks::caldav`, `tasks::google`:
//! methods of its CalDAV accounts and Google client), the board worker and
//! what it does live (the event bus, Web Push, the digests' bundles), the
//! MCP tools and the GitHub sync stay in the server; the data layer is
//! rave-tasks.
//!
//! The moved code is as it was: the modules below name the crates at the
//! server's paths.

/// The per-user database (rave-db), as `crate::db` like in the server.
pub(crate) use rave_db as db;
/// The API's errors, route registration and folder ids (rave-core), as in the server.
pub(crate) use rave_core::{error, folder_cipher, routes};
/// The usage counters (rave-db), as `crate::internal_stats` like in the server.
pub(crate) use rave_db::internal_stats;

/// The signed-in session (rave-core), as `crate::auth::session` like in the server.
pub(crate) mod auth {
    pub(crate) use rave_core::session;
}

/// The tasks (rave-tasks) with [`ops`], as `crate::tasks` like in the server.
pub(crate) mod tasks {
    pub use crate::ops;
    pub use rave_tasks::*;
}

/// The calendar's text and fetch errors (rave-calendar), as `crate::calendar` like in the server.
pub(crate) mod calendar {
    pub use rave_calendar::ics;
    pub mod http {
        pub use rave_calendar::codes;
        #[cfg(test)]
        pub use rave_calendar::fail::FetchFail;
    }
}

/// Chat (rave-chat) with the board rooms' modules here, as `crate::matrix` like in the server.
#[cfg(feature = "matrix")]
pub(crate) mod matrix {
    pub use crate::activity as board_activity;
    pub use crate::rooms as boards;
    pub use crate::threads as board_comments;
    pub use rave_chat::*;
}

#[cfg(feature = "matrix")]
pub mod activity;
pub mod host;
pub mod ops;
#[cfg(feature = "matrix")]
pub mod rooms;
#[cfg(feature = "matrix")]
pub mod threads;
pub mod web;

/// The cargo features this crate has code behind, and whether this build
/// has them: the server's test `crate_features_match` checks they follow
/// its own (a feature not forwarded compiles that code out silently).
pub const FEATURES: &[(&str, bool)] = &[("matrix", cfg!(feature = "matrix"))];
