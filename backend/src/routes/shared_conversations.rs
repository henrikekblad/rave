//! A shared mailbox's conversations for its members (board #262,
//! `crate::shared_mailbox::assign` and `::presence`):
//!
//! - `GET  /api/shared-mailboxes/{id}/members`         the members (who a conversation can go to)
//! - `POST /api/shared-mailboxes/{id}/conversations`   assignments and answers of conversations (thread keys)
//! - `POST /api/shared-mailboxes/assign`               assign list rows' conversations, or unassign them
//! - `GET  /api/shared-mailboxes/{id}/presence`        who has a conversation open or is replying
//! - `POST /api/shared-mailboxes/{id}/presence`        this window has one open (heartbeat)
//! - `POST /api/shared-mailboxes/{id}/presence/leave`  this window closed it
//!
//! Only for members of the mailbox: anyone else gets 404, as for a mailbox
//! that is not there. Members see each other's logins here (to assign, and
//! to see who is reading); outside these routes only administrators do.

use std::sync::Arc;

use axum::extract::Path;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::db;
use crate::db::shared_mailbox_names::SharedRoot;
use crate::db::shared_mailboxes::Role;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::realtime::events::EventBus;
use crate::shared_mailbox::assign::{self, MAX_THREADS};
use crate::shared_mailbox::presence::{self, Present, State};

/// The mailbox `id` when the session's user is a member of it (404 otherwise).
fn member_root(session: &SessionState, id: i64) -> Result<SharedRoot, AppError> {
    let root = crate::shared_mailbox::names::root_by_id(id).ok_or_else(|| AppError::NotFound("No such shared mailbox".into()))?;
    crate::messages::access::may_read(session, &root.prefix()).map_err(|_| AppError::NotFound("No such shared mailbox".into()))?;
    Ok(root)
}

#[derive(Serialize)]
struct MemberView {
    login: String,
    role: Role,
}

/// `GET /api/shared-mailboxes/{id}/members`: the active members, by login.
async fn members(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<db::server::ServerDb>>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    member_root(&session, id)?;
    let members = assign::active_members(&server_db, id).await.map_err(AppError::InternalError)?;
    let view: Vec<MemberView> = members.into_iter().map(|(login, role)| MemberView { login, role }).collect();
    Ok(Json(serde_json::json!({ "members": view })).into_response())
}

#[derive(Deserialize)]
struct ConversationsBody {
    /// Conversations by thread key (the list rows' `thread_key`).
    #[serde(default)]
    threads: Vec<String>,
    /// Or by messages of one of the mailbox's folders (the reading pane):
    /// their keys come back in `rows`.
    #[serde(default)]
    folder_id: Option<FolderId>,
    #[serde(default)]
    uids: Vec<u32>,
}

#[derive(Serialize)]
struct RowThread {
    uid: u32,
    thread: String,
}

/// `POST /api/shared-mailboxes/{id}/conversations`: the assignments and
/// answers of these conversations (only those with either), and the thread
/// key of each message asked for by its uid.
async fn conversations(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<db::server::ServerDb>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
    Json(body): Json<ConversationsBody>,
) -> Result<Response, AppError> {
    let root = member_root(&session, id)?;
    if body.threads.len() + body.uids.len() > MAX_THREADS {
        return Err(AppError::BadRequest(format!("At most {MAX_THREADS} conversations")));
    }
    let mut threads: Vec<String> = body.threads.into_iter().filter(|t| presence::valid_thread(t)).collect();
    let mut rows: Vec<RowThread> = Vec::new();
    if let Some(folder_id) = &body.folder_id {
        let folder = crate::messages::access::folder_for(&session, folder_id)?;
        if !root.contains(&folder) {
            return Err(AppError::BadRequest("The folder is not in this shared mailbox".into()));
        }
        let uids = body.uids.clone();
        rows = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
            let mut out = Vec::new();
            for uid in uids {
                if let Some((thread, _)) = db::mute::thread_of(conn, &folder, uid)? {
                    out.push(RowThread { uid, thread });
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?;
        threads.extend(rows.iter().map(|r| r.thread.clone()));
    }
    threads.sort();
    threads.dedup();
    let conversations = assign::conversations(&server_db, id, threads).await?;
    Ok(Json(serde_json::json!({ "conversations": conversations, "rows": rows })).into_response())
}

#[derive(Deserialize)]
pub struct AssignBody {
    /// The folder the rows are in.
    pub folder_id: FolderId,
    /// One UID per conversation (the list rows).
    pub uids: Vec<u32>,
    /// The member's login; null or left out: nobody.
    #[serde(default)]
    pub assignee: Option<String>,
}

/// `POST /api/shared-mailboxes/assign`: the rows' conversations to a member,
/// or to nobody. Members with *Can edit* only.
pub async fn assign_rows(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<db::server::ServerDb>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Json(body): Json<AssignBody>,
) -> Result<Response, AppError> {
    let folder = crate::messages::access::cipher_for(&session).decrypt(&body.folder_id)?;
    let changed = assign::assign(&server_db, &db_pool_manager, &event_bus, &session, &folder, &body.uids, body.assignee.as_deref()).await?;
    Ok(Json(changed).into_response())
}

#[derive(Serialize)]
struct PresenceView {
    people: Vec<Present>,
    /// How often a window says it still has the conversation open (seconds).
    heartbeat_secs: u64,
}

fn presence_view(people: Vec<Present>) -> Response {
    Json(PresenceView { people, heartbeat_secs: presence::HEARTBEAT_SECS }).into_response()
}

/// `GET /api/shared-mailboxes/{id}/presence`
async fn presence_now(Extension(session): Extension<SessionState>, Path(id): Path<i64>) -> Result<Response, AppError> {
    member_root(&session, id)?;
    Ok(presence_view(presence::snapshot(id)))
}

#[derive(Deserialize)]
struct HeartbeatBody {
    /// The window's own id (made up per tab).
    client: String,
    thread: String,
    state: State,
}

fn bad_client(client: &str) -> Result<(), AppError> {
    if presence::valid_client(client) { Ok(()) } else { Err(AppError::BadRequest("Invalid client id".into())) }
}

/// `POST /api/shared-mailboxes/{id}/presence`: this window has `thread` open
/// (or writes a reply to it). Changes go to the members.
async fn heartbeat(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<db::server::ServerDb>>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Path(id): Path<i64>,
    Json(body): Json<HeartbeatBody>,
) -> Result<Response, AppError> {
    member_root(&session, id)?;
    bad_client(&body.client)?;
    if !presence::valid_thread(&body.thread) {
        return Err(AppError::BadRequest("Invalid conversation".into()));
    }
    if let Some(people) = presence::heartbeat_at(id, &session.email, &body.client, &body.thread, body.state, std::time::Instant::now()) {
        let hashes = assign::member_hashes(&server_db, id).await;
        presence::announce(&event_bus, &hashes, id, people).await;
    }
    Ok(presence_view(presence::snapshot(id)))
}

#[derive(Deserialize)]
struct LeaveBody {
    client: String,
}

/// `POST /api/shared-mailboxes/{id}/presence/leave`
async fn leave(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<db::server::ServerDb>>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Path(id): Path<i64>,
    Json(body): Json<LeaveBody>,
) -> Result<Response, AppError> {
    member_root(&session, id)?;
    bad_client(&body.client)?;
    if let Some(people) = presence::leave(id, &session.email, &body.client) {
        let hashes = assign::member_hashes(&server_db, id).await;
        presence::announce(&event_bus, &hashes, id, people).await;
    }
    Ok(presence_view(presence::snapshot(id)))
}

/// This module's routes (`routes::registry`): signed in, with CSRF; never
/// in the demo (it has no shared mailboxes).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post};

    Routes::new()
        .route("/shared-mailboxes/{id}/members", get(members))
        .demo_hidden()
        .route("/shared-mailboxes/{id}/conversations", post(conversations))
        .demo_hidden()
        .route("/shared-mailboxes/assign", post(assign_rows))
        .demo_hidden()
        .route("/shared-mailboxes/{id}/presence", get(presence_now).post(heartbeat))
        .demo_hidden()
        .route("/shared-mailboxes/{id}/presence/leave", post(leave))
        .demo_hidden()
        .authed()
}
