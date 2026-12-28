//! Tasks: lists of Rave's own, CalDAV task lists (VTODO) of calendar &
//! contacts accounts, and Google Tasks lists, in one view (docs/tasks.md).
//!
//! What stands alone is `rave-tasks` (crates/tasks), re-exported here at its
//! old paths: the VTODOs, the store, boards and their order, labels and
//! links, the shared boards' projection and outbox, comments, what others
//! changed, the digests, the activity log and the webhooks' notes, and
//! creating, changing, moving and deleting a task in whichever kind of list
//! it is. Google Tasks lists ([`google`], rave-tasks' `GoogleTasksApi`) and
//! CalDAV task lists (`CalDavTasks`) are `rave-sync`'s (crates/sync,
//! `tasks::{google, caldav}`), re-exported here; [`install_backends`]
//! installs both from `hosts::install_all`.
//!
//! Tasks, boards and comments as the web and AI agents change and read them,
//! with the API's errors ([`ops`]), and the routes are `rave-boards`
//! (crates/boards, #241), re-exported at their old paths; [`BoardsHost`] is
//! the server's side of it (installed by `hosts::install_all`).

pub use rave_tasks::*;

/// Google Tasks lists (rave-sync), at their old path; [`install_backends`]
/// installs them and CalDAV's as rave-tasks' backends.
pub use rave_sync::tasks::{google, install_backends};
pub use rave_boards::ops;

use futures::future::BoxFuture;

use crate::db;

/// The server's side of rave-boards (installed by `hosts::install_all`): who
/// may read a mail folder, Google, the event bus, the chat routes' log.
pub(crate) struct BoardsHost;

impl rave_boards::host::BoardsHost for BoardsHost {
    fn may_read(&self, session: &crate::auth::session::SessionState, folder: &str) -> Result<(), crate::error::AppError> {
        crate::messages::may_read(session, folder)
    }

    fn google_sync_soon(&self, pool: &std::sync::Arc<db::pool::DbPoolManager>, user: &str) {
        if let Some(g) = crate::calendar::google::global() {
            g.sync_soon(std::sync::Arc::clone(pool), user);
        }
    }

    fn google(&self) -> Option<Box<dyn rave_boards::host::GoogleSwitch>> {
        crate::calendar::google::global().map(|g| Box::new(google::GoogleTasks::new(g)) as Box<dyn rave_boards::host::GoogleSwitch>)
    }

    fn google_view(&self, conn: &rusqlite::Connection, account: i64) -> db::DbResult<google::GoogleTasksView> {
        google::view(conn, account)
    }

    fn board_seen<'a>(&'a self, extensions: &'a axum::http::Extensions, user: &'a str, list_id: i64) -> BoxFuture<'a, ()> {
        use crate::realtime::events::{EventBus, MailEvent};
        Box::pin(async move {
            if let Some(bus) = extensions.get::<std::sync::Arc<EventBus>>() {
                bus.publish(user, MailEvent::BoardUpdate { list_id, kind: "seen".into(), cards: Vec::new(), by: None, column: None, title: None, joined: false }).await;
            }
        })
    }

    fn slow_requests(&self, matched: Option<axum::extract::MatchedPath>, req: axum::extract::Request, next: axum::middleware::Next) -> BoxFuture<'static, axum::response::Response> {
        #[cfg(feature = "matrix")]
        {
            Box::pin(crate::matrix::timing::slow_requests(matched, req, next))
        }
        #[cfg(not(feature = "matrix"))]
        {
            let _ = matched;
            Box::pin(next.run(req))
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "digest_tests.rs"]
mod digest_tests;
