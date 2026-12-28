//! `GET .../video.mp4` of a mail attachment and of a chat video: a video
//! the browser cannot play as an MP4 it can (rave-files-app's
//! `web::video_preview`, which also answers Files'
//! `/api/files/{id}/video.mp4` and has the module's full description):
//!
//! - `/api/messages/{folder}/{uid}/attachments/{attachment_id}/video.mp4`
//! - `/api/chat/rooms/{id}/media/{event_id}/video.mp4` (a chat video)
//!
//! A chat video or mail attachment seen before is found by where it came
//! from ([`video_transcode::Source`]) and answered without fetching it again.

use std::sync::Arc;

use axum::Extension;
use axum::extract::Path;
use axum::http::HeaderMap;
use axum::response::Response;

/// The conversion's answers and Files' video route (rave-files-app), at their old paths.
pub use rave_files_app::web::video_preview::*;
use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::imap::client::ImapClient;
use crate::video_transcode::{self, Input, Source};

/// `GET /api/messages/{folder}/{uid}/attachments/{attachment_id}/video.mp4`.
pub async fn attachment(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<crate::db::pool::DbPoolManager>>,
    Extension(config): Extension<Arc<AppConfig>>,
    Path((folder_id, uid, attachment_id)): Path<(FolderId, u32, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if !video_transcode::available() {
        return Err(unavailable());
    }
    // Seen before under this message's UIDVALIDITY: answered without IMAP
    // when it is converted, being converted, or failed lately.
    let source = mail_source(&session, &db_pool_manager, &folder_id, uid, &attachment_id).await;
    if let Some(src) = &source
        && let Some(answer) = known(&config, &session.user_hash, src, &headers).await
    {
        return answer;
    }
    let (index, a) = super::messages::fetch_attachment(&session, &imap_client, &db_pool_manager, &folder_id, uid, &attachment_id).await?;
    if !crate::ocr::video::is_video(&a.content_type, a.filename.as_deref()) {
        return Err(not_a_video());
    }
    let stem = a.filename.as_deref().map(str::to_string).unwrap_or_else(|| format!("attachment_{index}"));
    let key = video_transcode::content_key(&a.data);
    respond(&config, &session.user_hash, &key, Input::Bytes(a.data), &stem, &headers, source.as_ref()).await
}

/// Where a mail attachment is, lasting: its folder's UIDVALIDITY known (else `None`).
async fn mail_source(
    session: &SessionState,
    db_pool_manager: &Arc<crate::db::pool::DbPoolManager>,
    folder_id: &FolderId,
    uid: u32,
    attachment_id: &str,
) -> Option<Source> {
    let folder = super::messages::cipher_for(session).decrypt(folder_id).ok()?;
    super::messages::may_read(session, &folder).ok()?;
    let part: usize = attachment_id.parse().ok()?;
    let name = folder.clone();
    let uid_validity = crate::db::pool::with_user_db(db_pool_manager, &session.user_hash, move |c| {
        Ok::<_, crate::db::DbError>(crate::db::folders::get_folder(c, &name)?.map_or(0, |f| f.uid_validity))
    })
    .await
    .ok()?;
    (uid_validity != 0).then(|| Source::mail(&folder, uid_validity, uid, part))
}

/// `GET /api/chat/rooms/{id}/media/{event_id}/video.mp4`: a video message's
/// file (or a file message that is a video), decrypted as the media route does.
#[cfg(feature = "matrix")]
pub async fn chat(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Path((id, event_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    use super::chat_media::{content_name, fetch_bytes, message_content};
    if !video_transcode::available() {
        return Err(unavailable());
    }
    let found = message_content(&session.user_hash, &id, &event_id).await?;
    let msgtype = found.msgtype.as_deref().ok_or_else(not_a_video)?;
    let name = content_name(&found.content);
    let mime = found.content["info"]["mimetype"].as_str().unwrap_or_default();
    if msgtype != "m.video" && !(msgtype == "m.file" && crate::ocr::video::is_video(mime, Some(&name))) {
        return Err(not_a_video());
    }
    // Seen before (this message, this file): answered without the download.
    let mxc = found.content["url"].as_str().or_else(|| found.content["file"]["url"].as_str());
    let source = mxc.map(|mxc| Source::chat(&id, &event_id, mxc));
    if let Some(src) = &source
        && let Some(answer) = known(&config, &session.user_hash, src, &headers).await
    {
        return answer;
    }
    let (data, _) = fetch_bytes(&found.client, msgtype, &found.content, false).await?;
    let key = video_transcode::content_key(&data);
    respond(&config, &session.user_hash, &key, Input::Bytes(data), &name, &headers, source.as_ref()).await
}
