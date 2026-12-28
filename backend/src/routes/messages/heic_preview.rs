//! `GET /api/messages/{folder}/{uid}/attachments/{index}/preview.jpg`: a
//! HEIC/HEIF attachment (an iPhone photo), a Photoshop file (PSD/PSB, its
//! composite) or a JPEG 2000 file as JPEG for the preview, since only Safari
//! shows HEIC and no browser PSD or (any longer) JPEG 2000. Converted by the
//! OCR worker process (`crate::ocr::render`; HEIC with cargo feature `heic`,
//! capability `heic_preview`; PSD and JPEG 2000 in every build,
//! capabilities `psd_preview` and `jp2_preview`), never in the server.

use std::sync::Arc;

use axum::Extension;
use axum::extract::Path;
use axum::response::Response;

use super::office_preview::pdf_stem;
use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::imap::client::ImapClient;

/// A picture as JPEG for the preview (rave-files-app), shared with Files.
pub(crate) use rave_files_app::web::preview::heic_jpeg;

pub async fn preview_jpg(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<crate::db::pool::DbPoolManager>>,
    Path((folder_id, uid, attachment_id)): Path<(FolderId, u32, String)>,
) -> Result<Response, AppError> {
    let (index, attachment) = super::fetch_attachment(&session, &imap_client, &db_pool_manager, &folder_id, uid, &attachment_id).await?;
    let stem = attachment.filename.as_deref().map(pdf_stem).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("attachment_{index}"));
    // The attachment never changes: the browser may keep the JPEG a while.
    heic_jpeg(&session.user_hash, &attachment.data, &stem, None).await
}
