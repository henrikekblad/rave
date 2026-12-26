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
//!   [`install_backends`]).
//! - [`ops`]: tasks, boards and comments as the web and AI agents change and
//!   read them, with the API's errors.

pub use rave_tasks::*;

pub mod caldav;
pub mod google;
pub mod ops;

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
/// Google (called where either is set up).
pub fn install_backends() {
    rave_tasks::set_backends(backends);
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "digest_tests.rs"]
mod digest_tests;
