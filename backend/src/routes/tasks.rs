//! Tasks (see `crate::tasks`, docs/tasks.md).
//!
//! - `GET    /api/tasks/lists`                       the lists shown (a default list of Rave's own always exists)
//! - `POST   /api/tasks/lists`                       a list of Rave's own: `name`, `color`
//! - `PUT    /api/tasks/lists/{id}`                  `name` (Rave's own lists), `color`, `view` (list | board)
//! - `GET    /api/tasks/lists/{id}/board`            the list as a board: its columns and cards in order
//! - `PUT    /api/tasks/lists/{id}/board`            the board's columns: `columns: [{id?, name, role?}]` (in order;
//!   no id: a new column)
//! - `DELETE /api/tasks/lists/{id}`                  a list of Rave's own and its tasks
//! - `GET    /api/tasks?list_id=&status=&due_from=&due_to=&q=&label=&milestone=&number=`  tasks (`status`: open,
//!   completed or all; `q`: words in the title or notes, case-insensitive, and `label:`, `milestone:` and `#12`,
//!   at most 200 hits; `label`, `milestone`, `number`: the same without the limit)
//! - `POST   /api/tasks`                             create: `list_id`, `title`, `notes`, `due`, `due_all_day`,
//!   `due_zone`, `priority`, `parent_id`, `reminder_minutes`, `mail: {folder_id, uid}` (the mail it is made from), `assignees` (as PATCH)
//! - `PATCH  /api/tasks/{id}`                        change the fields given (`null` clears `due`, `parent_id`,
//!   `reminder_minutes`); `list_id` moves it; `assignees` (Matrix IDs of a
//!   shared board's members, or "me"; `[]`/`null`: no one) assigns it; `labels` (ids or names) and
//!   `milestone` (an id or name; `null`: none) as the list's board defines them (`routes::task_marks`);
//!   `links` (`[{type: blocks|blocked_by|related, card: number}]`, all of them; `[]`/`null`: none) to
//!   other cards of its list (`crate::tasks::links`)
//! - `DELETE /api/tasks/{id}`
//! - `GET    /api/tasks/{id}/mail`                   where the mail it was made from is now (`folder`, `uid`)
//! - `PUT    /api/tasks/{id}/place`                  a card on its list's board: `column` with `after`/`before` (card
//!   ids; neither: the bottom) moves it, `archived` takes it off the board or back; returns the board
//! - `PUT    /api/tasks/google/{account}`            Google Tasks on or off: `enabled`, `keep`
//! - `PUT    /api/tasks/google/{account}/lists/{list}` one Google list on or off: `enabled`, `keep`
//!
//! CalDAV task lists are switched on the account (`routes::calendar_caldav`).

use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::folder_cipher::FolderCipher;
use crate::tasks::board;
use crate::tasks::store;
use crate::tasks::ops::{self, TaskBody, TasksQuery, codes, db_err, invalid, task_error};
use crate::tasks::{self as tasks, TaskError};

// ---------------------------------------------------------------------------
// Lists
// ---------------------------------------------------------------------------

pub async fn lists(Extension(session): Extension<SessionState>, Extension(pool): Extension<Arc<db::pool::DbPoolManager>>) -> Result<Response, AppError> {
    let lists = ops::lists(&pool, &session.user_hash).await?;
    Ok(Json(serde_json::json!({ "lists": lists })).into_response())
}

#[derive(Deserialize)]
pub struct ListBody {
    name: Option<String>,
    color: Option<String>,
    view: Option<String>,
}

pub async fn create_list(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(b): Json<ListBody>,
) -> Result<Response, AppError> {
    let name = b.name.as_deref().and_then(store::clean_list_name).ok_or_else(|| invalid("name"))?;
    let color = b.color.unwrap_or_else(|| "blue".to_string());
    store::check_color(&color).map_err(invalid)?;
    let made = db::pool::with_user_db(&pool, &session.user_hash, move |c| {
        let Some(id) = store::create_local_list(c, &name, &color)? else { return Ok(None) };
        store::list(c, id)
    })
    .await
    .map_err(db_err)?;
    let list = made.ok_or_else(|| task_error(TaskError::Limit))?;
    Ok((StatusCode::CREATED, Json(list)).into_response())
}

pub async fn update_list(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
    Json(b): Json<ListBody>,
) -> Result<Response, AppError> {
    let name = match b.name.as_deref() {
        Some(n) => Some(store::clean_list_name(n).ok_or_else(|| invalid("name"))?),
        None => None,
    };
    if let Some(c) = &b.color {
        store::check_color(c).map_err(invalid)?;
    }
    if b.view.as_deref().is_some_and(|v| !matches!(v, "list" | "board")) {
        return Err(invalid("view"));
    }
    let user = session.user_hash.clone();
    let list = db::pool::with_user_db(&pool, &session.user_hash, move |c| {
        // A shared board's name is its title in the room (managers).
        if let Some(n) = name.as_deref()
            && store::list_kind(c, id)?.as_deref() == Some("matrix")
        {
            let mut p = serde_json::Map::new();
            p.insert("title".into(), serde_json::json!(n));
            if crate::tasks::shared::set_board_fields(c, id, p)?.is_ok() {
                crate::tasks::shared::wake(&user);
            }
        }
        if !store::update_list(c, id, name.as_deref(), b.color.as_deref(), b.view.as_deref())? {
            return Ok(None);
        }
        store::list(c, id)
    })
    .await
    .map_err(db_err)?
    .ok_or_else(|| task_error(TaskError::NotFound))?;
    Ok(Json(list).into_response())
}

pub async fn delete_list(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let (kind, deleted) = db::pool::with_user_db(&pool, &session.user_hash, move |c| {
        let kind = store::list_kind(c, id)?;
        let deleted = store::delete_local_list(c, id)?;
        Ok::<_, db::DbError>((kind, deleted))
    })
    .await
    .map_err(db_err)?;
    match (kind.as_deref(), deleted) {
        (None, _) => Err(task_error(TaskError::NotFound)),
        (Some("local"), true) => Ok(Json(serde_json::json!({ "status": "deleted" })).into_response()),
        _ => Err(AppError::BadRequest("A synced list is switched off on its account instead".to_string()).with_code(codes::LIST_REMOTE)),
    }
}

// ---------------------------------------------------------------------------
// Boards
// ---------------------------------------------------------------------------

pub async fn get_board(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let view = db::pool::with_user_db(&pool, &session.user_hash, move |c| board::load(c, id)).await.map_err(db_err)?;
    Ok(Json(view.ok_or_else(|| task_error(TaskError::NotFound))?).into_response())
}

#[derive(Deserialize)]
pub struct LayoutBody {
    columns: Vec<board::ColumnInput>,
}

pub async fn put_board(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
    Json(b): Json<LayoutBody>,
) -> Result<Response, AppError> {
    Ok(Json(ops::set_board(&pool, &session.user_hash, id, b.columns).await?).into_response())
}

pub async fn place_task(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
    Json(b): Json<ops::Placing>,
) -> Result<Response, AppError> {
    Ok(Json(ops::place(&pool, &session.user_hash, &id, b).await?).into_response())
}

// ---------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------

pub async fn list_tasks(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Query(q): Query<TasksQuery>,
) -> Result<Response, AppError> {
    let tasks = ops::list(&pool, &session.user_hash, q).await?;
    Ok(Json(serde_json::json!({ "tasks": tasks })).into_response())
}

pub async fn create_task(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(b): Json<TaskBody>,
) -> Result<Response, AppError> {
    Ok((StatusCode::CREATED, Json(ops::create(&pool, &session, b).await?)).into_response())
}

pub async fn update_task(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
    Json(b): Json<TaskBody>,
) -> Result<Response, AppError> {
    Ok(Json(ops::update(&pool, &session, &id, b).await?).into_response())
}

pub async fn delete_task(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    ops::delete(&pool, &session.user_hash, &id).await?;
    Ok(Json(serde_json::json!({ "status": "deleted" })).into_response())
}

pub async fn task_mail(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let reader = session.clone();
    let found = db::pool::with_user_db(&pool, &session.user_hash, move |c| {
        let Some(t) = store::task(c, &id)? else { return Ok::<_, db::DbError>(None) };
        Ok(Some(tasks::find_mail(c, &t, |f| crate::routes::messages::may_read(&reader, f).is_ok())?))
    })
    .await
    .map_err(db_err)?
    .ok_or_else(|| task_error(TaskError::NotFound))?;
    match found {
        Some((folder, uid)) => {
            let folder_id = FolderCipher::new(&session.folder_key).encrypt(&folder);
            Ok(Json(serde_json::json!({ "folder": folder, "folder_id": folder_id, "uid": uid })).into_response())
        }
        None => Err(AppError::NotFound("The email is no longer there".to_string()).with_code(codes::MAIL_GONE)),
    }
}

// ---------------------------------------------------------------------------
// Google
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct SwitchBody {
    pub enabled: bool,
    /// Switching off: keep the tasks in Rave as a list of its own (default).
    #[serde(default = "yes")]
    pub keep: bool,
}

fn yes() -> bool {
    true
}

fn google() -> Result<crate::tasks::google::GoogleTasks<'static>, AppError> {
    crate::calendar::google::global()
        .map(|g| crate::tasks::google::GoogleTasks::new(g))
        .ok_or_else(|| AppError::ServiceUnavailable("Google is not set up on this server".to_string()).with_code(codes::UNAVAILABLE))
}

async fn google_view(pool: &db::pool::DbPoolManager, user: &str, account: i64) -> Result<crate::tasks::google::GoogleTasksView, AppError> {
    db::pool::with_user_db(pool, user, move |c| crate::tasks::google::view(c, account)).await.map_err(db_err)
}

pub async fn set_google(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(account): Path<i64>,
    Json(b): Json<SwitchBody>,
) -> Result<Response, AppError> {
    let needs_scope = google()?.set_enabled(&pool, &session.user_hash, account, b.enabled, b.keep).await.map_err(task_error)?;
    let view = google_view(&pool, &session.user_hash, account).await?;
    Ok(Json(serde_json::json!({ "tasks": view, "needs_scope": needs_scope })).into_response())
}

pub async fn set_google_list(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path((account, list)): Path<(i64, i64)>,
    Json(b): Json<SwitchBody>,
) -> Result<Response, AppError> {
    let found = google()?.set_list(&pool, &session.user_hash, account, list, b.enabled, b.keep).await.map_err(task_error)?;
    if !found {
        return Err(task_error(TaskError::NotFound));
    }
    let view = google_view(&pool, &session.user_hash, account).await?;
    Ok(Json(serde_json::json!({ "tasks": view, "needs_scope": view.status.as_deref() == Some("needs_scope") })).into_response())
}


/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, put, patch};

    Routes::new()
        .route("/tasks", get(list_tasks).post(create_task))
        .demo_capped(Method::POST, Demo::Write, "tasks", 300)
        .route("/tasks/lists", get(lists).post(create_list))
        .demo_capped(Method::POST, Demo::Write, "task_lists", 20)
        .route("/tasks/lists/{id}", put(update_list).delete(delete_list))
        .demo(Method::PUT, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route("/tasks/lists/{id}/board", get(get_board).put(put_board))
        .demo(Method::PUT, Demo::Write)
        .route("/tasks/google/{account}", put(set_google))
        .route("/tasks/google/{account}/lists/{list}", put(set_google_list))
        .route("/tasks/{id}", patch(update_task).delete(delete_task))
        .demo(Method::PATCH, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route("/tasks/{id}/mail", get(task_mail))
        .route("/tasks/{id}/place", put(place_task))
        .demo(Method::PUT, Demo::Write)
        .authed()
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::calendar::http::{codes as http_codes, FetchFail};

    fn code_of(e: TaskError) -> &'static str {
        task_error(e).error_code()
    }

    #[test]
    fn a_server_out_of_reach_is_not_a_refusal() {
        assert_eq!(code_of(TaskError::Server(FetchFail::new(http_codes::CONNECT))), codes::SERVER_UNREACHABLE);
        assert_eq!(code_of(TaskError::Server(FetchFail::new(http_codes::TIMEOUT))), codes::SERVER_UNREACHABLE);
        assert_eq!(code_of(TaskError::Server(FetchFail::new(http_codes::HTTP_STATUS))), codes::SERVER);
    }
}
