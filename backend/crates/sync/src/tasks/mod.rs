//! CalDAV task lists (VTODO) of a CalDAV account ([`caldav`]) and Google
//! Tasks lists of a Google account ([`google`]), and both as the backends
//! rave-tasks writes such lists through ([`install_backends`], called from
//! the server's `hosts::install_all`). The server re-exports [`google`] as
//! `crate::tasks::google`.

pub mod caldav;
pub mod google;

/// The tasks (rave-tasks), as `crate::tasks` like in the server.
pub(crate) use rave_tasks::*;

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

/// The CalDAV accounts and Google, as they are set up.
fn backends() -> Backends<'static> {
    Backends {
        caldav: crate::calendar::caldav_accounts::global().map(|a| a.as_ref() as &dyn CalDavTasks),
        google: crate::calendar::google::global().map(|g| Box::new(google::GoogleTasks::new(g)) as Box<dyn GoogleTasksApi>),
    }
}

/// `Backends::global` from now on finds the CalDAV accounts and Google,
/// whichever is set up (the server's `hosts::install_all`).
pub fn install_backends() {
    rave_tasks::set_backends(backends);
}

/// Google Tasks switched on and off, as `tasks::google` does (rave-boards' routes).
impl GoogleSwitch for google::GoogleTasks<'static> {
    fn set_enabled<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, account: i64, on: bool, keep: bool) -> BoxFuture<'a, Result<bool, TaskError>> {
        Box::pin(google::GoogleTasks::set_enabled(self, pool, user, account, on, keep))
    }

    fn set_list<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, account: i64, list: i64, on: bool, keep: bool) -> BoxFuture<'a, Result<bool, TaskError>> {
        Box::pin(google::GoogleTasks::set_list(self, pool, user, account, list, on, keep))
    }
}
