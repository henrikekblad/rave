//! The task boards' code that is not the server's own (#241): the tasks'
//! and boards' operations with the API's errors as the web and AI agents
//! use them ([`ops`]), their routes ([`web`]: `/api/tasks`), and, with chat
//! (feature `matrix`), the board rooms: waking the workers, power levels,
//! making a room and reading its state ([`rooms`]), the cards' comment
//! threads ([`threads`]), a board's activity log ([`activity`]) and the
//! board worker with what it does live ([`worker`]: the events of the
//! board rooms, sending the outbox, the comments' counts, the users'
//! notifications in Rave and by push, the bundles of a board's changes).
//!
//! The server re-exports these at their old paths (`crate::tasks::ops`,
//! `crate::routes::{tasks, task_marks, task_comments, task_seen, boards}`,
//! `crate::matrix::boards`), starts a worker per chat client
//! (`ChatHost::spawn_boards`: [`worker::spawn`]) and installs its side
//! ([`host::BoardsHost`]: who may read a mail folder, Google Tasks, the
//! event bus, the chat routes' slow-request log). The CalDAV and Google
//! sync of task lists (rave-sync's `tasks::caldav`, `tasks::google`), the
//! MCP tools (rave-mcp) and the GitHub sync are elsewhere; the data layer
//! is rave-tasks, the pushes rave-push.
//!
//! The moved code is as it was: the modules below name the crates at the
//! server's paths.

/// The per-user database (rave-db), as `crate::db` like in the server.
pub(crate) use rave_db as db;
/// The API's errors, route registration and folder ids (rave-core), as in the server.
pub(crate) use rave_core::{error, folder_cipher, routes};
/// The usage counters (rave-db), as `crate::internal_stats` like in the server.
pub(crate) use rave_db::internal_stats;

/// The event bus (rave-core), as `crate::realtime::events` like in the server.
#[cfg(feature = "matrix")]
pub(crate) mod realtime {
    pub(crate) use rave_core::events;
}
/// Web Push and the pushes' texts (rave-push), as in the server.
#[cfg(feature = "matrix")]
pub(crate) use rave_push::{push_text, web_push};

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
#[cfg(feature = "matrix")]
pub mod worker;

/// The cargo features this crate has code behind, and whether this build
/// has them: the server's test `crate_features_match` checks they follow
/// its own (a feature not forwarded compiles that code out silently).
pub const FEATURES: &[(&str, bool)] = &[("matrix", cfg!(feature = "matrix")), ("ocr", cfg!(feature = "ocr"))];
