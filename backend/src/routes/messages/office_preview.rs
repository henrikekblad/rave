//! `GET /api/messages/{folder}/{uid}/attachments/{index}/preview.pdf`: an
//! office attachment as PDF for the preview (see `crate::office_preview`).

use std::sync::Arc;

use axum::Extension;
use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::Response;

use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::imap::client::ImapClient;
use crate::office_preview::{OfficePreview, looks_like, office_extension};

/// The previews' answers (rave-files-app), shared with Files, chat and notes.
pub(crate) use rave_files_app::web::preview::{busy, converted_pdf, pdf_stem, status};

pub async fn preview_pdf(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<crate::db::pool::DbPoolManager>>,
    Extension(converter): Extension<Option<Arc<OfficePreview>>>,
    Path((folder_id, uid, attachment_id)): Path<(FolderId, u32, String)>,
) -> Result<Response, AppError> {
    let Some(converter) = converter else {
        return Err(AppError::NotFound("Office previews are not enabled on this server".into()));
    };
    // Counted before the attachment is fetched from IMAP.
    let Some(_slot) = converter.begin(&session.user_hash) else {
        return Ok(busy(StatusCode::TOO_MANY_REQUESTS, "Other previews are still being converted", "5"));
    };
    let (index, attachment) = super::fetch_attachment(&session, &imap_client, &db_pool_manager, &folder_id, uid, &attachment_id).await?;

    let Some(ext) = office_extension(&attachment.content_type, attachment.filename.as_deref()).filter(|e| converter.handles(e)) else {
        return Err(status(StatusCode::UNSUPPORTED_MEDIA_TYPE, "PREVIEW_UNSUPPORTED_TYPE", "Not an office document"));
    };
    if attachment.data.is_empty() {
        return Err(status(StatusCode::UNPROCESSABLE_ENTITY, "PREVIEW_UNREADABLE", "The attachment is empty"));
    }
    if attachment.data.len() as u64 > converter.max_bytes {
        return Err(status(StatusCode::PAYLOAD_TOO_LARGE, "PREVIEW_TOO_LARGE", "The attachment is too large to preview"));
    }
    // LibreOffice goes by the content, not the name: an HTML file named
    // .doc would be read as HTML. Only files that start like their format.
    if !looks_like(ext, &attachment.data) {
        return Err(status(StatusCode::UNSUPPORTED_MEDIA_TYPE, "PREVIEW_UNSUPPORTED_TYPE", "Not an office document"));
    }

    let stem = attachment.filename.as_deref().map(pdf_stem).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("attachment_{index}"));
    converted_pdf(&session.user_hash, &db_pool_manager, &converter, ext, &attachment.data, &stem).await
}
