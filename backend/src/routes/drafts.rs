use std::sync::Arc;

use axum::extract::Path as AxumPath;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::db;
use crate::drafts::SaveDraftRequest;
use crate::error::AppError;

use super::AppServices;

// ---------------------------------------------------------------------------
// Request / Response types
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct SaveDraftResponse {
    status: String,
    /// UID of the saved copy in the Drafts folder (None if the append failed).
    #[serde(skip_serializing_if = "Option::is_none")]
    uid: Option<u32>,
}

#[derive(Debug, Serialize)]
struct DeleteResponse {
    status: String,
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

/// Request body for `POST /api/drafts/reply-for`.
#[derive(Debug, Deserialize)]
pub struct ReplyForRequest {
    pub message_id: String,
}

/// `POST /api/drafts/reply-for` — The staging row for a reply draft that
/// targets the given Message-ID: `{ "draft": { uuid, imap_uid, draft_folder_id } }`,
/// or `{ "draft": null }` when there is none. The reading pane asks for every
/// message it opens and most have no reply draft, so none is an answer, not a
/// 404 (which the browser logs as an error).
pub async fn get_reply_draft_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<ReplyForRequest>,
) -> Result<Response, AppError> {
    let found = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let staging = db::drafts::find_by_reply_message_id(conn, &body.message_id)?;
        let Some(staging) = staging else {
            return Ok(None);
        };
        let draft_folder_name = db::folders::find_folder_by_attribute(conn, "\\Drafts")
            .ok()
            .flatten()
            .unwrap_or_else(|| "Drafts".to_string());
        Ok(Some((staging, draft_folder_name)))
    })
    .await
    .map_err(AppError::InternalError)?;

    let draft = found.map(|(staging, draft_folder_name)| {
        let cipher = crate::folder_cipher::FolderCipher::new(&session.folder_key);
        serde_json::json!({
            "uuid": staging.uuid,
            "imap_uid": staging.imap_uid,
            "draft_folder_id": cipher.encrypt(&draft_folder_name),
        })
    });
    Ok(Json(serde_json::json!({ "draft": draft })).into_response())
}

/// `POST /api/drafts/{uuid}` — Save draft body to IMAP, replacing the previous
/// copy (`crate::drafts::save`).
pub async fn save_draft_handler(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    AxumPath(uuid): AxumPath<String>,
    Json(req): Json<SaveDraftRequest>,
) -> Result<Response, AppError> {
    let saved = crate::drafts::save(&session, &services, &uuid, req).await?;
    Ok(Json(SaveDraftResponse { status: "saved".to_string(), uid: saved.uid }).into_response())
}

/// `DELETE /api/drafts/{uuid}` — Discard a draft: expunge from IMAP and delete
/// staging (`crate::drafts::delete`).
pub async fn delete_draft_handler(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    AxumPath(uuid): AxumPath<String>,
) -> Result<Response, AppError> {
    crate::drafts::delete(&session, &services, &uuid).await?;
    Ok(Json(DeleteResponse { status: "deleted".to_string() }).into_response())
}


/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{post, delete};

    Routes::new()
        .route("/drafts/reply-for", post(get_reply_draft_handler))
        .demo(Method::POST, Demo::Write)
        .route("/drafts/{uuid}", post(save_draft_handler))
        .demo(Method::POST, Demo::Draft)
        .route("/drafts/{uuid}", delete(delete_draft_handler))
        .demo(Method::DELETE, Demo::Write)
        .authed()
}
