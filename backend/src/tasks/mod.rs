//! Tasks: lists of Rave's own, CalDAV task lists (VTODO) of calendar &
//! contacts accounts, and Google Tasks lists, in one view (docs/tasks.md).
//!
//! What stands alone is `rave-tasks` (crates/tasks), re-exported here at its
//! old paths: the VTODOs, the store, boards and their order, labels and
//! links, the shared boards' projection and outbox, comments, what others
//! changed, the digests, the activity log and the webhooks' notes, and
//! creating, changing, moving and deleting a task in whichever kind of list
//! it is. The server keeps:
//!
//! - [`caldav`], [`google`]: the two kinds of synced lists, which the crate
//!   writes through (`CalDavTasks`, `GoogleTasksApi`, installed by
//!   [`install_backends`] from `hosts::install_all`).
//!
//! Tasks, boards and comments as the web and AI agents change and read them,
//! with the API's errors ([`ops`]), and the routes are `rave-boards`
//! (crates/boards, #241), re-exported at their old paths; [`BoardsHost`] is
//! the server's side of it (installed by `hosts::install_all`).

pub use rave_tasks::*;

pub mod caldav;
pub mod google;
pub use rave_boards::ops;

use futures::future::BoxFuture;

use crate::calendar::caldav_accounts::CalDavAccounts;
use crate::db;
use store::{ListTarget, RemoteRef, Stored};
use vtodo::{Patch, Todo};

/// The CalDAV accounts' task lists, written as `tasks::caldav` does.
impl CalDavTasks for CalDavAccounts {
    fn put_new_task<'a>(&'a self, user: &'a str, list: &'a ListTarget, raw: &'a str) -> BoxFuture<'a, Result<(RemoteRef, String), TaskError>> {
        Box::pin(CalDavAccounts::put_new_task(self, user, list, raw))
    }

    fn update_task<'a>(&'a self, user: &'a str, s: &'a Stored, patch: &'a Patch, zone: chrono_tz::Tz) -> BoxFuture<'a, Result<(RemoteRef, String), TaskError>> {
        Box::pin(CalDavAccounts::update_task(self, user, s, patch, zone))
    }

    fn delete_task<'a>(&'a self, user: &'a str, s: &'a Stored) -> BoxFuture<'a, Result<(), TaskError>> {
        Box::pin(CalDavAccounts::delete_task(self, user, s))
    }
}

/// Google Tasks, written as `tasks::google` does.
impl GoogleTasksApi for google::GoogleTasks<'_> {
    fn create<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, account: i64, list: &'a str, todo: &'a Todo) -> BoxFuture<'a, Result<(RemoteRef, String, Todo, String), TaskError>> {
        Box::pin(google::GoogleTasks::create(self, pool, user, account, list, todo))
    }

    fn update<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, s: &'a Stored, patch: &'a Patch) -> BoxFuture<'a, Result<(RemoteRef, String, Todo, String), TaskError>> {
        Box::pin(google::GoogleTasks::update(self, pool, user, s, patch))
    }

    fn delete<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, s: &'a Stored) -> BoxFuture<'a, Result<(), TaskError>> {
        Box::pin(google::GoogleTasks::delete(self, pool, user, s))
    }
}

/// The server's CalDAV accounts and Google, as they are set up.
fn backends() -> Backends<'static> {
    Backends {
        caldav: crate::calendar::caldav_accounts::global().map(|a| a.as_ref() as &dyn CalDavTasks),
        google: crate::calendar::google::global().map(|g| Box::new(google::GoogleTasks::new(g)) as Box<dyn GoogleTasksApi>),
    }
}

/// `Backends::global` from now on finds the server's CalDAV accounts and
/// Google, whichever is set up (`hosts::install_all`).
pub fn install_backends() {
    rave_tasks::set_backends(backends);
}

/// Google Tasks switched on and off, as `tasks::google` does (rave-boards' routes).
impl rave_boards::host::GoogleSwitch for google::GoogleTasks<'static> {
    fn set_enabled<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, account: i64, on: bool, keep: bool) -> BoxFuture<'a, Result<bool, TaskError>> {
        Box::pin(google::GoogleTasks::set_enabled(self, pool, user, account, on, keep))
    }

    fn set_list<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, account: i64, list: i64, on: bool, keep: bool) -> BoxFuture<'a, Result<bool, TaskError>> {
        Box::pin(google::GoogleTasks::set_list(self, pool, user, account, list, on, keep))
    }
}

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
