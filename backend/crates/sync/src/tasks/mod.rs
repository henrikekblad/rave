//! CalDAV task lists (VTODO) of a CalDAV account ([`caldav`]), and the
//! accounts as the backend rave-tasks writes such lists through. The server
//! re-exports [`caldav`] as `crate::tasks::caldav` and installs the backends.

pub mod caldav;

/// The tasks (rave-tasks), as `crate::tasks` like in the server.
pub(crate) use rave_tasks::*;

use futures::future::BoxFuture;

use crate::calendar::caldav_accounts::CalDavAccounts;
use store::{ListTarget, RemoteRef, Stored};
use vtodo::Patch;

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
