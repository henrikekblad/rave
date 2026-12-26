use std::sync::Arc;

use axum::extract::Path as AxumPath;
use axum::extract::Multipart;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Serialize;

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::error::AppError;

use crate::drafts::attachments::{stage_files, NewDraftFile, MAX_ATTACHMENT_SIZE};
use crate::drafts::paths as draft_paths;

/// One upload request: one file at the most size, with the multipart framing
/// (the app puts files up one a request, so a proxy's limit in front fits).
pub(crate) const MAX_UPLOAD_BODY: usize = MAX_ATTACHMENT_SIZE + 1024 * 1024;

#[derive(Debug, Serialize)]
struct AttachmentItem {
    id: String,
    filename: String,
    content_type: String,
    size: i64,
    created_at: String,
}

#[derive(Debug, Serialize)]
struct DeleteResponse {
    status: String,
}

/// Handler for `GET /api/drafts/{draft_uuid}/attachments`.
///
/// Returns all staged attachments for the given draft UUID.
pub async fn list_attachments(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    AxumPath(draft_uuid): AxumPath<String>,
) -> Result<Response, AppError> {
    let draft_uuid = draft_paths::parse_draft_id(&draft_uuid)?.to_string();
    let rows = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        db::drafts::get_draft_attachments(conn, &draft_uuid)
    })
    .await
    .map_err(AppError::from)?;

    let items: Vec<AttachmentItem> = rows
        .into_iter()
        .map(|a| AttachmentItem {
            id: a.id,
            filename: a.filename,
            content_type: a.content_type,
            size: a.size,
            created_at: a.created_at,
        })
        .collect();

    Ok(Json(serde_json::json!({ "attachments": items })).into_response())
}

/// Handler for `POST /api/drafts/{draft_uuid}/attachments`.
///
/// Accepts a multipart upload containing one or more files. Each file is
/// saved to disk and recorded in the `draft_attachments` table.
/// `add_draft_attachment` auto-creates the staging row so there is no
/// need to check for an existing draft record.
pub async fn upload_attachment(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    AxumPath(draft_id): AxumPath<String>,
    mut multipart: Multipart,
) -> Result<Response, AppError> {
    // Draft ids are client-supplied: validate before using them in a path.
    let draft_uuid = draft_paths::parse_draft_id(&draft_id)?;

    let mut files = Vec::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Invalid multipart data: {e}")))?
    {
        let filename = field
            .file_name()
            .unwrap_or("unnamed")
            .to_string();
        let content_type = field
            .content_type()
            .unwrap_or("application/octet-stream")
            .to_string();

        let data = field
            .bytes()
            .await
            .map_err(|e| AppError::BadRequest(format!("Failed to read field data: {e}")))?;

        if data.len() > MAX_ATTACHMENT_SIZE {
            return Err(AppError::BadRequest(format!(
                "File '{}' exceeds maximum size of 25 MB",
                filename
            ))
            .with_code(crate::error::codes::ATTACHMENT_TOO_LARGE)
            .with_detail(filename));
        }

        files.push(NewDraftFile { filename, content_type, data: data.into() });
    }

    if files.is_empty() {
        return Err(AppError::BadRequest("No files uploaded".to_string()));
    }

    let uploaded = stage_files(&config, &db_pool_manager, &session.user_hash, draft_uuid, files).await?;

    Ok(Json(serde_json::json!({
        "attachments": uploaded,
    }))
    .into_response())
}

/// Handler for `GET /api/drafts/{draft_id}/attachments/{attachment_id}/content`.
///
/// Serves the raw file content of a draft attachment for inline preview.
pub async fn get_attachment_content(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    AxumPath((draft_id, attachment_id)): AxumPath<(String, String)>,
) -> Result<Response, AppError> {
    let draft_id = draft_paths::parse_draft_id(&draft_id)?.to_string();
    let attachments = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        db::drafts::get_draft_attachments(conn, &draft_id)
    })
    .await
    .map_err(AppError::from)?;

    let attachment = attachments
        .iter()
        .find(|a| a.id == attachment_id)
        .ok_or_else(|| AppError::NotFound("Attachment not found".to_string()))?;

    let data = tokio::fs::read(&attachment.file_path)
        .await
        .map_err(|e| AppError::InternalError(format!("Failed to read attachment file: {e}")))?;

    // A forwarded attachment is someone else's file: served like one.
    let mut res = crate::routes::untrusted::file_response(data, &attachment.content_type, &attachment.filename);
    res.headers_mut()
        .insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("private, max-age=3600"));
    Ok(res)
}

/// Handler for `DELETE /api/drafts/{draft_id}/attachments/{attachment_id}`.
///
/// Removes an attachment from the database and deletes the file from disk.
pub async fn delete_attachment(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    AxumPath((draft_id, attachment_id)): AxumPath<(String, String)>,
) -> Result<Response, AppError> {
    let draft_id = draft_paths::parse_draft_id(&draft_id)?.to_string();
    // Get the attachment record so we can find the file path.
    let attachments = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let draft_id = draft_id.clone();
        move |conn| db::drafts::get_draft_attachments(conn, &draft_id)
    })
    .await
    .map_err(AppError::from)?;

    let attachment = attachments
        .iter()
        .find(|a| a.id == attachment_id)
        .ok_or_else(|| AppError::NotFound("Attachment not found".to_string()))?;

    // Delete file from disk (best-effort).
    let file_path = attachment.file_path.clone();
    if let Err(e) = tokio::fs::remove_file(&file_path).await {
        tracing::warn!(error = %e, path = %file_path, "Failed to delete attachment file from disk");
    }

    // Delete from DB.
    db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let attachment_id = attachment_id.clone();
        move |conn| db::drafts::delete_draft_attachment(conn, &attachment_id)
    })
    .await
    .map_err(AppError::from)?;

    Ok(Json(DeleteResponse {
        status: "deleted".to_string(),
    })
    .into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, delete};

    Routes::new()
        .route(
            "/drafts/{uuid}/attachments",
            // axum takes 2 MB by default; one file up to MAX_ATTACHMENT_SIZE a request.
            post(upload_attachment)
                .layer(axum::extract::DefaultBodyLimit::max(MAX_UPLOAD_BODY))
                .get(list_attachments),
        )
        .route(
            "/drafts/{uuid}/attachments/{attachment_id}",
            delete(delete_attachment),
        )
        .demo(Method::DELETE, Demo::Write)
        .route(
            "/drafts/{uuid}/attachments/{attachment_id}/content",
            get(get_attachment_content),
        )
        .authed()
}
