//! Rave's tasks without the server around them (docs/tasks.md): lists of
//! Rave's own, CalDAV task lists (VTODO) of calendar & contacts accounts and
//! Google Tasks lists, in one view.
//!
//! - [`vtodo`]: reading and writing VTODOs line by line.
//! - [`store`]: the database (`task_lists`, `tasks`, V103), detaching.
//! - [`board`], [`order`]: a list shown as a Kanban board (columns, card order).
//! - [`marks`], [`links`]: a board's labels and milestones, links between cards.
//! - [`shared`]: a board shared through a Matrix room (lists of kind `matrix`),
//!   its projection and outbox; [`comments`], [`seen`], [`digest`],
//!   [`activity`]: comments, what others changed since the user looked, the
//!   bundled push of changes and the activity log, without Matrix.
//! - [`hooks`]: task changes noted for webhooks.
//! - [`dav`]: Rave's own lists and shared boards as CalDAV collections
//!   (rave-calendar-app's CalDAV server).
//! - This module: creating, changing, moving and deleting a task in
//!   whichever kind of list it is, and the three-way merge used when a
//!   server changed a task since Rave read it.
//!
//! Every task keeps its iCalendar object, so a task moves between kinds of
//! lists, and a synced list that goes away carries on as a list of Rave's own.
//!
//! The server re-exports these at their old paths (`crate::tasks::*`). The
//! CalDAV and Google sync (`tasks::caldav`, `tasks::google`) are rave-sync's,
//! the web's and agents' operations with the API's errors (`tasks::ops`), the
//! routes, the board rooms' side and their worker (`rooms`, `threads`,
//! `worker`) rave-boards', and the MCP tools rave-mcp's: synced lists are
//! written through [`CalDavTasks`] and [`GoogleTasksApi`] ([`set_backends`]),
//! webhooks hear of changes through [`hooks::set_toucher`] and the room's
//! writer through [`shared::set_waker`].

/// The per-user database (`rave-db`) and the calendar's tables
/// (`rave-calendar`), as `crate::db` like in the server.
pub(crate) mod db {
    pub use rave_calendar::db::calendar;
    pub use rave_db::*;
}

pub mod activity;
pub mod board;
/// The tasks API's error codes: rave-boards' `ops::codes` and the CalDAV
/// task lists' routes (rave-sync) answer with these.
pub mod codes {
    pub const CONFLICT: &str = "TASK_CONFLICT";
    pub const READ_ONLY: &str = "TASK_READ_ONLY";
    pub const GONE: &str = "TASK_GONE";
    pub const MAIL_GONE: &str = "TASK_MAIL_GONE";
    pub const LIST_REMOTE: &str = "TASK_LIST_REMOTE";
    pub const UNAVAILABLE: &str = "TASKS_UNAVAILABLE";
    pub const NEEDS_SCOPE: &str = "TASKS_NEEDS_SCOPE";
    pub const LIMIT: &str = "TASK_LIMIT";
    pub const SERVER: &str = "TASK_SERVER";
    /// The task server could not be reached (no connection, or no answer in time).
    pub const SERVER_UNREACHABLE: &str = "TASK_SERVER_UNREACHABLE";
    pub const DISCOVERY: &str = "TASKS_DISCOVERY";
}
pub mod comments;
pub mod dav;
pub mod digest;
pub mod hooks;
pub mod links;
pub mod marks;
pub mod order;
pub mod seen;
pub mod shared;
pub mod store;
pub mod vtodo;

use std::fmt;

use futures::future::BoxFuture;
use rave_calendar::fail::FetchFail;
use rave_db::DbError;
use store::{ListTarget, RemoteRef, Stored, TaskView};
use vtodo::{Patch, Todo};

/// Why a task was not written.
#[derive(Debug, Clone, PartialEq)]
pub enum TaskError {
    NotFound,
    /// A list the server does not let the user write to.
    ReadOnly,
    /// Changed on the server meanwhile, in a field the user changed too. The
    /// server's copy, when fetched, is stored by the caller.
    Conflict { fresh: Option<(RemoteRef, String)> },
    /// Gone on the server (removed here too).
    Gone,
    Invalid(String),
    /// CalDAV or Google is not set up on this server (or in demo mode).
    Unavailable,
    /// The Google grant lacks the Tasks scope.
    NeedsScope,
    /// Too many tasks in the list, or too much for the account.
    Limit,
    /// The CalDAV server failed or refused.
    Server(FetchFail),
    /// Google failed or refused.
    Google(String),
    Internal(String),
}

impl fmt::Display for TaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TaskError::Server(x) => write!(f, "{}", x.code),
            TaskError::Google(e) | TaskError::Internal(e) | TaskError::Invalid(e) => write!(f, "{e}"),
            other => write!(f, "{other:?}"),
        }
    }
}

impl From<FetchFail> for TaskError {
    fn from(f: FetchFail) -> Self {
        TaskError::Server(f)
    }
}

/// The database's error as the tasks' answer: a refusal keeps its meaning
/// (no such thing, input refused, [`store::check_limits`] over a limit),
/// anything else is [`TaskError::Internal`] with the logged text.
impl From<DbError> for TaskError {
    fn from(e: DbError) -> Self {
        match e {
            DbError::NotFound(_) => TaskError::NotFound,
            DbError::Invalid(m) => TaskError::Invalid(m.into_owned()),
            e if store::is_limit(&e) => TaskError::Limit,
            e => TaskError::Internal(e.to_string()),
        }
    }
}

impl From<rave_calendar::fail::EditError> for TaskError {
    fn from(e: rave_calendar::fail::EditError) -> Self {
        use rave_calendar::fail::EditError as E;
        match e {
            E::NotFound => TaskError::NotFound,
            E::ReadOnly | E::NotOrganizer => TaskError::ReadOnly,
            E::Conflict => TaskError::Conflict { fresh: None },
            E::Invalid(s) => TaskError::Invalid(s),
            E::Server(f) => TaskError::Server(f),
            E::Internal(s) => TaskError::Internal(s),
        }
    }
}

impl From<vtodo::ApplyError> for TaskError {
    fn from(e: vtodo::ApplyError) -> Self {
        match e {
            vtodo::ApplyError::Unreadable => TaskError::Invalid("The task's iCalendar object cannot be read".into()),
            vtodo::ApplyError::Invalid(f) => TaskError::Invalid(format!("Invalid {f}")),
            vtodo::ApplyError::TooLarge => TaskError::Limit,
        }
    }
}

/// The user's change applied to a server's newer copy, when the server
/// changed none of the fields the user changed (base: the copy the user
/// saw; fresh: the server's). `None`: both changed a field: a conflict.
pub fn three_way(base: &Todo, fresh: &Todo, patch: &Patch) -> Option<Patch> {
    let clash = |changed_by_server: bool, same_as_wanted: bool| changed_by_server && !same_as_wanted;
    if let Some(t) = &patch.title
        && clash(base.title != fresh.title, fresh.title == t.trim())
    {
        return None;
    }
    if let Some(n) = &patch.notes
        && clash(base.notes != fresh.notes, fresh.notes == n.trim())
    {
        return None;
    }
    if let Some(p) = patch.priority
        && clash(base.priority != fresh.priority, fresh.priority == p)
    {
        return None;
    }
    if let Some(c) = patch.completed
        && clash(base.completed != fresh.completed, fresh.completed == c)
    {
        return None;
    }
    if let Some(st) = &patch.status
        && clash(base.status != fresh.status, fresh.status.as_deref() == Some(st.as_str()))
    {
        return None;
    }
    if let Some(c) = &patch.column
        && clash(base.column != fresh.column, fresh.column == *c)
    {
        return None;
    }
    if patch.due.is_some() && base.due != fresh.due {
        return None;
    }
    if let Some(p) = &patch.parent_uid
        && clash(base.parent_uid != fresh.parent_uid, fresh.parent_uid == *p)
    {
        return None;
    }
    if let Some(c) = &patch.categories
        && clash(base.categories != fresh.categories, &fresh.categories == c)
    {
        return None;
    }
    if let Some(l) = &patch.links
        && clash(base.links != fresh.links, &fresh.links == l)
    {
        return None;
    }
    if patch.reminder_minutes.is_some() && (base.reminder_minutes != fresh.reminder_minutes || base.reminder_at != fresh.reminder_at) {
        return None;
    }
    Some(patch.clone())
}

/// [`TaskError::from`] a [`DbError`], for `map_err` (one error type for
/// the closures handed to `with_user_db`).
fn internal(e: DbError) -> TaskError {
    e.into()
}

async fn zone(pool: &db::pool::DbPoolManager, user: &str) -> chrono_tz::Tz {
    db::pool::with_user_db(pool, user, |c| Ok::<_, DbError>(vtodo::zone_or_utc(db::calendar::saved_time_zone(c).as_deref()))).await.unwrap_or(chrono_tz::UTC)
}

/// A CalDAV account's task lists, as the server writes them (its
/// `CalDavAccounts`).
pub trait CalDavTasks: Send + Sync {
    /// Write a new object into `list`: where it is and the object as stored.
    fn put_new_task<'a>(&'a self, user: &'a str, list: &'a ListTarget, raw: &'a str) -> BoxFuture<'a, Result<(RemoteRef, String), TaskError>>;
    /// Change a task on the server (three-way when the server changed it).
    fn update_task<'a>(&'a self, user: &'a str, s: &'a Stored, patch: &'a Patch, zone: chrono_tz::Tz) -> BoxFuture<'a, Result<(RemoteRef, String), TaskError>>;
    /// Remove a task on the server.
    fn delete_task<'a>(&'a self, user: &'a str, s: &'a Stored) -> BoxFuture<'a, Result<(), TaskError>>;
}

/// Google Tasks, as the server writes them (its `tasks::google::GoogleTasks`).
/// What a write returns: where it is, the object, what was read of it, its sort key.
pub trait GoogleTasksApi: Send + Sync {
    /// Create a task in Google list `list` of `account`.
    fn create<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, account: i64, list: &'a str, todo: &'a Todo) -> BoxFuture<'a, Result<(RemoteRef, String, Todo, String), TaskError>>;
    /// Change a task at Google.
    fn update<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, s: &'a Stored, patch: &'a Patch) -> BoxFuture<'a, Result<(RemoteRef, String, Todo, String), TaskError>>;
    /// Remove a task at Google.
    fn delete<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, s: &'a Stored) -> BoxFuture<'a, Result<(), TaskError>>;
}

/// A Google account's tasks as Settings shows them.
#[derive(Debug, Clone, Default, serde::Serialize, PartialEq)]
pub struct GoogleTasksView {
    pub enabled: bool,
    /// pending | ok | error | needs_scope (null while off)
    pub status: Option<String>,
    pub error: Option<String>,
    /// `api_disabled`: the Tasks API is not enabled in the Google Cloud
    /// project of Rave's OAuth client; `error_detail` is the console page
    /// that enables it. `sign_in`: Google refused the account's sign-in;
    /// signing in again fixes it. Read from `error` (no column of its own).
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
    pub last_ok_at: Option<i64>,
    pub lists: Vec<store::CardList>,
}

/// Google Tasks of a Google account switched on and off (rave-sync's
/// `tasks::google::GoogleTasks`; rave-boards' routes).
pub trait GoogleSwitch: Send + Sync {
    /// Google Tasks on or off for the account (`keep`: switched off, its
    /// tasks stay as a list of Rave's own). True: the account still needs
    /// the Tasks scope.
    fn set_enabled<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, account: i64, on: bool, keep: bool) -> BoxFuture<'a, Result<bool, TaskError>>;
    /// One of the account's task lists on or off. False: no such list.
    fn set_list<'a>(&'a self, pool: &'a db::pool::DbPoolManager, user: &'a str, account: i64, list: i64, on: bool, keep: bool) -> BoxFuture<'a, Result<bool, TaskError>>;
}

/// The services synced lists are written through (none in demo mode, or
/// when not set up).
pub struct Backends<'a> {
    pub caldav: Option<&'a dyn CalDavTasks>,
    pub google: Option<Box<dyn GoogleTasksApi + 'a>>,
}

static BACKENDS: std::sync::OnceLock<fn() -> Backends<'static>> = std::sync::OnceLock::new();

/// Set where [`Backends::global`] finds the server's CalDAV accounts and
/// Google (at start, with the server's other hosts; the function finds
/// whichever of them is set up when it is called).
pub fn set_backends(f: fn() -> Backends<'static>) {
    let _ = BACKENDS.set(f);
}

/// Whether [`set_backends`] was called (the server refuses to start
/// without it, `hosts::missing`).
pub fn backends_installed() -> bool {
    BACKENDS.get().is_some()
}

impl Backends<'static> {
    /// The server's, as [`set_backends`] gave them (none before).
    pub fn global() -> Self {
        BACKENDS.get().map(|f| f()).unwrap_or(Backends { caldav: None, google: None })
    }
}

impl Backends<'_> {
    fn caldav(&self) -> Result<&dyn CalDavTasks, TaskError> {
        self.caldav.ok_or(TaskError::Unavailable)
    }

    fn google(&self) -> Result<&dyn GoogleTasksApi, TaskError> {
        self.google.as_deref().ok_or(TaskError::Unavailable)
    }
}

async fn view(pool: &db::pool::DbPoolManager, user: &str, id: String) -> Result<TaskView, TaskError> {
    db::pool::with_user_db(pool, user, move |c| store::task(c, &id)).await.map_err(internal)?.ok_or(TaskError::NotFound)
}

/// Store a task after a write: under `id` (Rave's own) or by its href (synced).
/// A task as written: where it is, its object, what was read from it, its sort key.
struct Kept {
    at: RemoteRef,
    raw: String,
    todo: Todo,
    position: String,
}

fn kept(at: RemoteRef, raw: String, todo: Todo, position: String) -> Kept {
    Kept { at, raw, todo, position }
}

async fn keep(pool: &db::pool::DbPoolManager, user: &str, list: i64, id: Option<String>, k: Kept) -> Result<String, TaskError> {
    let Kept { at, raw, todo, position } = k;
    db::pool::with_user_db(pool, user, move |c| match id {
        Some(id) => store::put_task(c, &id, list, &at, &raw, &todo, &position).map(|_| id),
        None => {
            let tx = store::write_tx(c)?;
            let id = store::put_remote(&tx, list, &at, &raw, &todo, &position)?;
            store::check_limits(&tx, list, "local", None)?;
            tx.commit()?;
            Ok(id)
        }
    })
    .await
    .map_err(internal)
}

/// Write a new object into a list. Returns the task's Rave id.
/// `assignees`: on a shared board, who the new card is assigned to (in its
/// first event); ignored elsewhere.
async fn write_new(b: &Backends<'_>, pool: &db::pool::DbPoolManager, user: &str, list: &ListTarget, raw: String, z: chrono_tz::Tz, assignees: &[String]) -> Result<String, TaskError> {
    if !list.can_write {
        return Err(TaskError::ReadOnly);
    }
    if !list.enabled {
        return Err(TaskError::NotFound);
    }
    let todo = vtodo::parse(&raw, z).ok_or(TaskError::Invalid("unreadable".into()))?;
    match list.kind.as_str() {
        "local" => {
            let list_id = list.id;
            let n: i64 = db::pool::with_user_db(pool, user, move |c| c.query_row("SELECT COUNT(*) FROM tasks WHERE list_id = ?1", [list_id], |r| r.get(0)).map_err(DbError::from))
                .await
                .map_err(internal)?;
            if n >= store::MAX_TASKS_PER_LIST {
                return Err(TaskError::Limit);
            }
            keep(pool, user, list.id, Some(uuid::Uuid::new_v4().to_string()), kept(RemoteRef::default(), raw, todo, String::new())).await
        }
        "caldav" => {
            let (at, stored) = b.caldav()?.put_new_task(user, list, &raw).await?;
            let todo = vtodo::parse(&stored, z).ok_or(TaskError::Invalid("unreadable".into()))?;
            keep(pool, user, list.id, None, kept(at, stored, todo, String::new())).await
        }
        "google" => {
            let account = list.source_id.ok_or(TaskError::NotFound)?;
            let remote = list.remote.clone().ok_or(TaskError::NotFound)?;
            let (at, stored, read, position) = b.google()?.create(pool, user, account, &remote, &todo).await?;
            keep(pool, user, list.id, None, kept(at, stored, read, position)).await
        }
        "matrix" => {
            let (patch, list_id, who) = (patch_of_todo(&todo), list.id, assignees.to_vec());
            let id = db::pool::with_user_db(pool, user, move |c| shared::create_card_for(c, list_id, &patch, None, &who)).await.map_err(internal)??;
            shared::wake(user);
            Ok(id)
        }
        _ => Err(TaskError::NotFound),
    }
}

/// A task's fields as a change that sets them all (a task copied to a
/// shared board).
fn patch_of_todo(t: &Todo) -> Patch {
    Patch {
        title: Some(t.title.clone()),
        notes: Some(t.notes.clone()),
        due: Some(t.due.as_ref().map(|d| vtodo::DueInput { value: d.value.clone(), all_day: d.all_day, zone: d.zone.clone() })),
        priority: Some(t.priority),
        status: t.status.clone().filter(|s| vtodo::STATUSES.contains(&s.as_str())).or_else(|| t.completed.then(|| "COMPLETED".to_string())),
        reminder_minutes: Some(t.reminder_minutes),
        mail: Some(t.mail.clone()),
        ..Patch::default()
    }
}

async fn list_target(pool: &db::pool::DbPoolManager, user: &str, list: i64) -> Result<ListTarget, TaskError> {
    db::pool::with_user_db(pool, user, move |c| store::list_target(c, list)).await.map_err(internal)?.ok_or(TaskError::NotFound)
}

/// Create a task in a list from the fields of `patch`, assigned to
/// `assignees` (as [`assign`] takes them; none: no one): on a shared board
/// in the card's first event, so no second change has to follow it to the
/// homeserver.
pub async fn create_assigned(pool: &db::pool::DbPoolManager, user: &str, list: i64, patch: &Patch, assignees: &[String]) -> Result<TaskView, TaskError> {
    let b = Backends::global();
    if assignees.is_empty() {
        return create_with(&b, pool, user, list, patch).await;
    }
    let target = list_target(pool, user, list).await?;
    let shared = target.kind == "matrix";
    let task = create_in(&b, pool, user, target, patch, assignees).await?;
    if shared {
        return Ok(task);
    }
    assign(pool, user, &task.id, assignees).await
}

pub async fn create_with(b: &Backends<'_>, pool: &db::pool::DbPoolManager, user: &str, list: i64, patch: &Patch) -> Result<TaskView, TaskError> {
    let target = list_target(pool, user, list).await?;
    create_in(b, pool, user, target, patch, &[]).await
}

async fn create_in(b: &Backends<'_>, pool: &db::pool::DbPoolManager, user: &str, target: ListTarget, patch: &Patch, assignees: &[String]) -> Result<TaskView, TaskError> {
    patch.check().map_err(|f| TaskError::Invalid(format!("Invalid {f}")))?;
    if target.kind == "google" && (patch.priority.is_some_and(|p| p != 0) || matches!(patch.reminder_minutes, Some(Some(_)))) {
        return Err(TaskError::Invalid("Google Tasks has no priority or reminders".into()));
    }
    let z = zone(pool, user).await;
    let raw = vtodo::new_object(&uuid::Uuid::new_v4().to_string(), patch, chrono::Utc::now())?;
    let id = write_new(b, pool, user, &target, raw, z, assignees).await?;
    pool.stats().bump(user, db::internal_stats::Key::TasksCreated);
    view(pool, user, id).await
}

async fn stored(pool: &db::pool::DbPoolManager, user: &str, id: &str) -> Result<Stored, TaskError> {
    let id = id.to_string();
    db::pool::with_user_db(pool, user, move |c| store::stored(c, &id)).await.map_err(internal)?.ok_or(TaskError::NotFound)
}

/// Remove a task from Rave (after the server said it is gone).
async fn forget(pool: &db::pool::DbPoolManager, user: &str, id: &str) -> Result<(), TaskError> {
    let id = id.to_string();
    db::pool::with_user_db(pool, user, move |c| store::remove_task(c, &id).map(|_| ())).await.map_err(internal)
}

/// Change a task (only what `patch` names), wherever it is.
pub async fn update(pool: &db::pool::DbPoolManager, user: &str, id: &str, patch: &Patch) -> Result<TaskView, TaskError> {
    update_with(&Backends::global(), pool, user, id, patch).await
}

pub async fn update_with(b: &Backends<'_>, pool: &db::pool::DbPoolManager, user: &str, id: &str, patch: &Patch) -> Result<TaskView, TaskError> {
    let done = update_in(b, pool, user, id, patch).await;
    if done.is_ok() && (patch.completed == Some(true) || patch.status.as_deref() == Some("COMPLETED")) {
        pool.stats().bump(user, db::internal_stats::Key::TasksCompleted);
    }
    done
}

async fn update_in(b: &Backends<'_>, pool: &db::pool::DbPoolManager, user: &str, id: &str, patch: &Patch) -> Result<TaskView, TaskError> {
    patch.check().map_err(|f| TaskError::Invalid(format!("Invalid {f}")))?;
    let s = stored(pool, user, id).await?;
    if !s.can_write {
        return Err(TaskError::ReadOnly);
    }
    if patch.is_empty() {
        return view(pool, user, s.id).await;
    }
    if s.kind == "matrix" {
        let (id, p) = (s.id.clone(), patch.clone());
        db::pool::with_user_db(pool, user, move |c| shared::update_card(c, &id, &p)).await.map_err(internal)??;
        shared::wake(user);
        return view(pool, user, s.id).await;
    }
    let z = zone(pool, user).await;
    let result = match s.kind.as_str() {
        "local" => {
            // Read, changed and written in one write transaction: a change
            // made meanwhile stays (and notes_append adds to the notes as
            // they are then).
            let (id, list, p) = (s.id.clone(), s.list_id, patch.clone());
            db::pool::with_user_db(pool, user, move |c| {
                let tx = store::write_tx(c)?;
                let Some(now) = store::stored(&tx, &id)? else { return Ok(Err(TaskError::NotFound)) };
                let raw = match vtodo::apply(&now.raw, &p, chrono::Utc::now()) {
                    Ok(raw) => raw,
                    Err(e) => return Ok(Err(e.into())),
                };
                let Some(todo) = vtodo::parse(&raw, z) else { return Ok(Err(TaskError::Invalid("unreadable".into()))) };
                store::put_task(&tx, &id, list, &RemoteRef::default(), &raw, &todo, "")?;
                tx.commit()?;
                Ok(Ok(()))
            })
            .await
            .map_err(internal)?
        }
        "caldav" => match b.caldav()?.update_task(user, &s, patch, z).await {
            Ok((at, raw)) => {
                let todo = vtodo::parse(&raw, z).ok_or(TaskError::Invalid("unreadable".into()))?;
                keep(pool, user, s.list_id, None, kept(at, raw, todo, String::new())).await.map(|_| ())
            }
            Err(e) => Err(e),
        },
        "google" => {
            if patch.priority.is_some_and(|p| p != 0) || matches!(patch.reminder_minutes, Some(Some(_))) {
                return Err(TaskError::Invalid("Google Tasks has no priority or reminders".into()));
            }
            match b.google()?.update(pool, user, &s, patch).await {
                Ok((at, raw, todo, position)) => keep(pool, user, s.list_id, None, kept(at, raw, todo, position)).await.map(|_| ()),
                Err(e) => Err(e),
            }
        }
        _ => Err(TaskError::NotFound),
    };
    match result {
        Ok(()) => view(pool, user, s.id).await,
        Err(TaskError::Conflict { fresh: Some((at, raw)) }) => {
            // The server's copy is what the user sees next.
            if let Some(todo) = vtodo::parse(&raw, z) {
                keep(pool, user, s.list_id, None, kept(at, raw, todo, String::new())).await?;
            }
            Err(TaskError::Conflict { fresh: None })
        }
        Err(TaskError::Gone) => {
            forget(pool, user, &s.id).await?;
            Err(TaskError::Gone)
        }
        Err(e) => Err(e),
    }
}

/// Whether `want` can be a task's assignees in list `list_id`, checked
/// before a task is made with them: Matrix IDs (or "me") on a shared board,
/// only "me" elsewhere.
pub async fn check_assignees(pool: &db::pool::DbPoolManager, user: &str, list_id: i64, want: &[String]) -> Result<(), TaskError> {
    let want = want.to_vec();
    let room = db::pool::with_user_db(pool, user, move |c| shared::room(c, list_id)).await.map_err(internal)?;
    match room {
        Some(r) => shared::clean_assignees(&want, &r.user_id).map(|_| ()),
        None if want.iter().map(|w| w.trim()).filter(|w| !w.is_empty()).all(|w| w.eq_ignore_ascii_case(store::ME)) => Ok(()),
        None => Err(TaskError::Invalid("Only you (\"me\") can be assigned a task in a list that is not shared".into())),
    }
}

/// Assign a task: on a shared board to members of it (Matrix IDs, or "me"),
/// in any other list to the user ("me") or no one (kept in Rave, never sent
/// to a CalDAV or Google server). An empty `want` unassigns it.
pub async fn assign(pool: &db::pool::DbPoolManager, user: &str, id: &str, want: &[String]) -> Result<TaskView, TaskError> {
    let s = stored(pool, user, id).await?;
    if !s.can_write {
        return Err(TaskError::ReadOnly);
    }
    let (tid, want) = (s.id.clone(), want.to_vec());
    if s.kind == "matrix" {
        db::pool::with_user_db(pool, user, move |c| shared::assign_card(c, &tid, &want)).await.map_err(internal)??;
        shared::wake(user);
    } else {
        let mine = match want.iter().map(|w| w.trim()).filter(|w| !w.is_empty()).collect::<Vec<_>>()[..] {
            [] => false,
            ref all if all.iter().all(|w| w.eq_ignore_ascii_case(store::ME)) => true,
            _ => return Err(TaskError::Invalid("Only you (\"me\") can be assigned a task in a list that is not shared".into())),
        };
        db::pool::with_user_db(pool, user, move |c| store::set_mine(c, &tid, mine)).await.map_err(internal)?;
    }
    view(pool, user, s.id).await
}

/// Claim a task for the user: assigned to them only when no one has it yet
/// (or they have it already). One check-and-write at a time on this server
/// ([`shared::claim_lock`]). On a shared board another homeserver's claim
/// at the same time shows only at the echo: see [`shared::claim_settled`].
pub async fn claim(pool: &db::pool::DbPoolManager, user: &str, id: &str) -> Result<(shared::Claim, TaskView), TaskError> {
    let s = stored(pool, user, id).await?;
    if !s.can_write {
        return Err(TaskError::ReadOnly);
    }
    let (tid, kind) = (s.id.clone(), s.kind.clone());
    let got = db::pool::with_user_db(pool, user, move |c| {
        if kind == "matrix" {
            return shared::claim_card(c, &tid);
        }
        let _one = shared::claim_lock();
        let Some(t) = store::task(c, &tid)? else { return Ok(Err(TaskError::NotFound)) };
        if t.assigned_to_me {
            return Ok(Ok(shared::Claim::Already));
        }
        store::set_mine(c, &tid, true)?;
        Ok(Ok(shared::Claim::Claimed))
    })
    .await
    .map_err(internal)??;
    if got == shared::Claim::Claimed && s.kind == "matrix" {
        shared::wake(user);
    }
    Ok((got, view(pool, user, s.id).await?))
}

/// Delete a task (on its server too).
pub async fn delete(pool: &db::pool::DbPoolManager, user: &str, id: &str) -> Result<(), TaskError> {
    delete_with(&Backends::global(), pool, user, id).await
}

pub async fn delete_with(b: &Backends<'_>, pool: &db::pool::DbPoolManager, user: &str, id: &str) -> Result<(), TaskError> {
    let s = stored(pool, user, id).await?;
    if !s.can_write {
        return Err(TaskError::ReadOnly);
    }
    match s.kind.as_str() {
        "local" => {}
        "caldav" => match b.caldav()?.delete_task(user, &s).await {
            Ok(()) | Err(TaskError::Gone) => {}
            Err(e) => return Err(e),
        },
        "google" => match b.google()?.delete(pool, user, &s).await {
            Ok(()) | Err(TaskError::Gone) => {}
            Err(e) => return Err(e),
        },
        "matrix" => {
            let id = s.id.clone();
            db::pool::with_user_db(pool, user, move |c| shared::delete_card(c, &id)).await.map_err(internal)??;
            shared::wake(user);
            return Ok(());
        }
        _ => return Err(TaskError::NotFound),
    }
    forget(pool, user, &s.id).await
}

/// Move a task to another list (with the change in `patch`): written there
/// first, then removed where it was; when that fails, the new copy is
/// removed again. Returns the task in its new list (a new Rave id).
pub async fn move_to(pool: &db::pool::DbPoolManager, user: &str, id: &str, to: i64, patch: &Patch) -> Result<TaskView, TaskError> {
    move_with(&Backends::global(), pool, user, id, to, patch).await
}

pub async fn move_with(b: &Backends<'_>, pool: &db::pool::DbPoolManager, user: &str, id: &str, to: i64, patch: &Patch) -> Result<TaskView, TaskError> {
    patch.check().map_err(|f| TaskError::Invalid(format!("Invalid {f}")))?;
    let s = stored(pool, user, id).await?;
    if s.list_id == to {
        return update_with(b, pool, user, id, patch).await;
    }
    if !s.can_write {
        return Err(TaskError::ReadOnly);
    }
    let target = list_target(pool, user, to).await?;
    let z = zone(pool, user).await;
    // The parent link and links to other cards stay behind (they are in
    // the other list).
    let mut p = patch.clone();
    p.parent_uid = Some(None);
    p.links = Some(Vec::new());
    if target.kind == "google" {
        p.priority = Some(0);
        p.reminder_minutes = Some(None);
    }
    let raw = vtodo::apply(&s.raw, &p, chrono::Utc::now())?;
    let new_id = write_new(b, pool, user, &target, raw, z, &[]).await?;
    // Rave's own comments go along (removing the old task would take them).
    let (from, to_id) = (s.id.clone(), new_id.clone());
    db::pool::with_user_db(pool, user, move |c| comments::move_local(c, &from, &to_id)).await.map_err(internal)?;
    if let Err(e) = delete_with(b, pool, user, &s.id).await {
        let (from, to_id) = (new_id.clone(), s.id.clone());
        let _ = db::pool::with_user_db(pool, user, move |c| comments::move_local(c, &from, &to_id)).await;
        let _ = delete_with(b, pool, user, &new_id).await;
        return Err(e);
    }
    view(pool, user, new_id).await
}

/// Where the mail a task was made from is now: by its Message-ID (it may
/// have moved since), else the folder and UID it was in. Only in folders
/// `readable` lets through.
pub fn find_mail(conn: &rusqlite::Connection, task: &TaskView, readable: impl Fn(&str) -> bool) -> Result<Option<(String, u32)>, DbError> {
    let Some(m) = &task.mail else { return Ok(None) };
    if let (Some(folder), Some(uid)) = (&m.folder, m.uid)
        && readable(folder)
    {
        let there = db::messages::get_single_message(conn, folder, uid)?;
        let same = there.as_ref().is_some_and(|msg| m.message_id.is_none() || msg.message_id.as_deref().map(str::trim) == m.message_id.as_deref().map(str::trim));
        if same {
            return Ok(Some((folder.clone(), uid)));
        }
    }
    match &m.message_id {
        Some(id) if !id.is_empty() => db::messages::find_by_message_id_in(conn, id, readable),
        _ => Ok(None),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_errors_as_task_errors() {
        assert_eq!(TaskError::from(DbError::not_found("No such list")), TaskError::NotFound);
        assert_eq!(TaskError::from(DbError::invalid("Bad column")), TaskError::Invalid("Bad column".into()));
        assert_eq!(TaskError::from(DbError::conflict(rave_calendar::codes::TOO_MANY_EVENTS)), TaskError::Limit);
        assert_eq!(TaskError::from(DbError::conflict(rave_calendar::codes::TOO_LARGE)), TaskError::Limit);
        assert_eq!(TaskError::from(DbError::conflict("no room for the done tasks")), TaskError::Internal("no room for the done tasks".into()));
        assert_eq!(TaskError::from(DbError::no_row("no such list")), TaskError::Internal("no such list: Query returned no rows".into()));
    }
}
