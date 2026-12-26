//! Comments on tasks and cards (`crate::tasks::comments`, docs/tasks.md
//! "Comments"). Below `/api/tasks`:
//!
//! - `GET /{id}/comments` → `{shared, room, account, thread, comments}`,
//!   oldest first. On a shared board (`shared`: true) the comments are the
//!   card's thread in the board's room (`room`, `account`; `thread` its root
//!   or null before the first comment), in the shape of the chat's timeline
//!   messages (`event_id, sender, sender_name, sender_avatar, own, ts, kind,
//!   body, formatted, msgtype, filename, media`) plus `mentions` (Matrix
//!   IDs), `via` (`agent` or null) and `root`; files come from
//!   `GET /api/chat/rooms/{room}/media/{event_id}`. On any other list they
//!   are Rave's own: `{event_id (the comment's id), own: true, ts, kind:
//!   "message", body, via}`.
//! - `POST /{id}/comments` `{body, formatted?, plain?, mentions?}` → 201
//!   `{comment}` (another list) or `{event_id, thread}` (a shared board: sent
//!   into the card's thread, which is started when it has none). `body` is
//!   Markdown (`formatted`: the chat composer's HTML, `body` then its plain
//!   fallback; `plain`: as typed); at most 4 000 characters.
//! - `DELETE /{id}/comments/{comment}`: a comment of a list that is not
//!   shared (a board's comment is deleted as a chat message:
//!   `DELETE /api/chat/rooms/{room}/events/{event_id}`).
//! - `POST /{id}/comments/thread` → `{room, account, thread}`: the card's
//!   thread root, started when it has none (attachments are sent with the
//!   chat's `POST /api/chat/rooms/{room}/attachments`, `thread` = this root).
//! - `GET /{id}/history` → `{history: [{event_id, sender, sender_name, ts,
//!   action, ...}]}`, oldest first (`crate::tasks::comments::history`); empty
//!   for a list that is not shared.
//! - `GET /lists/{id}/activity?from=&limit=&kinds=&sender=` → `{entries:
//!   [{event_id, sender, sender_name, own, ts, action, kind, card, task_id,
//!   title, via, ...}], next}`: a shared board's activity log, newest first
//!   (`crate::tasks::activity`): the card history's entries and comments
//!   (`action` `comment`, `body` clipped, `utd` when not decrypted), of
//!   every card; `task_id` null for a card no longer on the board. `kinds`
//!   (comma-separated `created, moved, comment, assigned, deleted, edited,
//!   archived`) and `sender` (a Matrix ID) filter it; `next` is the `from`
//!   for older entries (null: the start of the board).
//! - `GET`/`PUT /lists/{id}/notify` `{level}`: a shared board's
//!   notifications for the user, `off`, `me` (what concerns them: the
//!   default) or `all` (also everyone else's changes, bundled); `GET` also
//!   gives `enabled` (any level but off), and `PUT {enabled}` still works
//!   (on is `me`).

use std::sync::Arc;

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::tasks::comments;
use crate::tasks::ops::{ActivityQuery, CommentBody, Place, activity_for, add_for, db_err, list_for, place_of, shared_list};
#[cfg(feature = "matrix")]
use crate::tasks::ops::room_of;
#[cfg(not(feature = "matrix"))]
use crate::tasks::ops::no_chat;

pub async fn list(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    Ok(Json(list_for(&pool, &session.user_hash, &id).await?).into_response())
}

pub async fn add(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
    Json(b): Json<CommentBody>,
) -> Result<Response, AppError> {
    let v = add_for(&pool, &session.user_hash, &id, b, false).await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

pub async fn delete(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path((id, comment)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let gone = db::pool::with_user_db(&pool, &session.user_hash, move |c| comments::delete_local(c, &id, &comment)).await.map_err(db_err)?;
    if !gone {
        return Err(AppError::NotFound("No such comment".to_string()));
    }
    Ok(Json(json!({ "status": "deleted" })).into_response())
}

pub async fn thread(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    match place_of(&pool, &session.user_hash, &id).await? {
        Place::Local => Err(AppError::BadRequest("This list is not shared".to_string())),
        #[cfg(feature = "matrix")]
        Place::Card(at) => {
            let (c, room) = room_of(&session.user_hash, &at).await?;
            let root = crate::matrix::board_comments::ensure_root(&c, &room, &pool, &session.user_hash, &at).await.map_err(|e| {
                tracing::warn!(error = %e, "Boards: no comment thread");
                AppError::ServiceUnavailable("The comment thread could not be started".to_string())
            })?;
            Ok(Json(json!({ "room": at.room_id, "account": at.account, "thread": root })).into_response())
        }
        #[cfg(not(feature = "matrix"))]
        Place::Card(_) => Err(no_chat()),
    }
}

pub async fn history(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    match place_of(&pool, &session.user_hash, &id).await? {
        Place::Local => Ok(Json(json!({ "history": [] })).into_response()),
        #[cfg(feature = "matrix")]
        Place::Card(at) => {
            let (c, room) = room_of(&session.user_hash, &at).await?;
            let h = crate::matrix::board_comments::read_history(&c, &room, &pool, &session.user_hash, &at).await.map_err(db_err)?;
            Ok(Json(json!({ "history": h })).into_response())
        }
        #[cfg(not(feature = "matrix"))]
        Place::Card(_) => Err(no_chat()),
    }
}

pub async fn activity(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(list): Path<i64>,
    axum::extract::Query(q): axum::extract::Query<ActivityQuery>,
) -> Result<Response, AppError> {
    Ok(Json(activity_for(&pool, &session.user_hash, list, q).await?).into_response())
}

fn notify_json(level: comments::Level) -> Value {
    json!({ "level": level, "enabled": level != comments::Level::Off })
}

/// The board's notification level for the user: `{level: off|me|all,
/// enabled}` (`enabled`: any level but off, as before levels).
pub async fn get_notify(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(list): Path<i64>,
) -> Result<Response, AppError> {
    shared_list(&pool, &session.user_hash, list).await?;
    let level = db::pool::with_user_db(&pool, &session.user_hash, move |c| comments::notify_level(c, list)).await.map_err(db_err)?;
    Ok(Json(notify_json(level)).into_response())
}

/// Every shared board's notification level for the user:
/// `{boards: [{list_id, name, level}]}` (Settings → Notifications).
pub async fn board_levels(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let boards = db::pool::with_user_db(&pool, &session.user_hash, comments::board_levels).await.map_err(db_err)?;
    Ok(Json(json!({ "boards": boards })).into_response())
}

/// `{level}`, or (as before levels) `{enabled}`: on is `me`.
#[derive(Deserialize)]
pub struct NotifyBody {
    pub level: Option<comments::Level>,
    pub enabled: Option<bool>,
}

pub async fn set_notify(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(list): Path<i64>,
    Json(b): Json<NotifyBody>,
) -> Result<Response, AppError> {
    let level = match (b.level, b.enabled) {
        (Some(l), _) => l,
        (None, Some(true)) => comments::Level::Me,
        (None, Some(false)) => comments::Level::Off,
        (None, None) => return Err(AppError::BadRequest("level: off, me or all".to_string())),
    };
    shared_list(&pool, &session.user_hash, list).await?;
    db::pool::with_user_db(&pool, &session.user_hash, move |c| comments::set_notify_level(c, list, level)).await.map_err(db_err)?;
    Ok(Json(notify_json(level)).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, delete};

    Routes::new()
        .route("/tasks/{id}/comments", get(list).post(add))
        .demo_capped(Method::POST, Demo::Write, "task_comments", 300)
        .route("/tasks/{id}/comments/thread", post(thread))
        .route("/tasks/{id}/comments/{comment}", delete(self::delete))
        .demo(Method::DELETE, Demo::Write)
        .route("/tasks/{id}/history", get(history))
        .route("/tasks/lists/{id}/notify", get(get_notify).put(set_notify))
        .route("/tasks/boards/notify", get(board_levels))
        .route("/tasks/lists/{id}/activity", get(activity))
        .authed()
}
