//! Tasks as the web (`routes::tasks`, `routes::task_marks`,
//! `routes::task_comments`) and AI agents (`crate::mcp`) change and read
//! them: the lists, the task list and its search, making, changing and
//! deleting a task with everything a change may carry (assignees, labels,
//! milestone, links), a board's columns and cards, and a task's comments and
//! a shared board's activity; with the API's errors (`task_error`).

use std::sync::Arc;

use axum::http::StatusCode;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::folder_cipher::{FolderCipher, FolderId};
use crate::tasks::board;
use crate::tasks::comments::{self, CardAt, LocalComment};
use crate::tasks::marks::DefError;
use crate::tasks::store::{self, Filter};
use crate::tasks::vtodo::{DueInput, MailLink, Patch};
use crate::tasks::{self as tasks, TaskError};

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

pub fn task_error(e: TaskError) -> AppError {
    use crate::calendar::http::codes as http_codes;
    match e {
        TaskError::NotFound => AppError::NotFound("No such task or list".to_string()),
        TaskError::ReadOnly => AppError::Status { status: StatusCode::FORBIDDEN, code: codes::READ_ONLY, message: "This list is read-only".to_string() },
        TaskError::Conflict { .. } => AppError::Status {
            status: StatusCode::CONFLICT,
            code: codes::CONFLICT,
            message: "The task was changed elsewhere meanwhile; its current version is shown".to_string(),
        },
        TaskError::Gone => AppError::Status { status: StatusCode::GONE, code: codes::GONE, message: "The task is no longer on the server".to_string() },
        TaskError::Invalid(m) => AppError::BadRequest(m).with_code(crate::error::codes::INVALID_SETTING),
        TaskError::Unavailable => AppError::ServiceUnavailable("This kind of task list is not available on this server".to_string()).with_code(codes::UNAVAILABLE),
        TaskError::NeedsScope => AppError::Status {
            status: StatusCode::FORBIDDEN,
            code: codes::NEEDS_SCOPE,
            message: "Approve Google Tasks for this account at Google first".to_string(),
        },
        TaskError::Limit => AppError::Status { status: StatusCode::FORBIDDEN, code: codes::LIMIT, message: "Too many tasks".to_string() },
        TaskError::Server(f) if matches!(f.code, http_codes::CONNECT | http_codes::TIMEOUT) => {
            AppError::Status { status: StatusCode::BAD_GATEWAY, code: codes::SERVER_UNREACHABLE, message: "Couldn't reach the task server".to_string() }
                .with_detail(f.code)
        }
        TaskError::Server(f) => AppError::Status { status: StatusCode::BAD_GATEWAY, code: codes::SERVER, message: "The task server refused this".to_string() }
            .with_detail(f.code),
        TaskError::Google(e) => {
            tracing::warn!(error = %e, "Google Tasks failed");
            AppError::Status { status: StatusCode::BAD_GATEWAY, code: codes::SERVER, message: "Google refused this".to_string() }
        }
        TaskError::Internal(e) => AppError::InternalError(e),
    }
}

pub(crate) fn db_err(e: impl std::fmt::Display) -> AppError {
    AppError::InternalError(format!("Database error: {e}"))
}

fn double_option<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

pub(crate) fn invalid(field: &str) -> AppError {
    AppError::BadRequest(format!("Invalid {field}")).with_code(crate::error::codes::INVALID_SETTING).with_detail(field.to_string())
}

/// Fetch Google's changes in the background (at most once a minute).
fn google_soon(pool: &Arc<db::pool::DbPoolManager>, user: &str) {
    if let Some(g) = crate::calendar::google::global() {
        g.sync_soon(Arc::clone(pool), user);
    }
}

#[derive(Deserialize, Default)]
pub struct TasksQuery {
    pub list_id: Option<i64>,
    pub status: Option<String>,
    pub due_from: Option<String>,
    pub due_to: Option<String>,
    pub q: Option<String>,
    /// Tasks with this label, this milestone (`none`, `open`: any open one),
    /// this card number (as `label:`, `milestone:` and `#12` in `q`, but
    /// without the search's limit).
    pub label: Option<String>,
    pub milestone: Option<String>,
    pub number: Option<i64>,
}

/// A name for a search operator (quoted; quotes in it dropped).
fn operand(v: &str) -> String {
    format!("\"{}\"", v.replace('"', "").trim())
}

/// Hits a search returns at most.
const SEARCH_LIMIT: i64 = 200;

fn check_day(d: &Option<String>, field: &'static str) -> Result<(), AppError> {
    match d {
        Some(v) if chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d").is_err() => Err(invalid(field)),
        _ => Ok(()),
    }
}

#[derive(Deserialize)]
pub struct MailRef {
    pub folder_id: FolderId,
    pub uid: u32,
}

#[derive(Deserialize, Default)]
pub struct TaskBody {
    #[serde(default)]
    pub chat_reminder: bool,
    pub list_id: Option<i64>,
    pub title: Option<String>,
    pub notes: Option<String>,
    /// Text added to the notes as they are when the change is written (a
    /// change only; not with `notes`).
    pub notes_append: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub due: Option<Option<String>>,
    pub due_all_day: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub due_zone: Option<Option<String>>,
    pub priority: Option<i64>,
    pub completed: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub parent_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub reminder_minutes: Option<Option<i64>>,
    pub mail: Option<MailRef>,
    /// Who it is assigned to (update only): Matrix IDs of a shared board's
    /// members or "me"; `[]` or `null` unassigns it.
    #[serde(default, deserialize_with = "double_option")]
    pub assignees: Option<Option<Vec<String>>>,
    /// Its labels (ids or names of the board's labels); `[]` or `null`: none.
    #[serde(default, deserialize_with = "double_option")]
    pub labels: Option<Option<Vec<String>>>,
    /// Its milestone (an id or name of the board's milestones); `null`: none.
    #[serde(default, deserialize_with = "double_option")]
    pub milestone: Option<Option<String>>,
    /// Its links to other cards of its list (all of them); `[]` or `null`: none.
    #[serde(default, deserialize_with = "double_option")]
    pub links: Option<Option<Vec<crate::tasks::links::LinkInput>>>,
    /// Links to add and to take away, on its links as they are then (others'
    /// changes made meanwhile stay); not with `links`.
    #[serde(default)]
    pub links_add: Option<Vec<crate::tasks::links::LinkInput>>,
    #[serde(default)]
    pub links_remove: Option<Vec<crate::tasks::links::LinkInput>>,
    /// Labels (ids or names) to add and to take away, as for links; not with `labels`.
    #[serde(default)]
    pub labels_add: Option<Vec<String>>,
    #[serde(default)]
    pub labels_remove: Option<Vec<String>>,
}

/// Set the links a body asks for (`crate::tasks::links`): all of them, or a change.
/// The links a body asks for, if any.
fn links_want(b: &TaskBody) -> Result<Option<crate::tasks::links::LinksWant>, AppError> {
    use crate::tasks::links::LinksWant;
    Ok(match (&b.links, &b.links_add, &b.links_remove) {
        (None, None, None) => None,
        (Some(all), None, None) => Some(LinksWant::All(all.clone().unwrap_or_default())),
        (None, add, remove) => Some(LinksWant::Change { add: add.clone().unwrap_or_default(), remove: remove.clone().unwrap_or_default() }),
        _ => return Err(AppError::BadRequest("links goes without links_add and links_remove".to_string())),
    })
}

async fn set_links(pool: &db::pool::DbPoolManager, session: &SessionState, id: &str, b: &TaskBody) -> Result<Option<store::TaskView>, AppError> {
    let Some(want) = links_want(b)? else { return Ok(None) };
    crate::tasks::links::set(&tasks::Backends::global(), pool, &session.user_hash, id, &want).await.map(Some).map_err(task_error)
}

/// The labels and milestone a body asks for (`None`: neither).
type MarksWant<'a> = (Option<crate::tasks::marks::LabelsWant>, Option<Option<&'a str>>);

fn marks_want(b: &TaskBody) -> Result<Option<MarksWant<'_>>, AppError> {
    use crate::tasks::marks::LabelsWant;
    let labels = match (&b.labels, &b.labels_add, &b.labels_remove) {
        (None, None, None) => None,
        (Some(all), None, None) => Some(LabelsWant::All(all.clone().unwrap_or_default())),
        (None, add, remove) => Some(LabelsWant::Change { add: add.clone().unwrap_or_default(), remove: remove.clone().unwrap_or_default() }),
        _ => return Err(AppError::BadRequest("labels goes without labels_add and labels_remove".to_string())),
    };
    if labels.is_none() && b.milestone.is_none() {
        return Ok(None);
    }
    Ok(Some((labels, b.milestone.as_ref().map(|m| m.as_deref()))))
}

/// Set the labels and milestone a body asks for (`crate::tasks::marks`).
async fn set_marks(pool: &db::pool::DbPoolManager, session: &SessionState, id: &str, b: &TaskBody) -> Result<Option<store::TaskView>, AppError> {
    let Some((labels, milestone)) = marks_want(b)? else { return Ok(None) };
    crate::tasks::marks::set_with(&tasks::Backends::global(), pool, &session.user_hash, id, labels, milestone).await.map(Some).map_err(task_error)
}

/// Everything of a body that is written after the task itself (assignees,
/// labels, milestone, links), checked on list `list` before anything is
/// written, so a refusal leaves no task made without them, or changed in
/// part (on a CalDAV or Google list: before the server is asked). `task`:
/// the task changed, `None` for one not made yet.
async fn check_after(pool: &db::pool::DbPoolManager, session: &SessionState, list: i64, task: Option<&str>, b: &TaskBody) -> Result<(), AppError> {
    let user = &session.user_hash;
    if let Some(who) = b.assignees.as_ref().and_then(|w| w.as_deref()).filter(|w| !w.is_empty()) {
        tasks::check_assignees(pool, user, list, who).await.map_err(task_error)?;
    }
    if let Some((labels, milestone)) = marks_want(b)? {
        crate::tasks::marks::check(pool, user, list, task, labels, milestone).await.map_err(task_error)?;
    }
    if let Some(want) = links_want(b)? {
        crate::tasks::links::check(pool, user, list, task, &want).await.map_err(task_error)?;
    }
    Ok(())
}

/// The patch a body asks for (the parent by its Rave id, the mail by its
/// folder id: both looked up).
async fn patch_of(pool: &db::pool::DbPoolManager, session: &SessionState, b: &TaskBody, list: Option<i64>) -> Result<Patch, AppError> {
    let mut p = Patch { title: b.title.clone(), notes: b.notes.clone(), notes_append: b.notes_append.clone(), priority: b.priority, completed: b.completed, ..Patch::default() };
    if let Some(due) = &b.due {
        p.due = Some(due.as_ref().filter(|d| !d.trim().is_empty()).map(|d| DueInput {
            value: d.trim().to_string(),
            all_day: b.due_all_day.unwrap_or(d.trim().len() == 10),
            zone: b.due_zone.clone().flatten(),
        }));
    }
    p.reminder_minutes = b.reminder_minutes;
    if let Some(parent) = &b.parent_id {
        p.parent_uid = Some(match parent {
            None => None,
            Some(pid) => {
                let pid = pid.clone();
                let found = db::pool::with_user_db(pool, &session.user_hash, move |c| store::stored(c, &pid)).await.map_err(db_err)?;
                match found {
                    Some(s) if list.is_none_or(|l| l == s.list_id) => Some(s.uid),
                    _ => return Err(invalid("parent_id")),
                }
            }
        });
    }
    if let Some(m) = &b.mail {
        let folder = FolderCipher::new(&session.folder_key).decrypt(&m.folder_id)?;
        crate::messages::may_read(session, &folder)?;
        let uid = m.uid;
        let f = folder.clone();
        let msg = db::pool::with_user_db(pool, &session.user_hash, move |c| db::messages::get_single_message(c, &f, uid)).await.map_err(|e| db_err(e.to_string()))?;
        let message_id = msg.and_then(|m| m.message_id).map(|m| crate::calendar::ics::clip_chars(m.trim(), 998)).filter(|m| !m.is_empty());
        p.mail = Some(Some(MailLink { message_id, folder: Some(folder), uid: Some(uid) }));
    }
    p.check().map_err(invalid)?;
    Ok(p)
}

/// What a new task gets once made: labels, milestone, links, a chat reminder.
async fn finish_new(pool: &db::pool::DbPoolManager, session: &SessionState, mut task: store::TaskView, b: &TaskBody) -> Result<store::TaskView, AppError> {
    if let Some(t) = set_marks(pool, session, &task.id, b).await? {
        task = t;
    }
    if let Some(t) = set_links(pool, session, &task.id, b).await? {
        task = t;
    }
    if b.chat_reminder {
        let id = task.id.clone();
        db::pool::with_user_db(pool, &session.user_hash, move |conn| {
            conn.execute("INSERT INTO chat_reminders(task) VALUES (?)", [id]).map(|_| ()).map_err(|e| e.to_string())
        }).await.map_err(db_err)?;
    }
    Ok(task)
}

pub(crate) fn def_error(e: DefError) -> AppError {
    match e {
        DefError::Field(f) => AppError::BadRequest(format!("Invalid {f}")).with_code(crate::error::codes::INVALID_SETTING).with_detail(f.to_string()),
        DefError::Task(e) => task_error(e),
    }
}

/// The user's task lists (Google's changes fetched in the background).
pub async fn lists(pool: &Arc<db::pool::DbPoolManager>, user: &str) -> Result<Vec<store::ListView>, AppError> {
    let lists = db::pool::with_user_db(pool, user, store::lists).await.map_err(db_err)?;
    google_soon(pool, user);
    Ok(lists)
}

/// A board's columns, all of them in order (a shared board's go to its room,
/// managers only).
pub async fn set_board(pool: &db::pool::DbPoolManager, user: &str, id: i64, columns: Vec<board::ColumnInput>) -> Result<board::BoardView, AppError> {
    if columns.len() > board::MAX_COLUMNS {
        return Err(invalid("columns"));
    }
    let u = user.to_string();
    let saved = db::pool::with_user_db(pool, user, move |c| {
        let Some(stored) = board::stored_layout(c, id)? else { return Ok::<_, db::DbError>(None) };
        let layout = match board::with_columns(stored.as_deref(), &columns) {
            Ok(l) => l,
            Err(field) => return Ok(Some(Err(Err(field)))),
        };
        // A shared board's columns go to the room (managers).
        if store::list_kind(c, id)?.as_deref() == Some("matrix") {
            if let Err(e) = crate::tasks::shared::set_layout(c, id, &layout)? {
                return Ok(Some(Err(Ok(e))));
            }
            crate::tasks::shared::wake(&u);
        } else {
            board::save_layout(c, id, &layout)?;
        }
        Ok(Some(Ok(board::load(c, id)?)))
    })
    .await
    .map_err(db_err)?;
    match saved {
        None | Some(Ok(None)) => Err(task_error(TaskError::NotFound)),
        Some(Err(Err(field))) => Err(invalid(field)),
        Some(Err(Ok(e))) => Err(task_error(e)),
        Some(Ok(Some(view))) => Ok(view),
    }
}

/// Where a card goes on its board: a column (and its place there, after or
/// before another card) and/or archived or back.
#[derive(Deserialize)]
pub struct Placing {
    pub column: Option<String>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub archived: Option<bool>,
}

/// Move the card `id` on its board and/or archive it (or bring it back).
pub async fn place(pool: &db::pool::DbPoolManager, user: &str, id: &str, b: Placing) -> Result<board::BoardView, AppError> {
    let id = id.to_string();
    if let Some(column) = b.column {
        let view = board::move_card(&tasks::Backends::global(), pool, user, &id, &column, board::Spot { after: b.after, before: b.before })
            .await
            .map_err(task_error)?;
        if b.archived != Some(true) {
            return Ok(view);
        }
    }
    let Some(archived) = b.archived else { return Err(invalid("column")) };
    let u = user.to_string();
    db::pool::with_user_db(pool, user, move |c| {
        let list = if crate::tasks::shared::is_card(c, &id)? {
            match crate::tasks::shared::set_archived(c, &id, archived)? {
                Ok(list) => {
                    crate::tasks::shared::wake(&u);
                    list
                }
                Err(e) => return Ok(Err(e)),
            }
        } else {
            let Some(list) = board::set_archived(c, &id, archived)? else { return Ok(Err(TaskError::NotFound)) };
            list
        };
        Ok::<_, db::DbError>(board::load(c, list)?.ok_or(TaskError::NotFound))
    })
    .await
    .map_err(db_err)?
    .map_err(task_error)
}

/// The tasks `q` asks for (a search at most [`SEARCH_LIMIT`]).
pub async fn list(pool: &db::pool::DbPoolManager, user: &str, q: TasksQuery) -> Result<Vec<store::TaskView>, AppError> {
    check_day(&q.due_from, "due_from")?;
    check_day(&q.due_to, "due_to")?;
    if q.status.as_deref().is_some_and(|s| !matches!(s, "open" | "completed" | "all")) {
        return Err(invalid("status"));
    }
    let search = q.q.filter(|s| !s.trim().is_empty());
    if search.as_ref().is_some_and(|s| s.chars().count() > 200) {
        return Err(invalid("q"));
    }
    let limit = search.is_some().then_some(SEARCH_LIMIT);
    let mut ops: Vec<String> = Vec::new();
    if let Some(l) = q.label.as_deref().filter(|l| !l.trim().is_empty()) {
        ops.push(format!("label:{}", operand(l)));
    }
    if let Some(m) = q.milestone.as_deref().filter(|m| !m.trim().is_empty()) {
        ops.push(format!("milestone:{}", operand(m)));
    }
    if let Some(n) = q.number {
        ops.push(format!("#{n}"));
    }
    if ops.iter().any(|o| o.chars().count() > 200) {
        return Err(invalid("label"));
    }
    let search = match (search, ops.is_empty()) {
        (s, true) => s,
        (s, false) => Some(format!("{} {}", s.unwrap_or_default(), ops.join(" ")).trim().to_string()),
    };
    let f = Filter { list_id: q.list_id, status: q.status, due_from: q.due_from, due_to: q.due_to, q: search, limit };
    db::pool::with_user_db(pool, user, move |c| store::tasks(c, &f)).await.map_err(db_err)
}

/// Make a task as `b` says (in the default list unless it names one), with
/// what it carries (assignees, labels, milestone, links, a chat reminder),
/// or nothing when any of that is refused.
pub async fn create(pool: &db::pool::DbPoolManager, session: &SessionState, b: TaskBody) -> Result<store::TaskView, AppError> {
    let list = match b.list_id {
        Some(l) => l,
        None => db::pool::with_user_db(pool, &session.user_hash, store::ensure_default_list).await.map_err(db_err)?,
    };
    if b.notes_append.is_some() {
        return Err(invalid("notes_append"));
    }
    let patch = patch_of(pool, session, &b, Some(list)).await?;
    if patch.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return Err(invalid("title"));
    }
    // Assignees, labels, milestone and links are checked before the task is
    // made: a refusal then makes nothing (an agent that tries again would
    // otherwise leave a task behind each time). Assignees are set in the
    // making (on a shared board in the card's first event).
    check_after(pool, session, list, None, &b).await?;
    let who = b.assignees.clone().flatten().unwrap_or_default();
    let task = tasks::create_assigned(pool, &session.user_hash, list, &patch, &who).await.map_err(task_error)?;
    match finish_new(pool, session, task.clone(), &b).await {
        Ok(task) => Ok(task),
        Err(e) => {
            // Refused after all (the board changed meanwhile): the task goes again.
            if let Err(d) = tasks::delete(pool, &session.user_hash, &task.id).await {
                tracing::warn!(error = ?d, "a task made in part could not be taken back");
            }
            Err(e)
        }
    }
}

/// Change the task `id` as `b` says (moving it to another list too).
pub async fn update(pool: &db::pool::DbPoolManager, session: &SessionState, id: &str, b: TaskBody) -> Result<store::TaskView, AppError> {
    if b.title.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(invalid("title"));
    }
    let current_list = {
        let id = id.to_string();
        db::pool::with_user_db(pool, &session.user_hash, move |c| store::stored(c, &id)).await.map_err(db_err)?.map(|s| s.list_id)
    };
    let current_list = current_list.ok_or_else(|| task_error(TaskError::NotFound))?;
    let list = b.list_id.unwrap_or(current_list);
    let patch = patch_of(pool, session, &b, Some(list)).await?;
    // Checked before anything is changed: a refusal leaves the task as it was.
    check_after(pool, session, list, Some(id), &b).await?;
    let mut task = match b.list_id {
        Some(to) if to != current_list => tasks::move_to(pool, &session.user_hash, id, to, &patch).await,
        _ => tasks::update(pool, &session.user_hash, id, &patch).await,
    }
    .map_err(task_error)?;
    if let Some(who) = &b.assignees {
        task = tasks::assign(pool, &session.user_hash, &task.id, who.as_deref().unwrap_or_default()).await.map_err(task_error)?;
    }
    if let Some(t) = set_marks(pool, session, &task.id, &b).await? {
        task = t;
    }
    if let Some(t) = set_links(pool, session, &task.id, &b).await? {
        task = t;
    }
    Ok(task)
}

/// Delete the task `id` (on its server too).
pub async fn delete(pool: &db::pool::DbPoolManager, user: &str, id: &str) -> Result<(), AppError> {
    tasks::delete(pool, user, id).await.map_err(task_error)
}


// Without chat only `body` is read (comments of lists that are not shared).
#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
#[derive(Deserialize, Default)]
pub struct CommentBody {
    pub body: String,
    #[serde(default)]
    pub formatted: Option<String>,
    #[serde(default)]
    pub plain: bool,
    #[serde(default)]
    pub mentions: Vec<String>,
}

/// Where a task's comments live: its card on a shared board, else Rave.
#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
pub(crate) enum Place {
    Card(CardAt),
    Local,
}

pub(crate) async fn place_of(pool: &db::pool::DbPoolManager, user: &str, task: &str) -> Result<Place, AppError> {
    let t = task.to_string();
    let (exists, card) = db::pool::with_user_db(pool, user, move |c| {
        let exists = crate::tasks::store::task(c, &t)?.is_some();
        Ok::<_, db::DbError>((exists, comments::card_at(c, &t)?))
    })
    .await
    .map_err(db_err)?;
    match (exists, card) {
        (false, _) => Err(task_error(TaskError::NotFound)),
        (true, Some(c)) => Ok(Place::Card(c)),
        (true, None) => Ok(Place::Local),
    }
}

fn local_json(c: &LocalComment) -> Value {
    json!({ "event_id": c.id, "sender": null, "sender_name": null, "own": true, "ts": c.ts, "kind": "message", "body": c.body, "formatted": null, "via": c.via })
}

#[cfg(not(feature = "matrix"))]
pub(crate) fn no_chat() -> AppError {
    AppError::ServiceUnavailable("Chat is not available on this server".to_string())
}

/// The board's room and its account's client.
#[cfg(feature = "matrix")]
pub(crate) async fn room_of(user: &str, at: &CardAt) -> Result<(Arc<crate::matrix::UserClient>, rave_chat::handle::RoomHandle), AppError> {
    Ok(rave_chat::handle::joined(user, &at.room_id).await?)
}

/// A task's comments (as `GET /{id}/comments` gives them).
pub async fn list_for(pool: &db::pool::DbPoolManager, user: &str, task: &str) -> Result<Value, AppError> {
    match place_of(pool, user, task).await? {
        Place::Local => {
            let t = task.to_string();
            let list = db::pool::with_user_db(pool, user, move |c| comments::local_comments(c, &t)).await.map_err(db_err)?;
            Ok(json!({ "shared": false, "room": null, "account": null, "thread": null, "comments": list.iter().map(local_json).collect::<Vec<_>>() }))
        }
        #[cfg(feature = "matrix")]
        Place::Card(at) => {
            let (list, card) = (at.list_id, at.card.clone());
            let roots = db::pool::with_user_db(pool, user, move |c| comments::roots(c, list, &card)).await.map_err(db_err)?;
            let (c, room) = room_of(user, &at).await?;
            let (found, whole) = crate::matrix::board_comments::read_comments(&c, &room, &roots).await;
            if whole {
                // What was read is what the card's count is.
                let (list, card, seen) = (at.list_id, at.card.clone(), comments::counted(&found));
                if let Err(e) = db::pool::with_user_db(pool, user, move |c| comments::reindex_card(c, list, &card, &seen)).await {
                    tracing::debug!(error = %e, "Boards: a card's comment count not kept");
                }
            }
            Ok(json!({ "shared": true, "room": at.room_id, "account": at.account, "thread": roots.first(), "comments": found }))
        }
        #[cfg(not(feature = "matrix"))]
        Place::Card(_) => Err(no_chat()),
    }
}

/// Add a comment (as `POST /{id}/comments`); `agent`: an MCP agent's, marked
/// as such.
pub async fn add_for(pool: &db::pool::DbPoolManager, user: &str, task: &str, b: CommentBody, agent: bool) -> Result<Value, AppError> {
    let added = add_in(pool, user, task, b, agent).await;
    if added.is_ok() {
        pool.stats().bump(user, crate::internal_stats::Key::TasksCommented);
    }
    added
}

async fn add_in(pool: &db::pool::DbPoolManager, user: &str, task: &str, b: CommentBody, agent: bool) -> Result<Value, AppError> {
    let via = agent.then_some("agent");
    match place_of(pool, user, task).await? {
        Place::Local => {
            let t = task.to_string();
            let c = db::pool::with_user_db(pool, user, move |c| comments::add_local(c, &t, &b.body, via)).await.map_err(db_err)?.map_err(task_error)?;
            Ok(json!({ "comment": local_json(&c) }))
        }
        #[cfg(feature = "matrix")]
        Place::Card(at) => {
            // The same limits as on any other list, on the text as typed.
            comments::clean_body(&b.body).map_err(task_error)?;
            let (c, room) = room_of(user, &at).await?;
            let root = crate::matrix::board_comments::ensure_root(&c, &room, pool, user, &at).await.map_err(|e| {
                tracing::warn!(error = %e, "Boards: no comment thread");
                AppError::ServiceUnavailable("The comment could not be sent".to_string())
            })?;
            let new = crate::matrix::board_comments::NewComment { body: b.body, formatted: b.formatted, plain: b.plain, mentions: b.mentions, agent };
            let event_id = crate::matrix::board_comments::send_comment(&room, &root, new).await?;
            // Counted at once (the sync's echo brings its server time too).
            let (list, card, ev, r) = (at.list_id, at.card.clone(), event_id.clone(), root.clone());
            let _ = db::pool::with_user_db(pool, user, move |c| comments::index_reply(c, list, &card, Some(&r), &ev, chrono::Utc::now().timestamp_millis())).await;
            Ok(json!({ "event_id": event_id, "thread": root }))
        }
        #[cfg(not(feature = "matrix"))]
        Place::Card(_) => {
            let _ = (b, via);
            Err(no_chat())
        }
    }
}

/// What `GET /lists/{id}/activity` takes.
#[derive(Deserialize, Default)]
pub struct ActivityQuery {
    pub from: Option<String>,
    pub limit: Option<usize>,
    pub kinds: Option<String>,
    pub sender: Option<String>,
}

/// Entries per page of the activity log by default.
#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
pub const ACTIVITY_LIMIT: usize = 50;

/// A shared board's activity log (as `GET /lists/{id}/activity` gives it).
pub async fn activity_for(pool: &db::pool::DbPoolManager, user: &str, list: i64, q: ActivityQuery) -> Result<Value, AppError> {
    shared_list(pool, user, list).await?;
    let filter = crate::tasks::activity::Filter::parse(q.kinds.as_deref(), q.sender.as_deref()).map_err(AppError::BadRequest)?;
    #[cfg(feature = "matrix")]
    {
        use crate::matrix::board_activity::{self as act, ActivityError};
        let limit = q.limit.unwrap_or(ACTIVITY_LIMIT).clamp(1, act::MAX_LIMIT);
        let room = db::pool::with_user_db(pool, user, move |c| crate::tasks::shared::room(c, list)).await.map_err(db_err)?;
        let room = room.ok_or_else(|| AppError::NotFound("No such shared board".to_string()))?;
        let (c, room) = rave_chat::handle::joined(user, &room.room_id).await?;
        let from = q.from.filter(|f| !f.is_empty());
        let page = act::read_activity(&c, &room, pool, user, list, act::Ask { filter, from, limit }).await.map_err(|e| match e {
            ActivityError::BadToken => AppError::BadRequest("The activity page token is not valid".to_string()),
            ActivityError::Failed(e) => {
                tracing::debug!(error = %e, "Boards: the activity log not read");
                AppError::ServiceUnavailable("The board's activity could not be read".to_string())
            }
        })?;
        Ok(json!({ "entries": page.entries, "next": page.next }))
    }
    #[cfg(not(feature = "matrix"))]
    {
        let _ = (filter, q.from, q.limit);
        Err(no_chat())
    }
}

/// A shared board of the user's, or 404.
pub(crate) async fn shared_list(pool: &db::pool::DbPoolManager, user: &str, list: i64) -> Result<(), AppError> {
    let is = db::pool::with_user_db(pool, user, move |c| Ok::<_, db::DbError>(crate::tasks::store::list_kind(c, list)?.as_deref() == Some("matrix"))).await.map_err(db_err)?;
    if is { Ok(()) } else { Err(AppError::NotFound("No such shared board".to_string())) }
}
