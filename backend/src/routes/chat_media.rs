//! Files in chat (feature `matrix`): serving a media message's file or
//! thumbnail through the user's Matrix client (authenticated media,
//! encrypted attachments decrypted here, the SDK's media cache), and sending
//! files. See [`crate::matrix::media`] and the contract in
//! [`crate::routes::chat`].

use axum::extract::{Path, Query};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::Value;

pub(crate) use crate::matrix::media::content_name;
use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::matrix::media::{self, FetchError};
use crate::matrix::rooms::MEDIA_TYPES;
use crate::matrix::UserClient;
// Sending files, and the message a file is in: rave-chat's.
pub(crate) use rave_chat::routes::attachments::{message_content, MessageContent};
use rave_chat::routes::attachments::{attachment_body_limit, clean_filename, send_attachment, CHAT_FILE_NOT_ALLOWED, CHAT_FILE_TOO_LARGE};

#[derive(Deserialize)]
pub struct MediaQuery {
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    download: Option<String>,
    /// The name to download as (the web app names files the network sent
    /// without one, "WhatsApp Image 2026-12-10 at 15.22.33.jpg"); cleaned
    /// as any file name.
    #[serde(default)]
    name: Option<String>,
    /// The picture of the message's link preview with this index.
    #[serde(default)]
    preview: Option<usize>,
}

fn flag(v: &Option<String>) -> bool {
    matches!(v.as_deref(), Some("1" | "true"))
}

/// `GET /api/chat/rooms/{id}/media/{event_id}` (`?thumbnail=1`,
/// `?thumbnail=small` for a list's thumbnail, `?thumbnail=grid` for a tile's,
/// `?thumbnail=frame` for a video's poster, `?download=1`,
/// `?preview=<index>` for a link preview's picture): the
/// file of a media message or sticker in a joined room,
/// decrypted, with the headers of a mail attachment (sandboxed, `nosniff`,
/// inline only for passive types) and single byte ranges for players.
pub async fn media(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<std::sync::Arc<crate::config::AppConfig>>,
    Path((id, event_id)): Path<(String, String)>,
    Query(q): Query<MediaQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let found = message_content(&session.user_hash, &id, &event_id).await?;
    let content = &found.content;
    if let Some(index) = q.preview {
        return preview_image(&found.client, content, index).await;
    }
    let msgtype = found.msgtype.as_deref().ok_or_else(no_file)?;
    if q.thumbnail.as_deref() == Some("frame") {
        return video_poster(&config.data_dir, &session.user_hash, &id, &event_id, &found, msgtype).await;
    }
    if let Some(side) = match q.thumbnail.as_deref() {
        Some("small") => Some(media::LIST_THUMB),
        Some("grid") => Some(media::GRID_THUMB),
        _ => None,
    } {
        return small_thumbnail(&found.client, msgtype, content, side).await;
    }
    let (data, mime) = fetch_bytes(&found.client, msgtype, content, flag(&q.thumbnail)).await?;
    let name = q
        .name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| content_name(content));
    Ok(file_response(data, &mime, &clean_filename(&name), flag(&q.download), headers.get(header::RANGE)))
}

/// `?thumbnail=small|grid`: a list's (or tile's) thumbnail of a picture or video
/// ([`media::fetch_list_thumbnail`]), never the original; 404 when there is
/// none, and the list shows the file's icon.
async fn small_thumbnail(c: &UserClient, msgtype: &str, content: &Value, side: u32) -> Result<Response, AppError> {
    let name = content_name(content);
    let heic = crate::files::kinds::is_heic(content["info"]["mimetype"].as_str().unwrap_or_default(), &name);
    if !crate::search::chat::list_thumbnail(msgtype, content, heic) {
        return Err(no_file());
    }
    let (data, mime) = media::fetch_list_thumbnail(&c.client, msgtype, content, heic, side).await.map_err(fetch_error)?;
    Ok(file_response(data, mime, &clean_filename(&name), false, None))
}

/// Videos larger than this get no frame from the server (the whole file
/// would be downloaded for one picture): the player shows none until Play.
pub(crate) const MAX_FRAME_SOURCE: u64 = 50 * 1024 * 1024;
/// How long a poster that could not be made is not tried again.
const POSTER_FAILED_FOR: std::time::Duration = std::time::Duration::from_secs(600);
/// Posters that failed lately (by their cache path), at most this many.
const MAX_POSTER_FAILED: usize = 4096;

static POSTER_FAILED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, std::time::Instant>>> =
    std::sync::LazyLock::new(Default::default);

/// Whether the poster at `path` failed lately; noted with `fail`.
fn poster_failed(path: &std::path::Path, fail: bool) -> bool {
    let mut map = POSTER_FAILED.lock().unwrap_or_else(|e| e.into_inner());
    if fail {
        if map.len() >= MAX_POSTER_FAILED {
            map.retain(|_, at| at.elapsed() < POSTER_FAILED_FOR);
            if map.len() >= MAX_POSTER_FAILED {
                map.clear();
            }
        }
        map.insert(path.to_path_buf(), std::time::Instant::now());
        return true;
    }
    match map.get(path) {
        Some(at) if at.elapsed() < POSTER_FAILED_FOR => true,
        Some(_) => {
            map.remove(path);
            false
        }
        None => false,
    }
}

/// Whether `content` (`msgtype`) is a video: a video message, or a file
/// message that is one by its type or name.
pub(crate) fn video_message(msgtype: &str, content: &Value) -> bool {
    msgtype == "m.video"
        || (msgtype == "m.file" && crate::ocr::video::is_video(content["info"]["mimetype"].as_str().unwrap_or_default(), Some(&content_name(content))))
}

/// Whether the server may take a frame of the video in `content`: not
/// larger than [`MAX_FRAME_SOURCE`] by the size its sender noted.
pub(crate) fn frame_allowed(content: &Value) -> bool {
    content["info"]["size"].as_u64().is_none_or(|n| n <= MAX_FRAME_SOURCE)
}

/// `?thumbnail=frame`: what a video message's (or a video file message's)
/// player shows before it plays: the sender's thumbnail when there is one,
/// else a frame of the video by ffmpeg as Files makes its video thumbnails
/// (capability `video_thumbs`), at most 256 px, made once and kept with the
/// mail attachments' thumbnails ([`crate::files::mail_thumbs::chat_video_key`]).
/// The video is fetched for it once, at most
/// [`crate::files::mail_thumbs::PER_USER_FETCHES`] at a time per user, and
/// only up to [`MAX_FRAME_SOURCE`]; one that failed is not tried again for
/// [`POSTER_FAILED_FOR`]. 404 when there is none.
async fn video_poster(data_dir: &str, user: &str, room: &str, event_id: &str, found: &MessageContent, msgtype: &str) -> Result<Response, AppError> {
    use crate::files::{mail_thumbs, thumbs};
    let content = &found.content;
    let info = &content["info"];
    if !video_message(msgtype, content) {
        return Err(no_file());
    }
    let has_thumb = info["thumbnail_url"].as_str().is_some() || info["thumbnail_file"]["url"].as_str().is_some();
    if has_thumb {
        match fetch_bytes(&found.client, msgtype, content, true).await {
            Ok((data, mime)) if media::sniff_image(&data).is_some() => return Ok(poster_response(data, &mime)),
            Ok(_) => {}
            Err(e) => tracing::debug!(error = %e, "Chat: a video's own thumbnail failed, a frame instead"),
        }
    }
    if !crate::ocr::video::available() || !frame_allowed(content) {
        return Err(no_file());
    }
    let file = content["url"].as_str().or_else(|| content["file"]["url"].as_str()).ok_or_else(no_file)?;
    let dir = mail_thumbs::dir_for(data_dir, user).ok_or_else(no_file)?;
    let path = dir.join(mail_thumbs::chat_video_key(room, event_id, file));
    let cached = |t: Option<thumbs::Thumb>| t.map(|t| poster_response(t.bytes, t.mime)).ok_or_else(no_file);
    let io = |e: std::io::Error| {
        tracing::warn!(error = %e, "Chat: a video's poster could not be made");
        poster_failed(&path, true);
        AppError::InternalError("The thumbnail could not be made".into())
    };
    if let Some(t) = thumbs::read_cached(&path).await.map_err(io)? {
        return cached(t);
    }
    if poster_failed(&path, false) {
        return Err(no_file());
    }
    let _slot = mail_thumbs::fetch_slot(user).await;
    // Made by another request while this one waited.
    if let Some(t) = thumbs::read_cached(&path).await.map_err(io)? {
        return cached(t);
    }
    let (data, mime) = fetch_bytes(&found.client, msgtype, content, false).await.inspect_err(|_| {
        poster_failed(&path, true);
    })?;
    if data.len() as u64 > MAX_FRAME_SOURCE {
        // Its size was not noted: none for it (remembered as made).
        thumbs::write_cached(&path, &[]).await;
        return Err(no_file());
    }
    let may_cache = || false;
    let maker = thumbs::Maker { user, office: None, may_cache: &may_cache };
    let fresh = !path.exists();
    // Named as a video whatever the sender called it: the content decides.
    let made = thumbs::thumbnail(&maker, thumbs::Source::Bytes(&data), &mime, "video.mp4", &path).await.map_err(io)?;
    drop(data);
    if fresh && path.exists() {
        tokio::task::spawn_blocking(move || mail_thumbs::evict(&dir, mail_thumbs::CACHE_BYTES, mail_thumbs::MAX_ENTRIES, &path));
    }
    cached(made)
}

/// A poster picture: kept by the browser for an hour (a media edit may
/// change the file).
fn poster_response(data: Vec<u8>, mime: &str) -> Response {
    let mut res = file_response(data, mime, "poster.jpg", false, None);
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    res
}

fn no_file() -> AppError {
    AppError::NotFound("No such file".to_string())
}

/// The file (or its thumbnail) of a media content, decrypted, with its type.
pub(crate) async fn fetch_bytes(c: &UserClient, msgtype: &str, content: &Value, thumbnail: bool) -> Result<(Vec<u8>, String), AppError> {
    media::fetch(&c.client, msgtype, content, thumbnail).await.map_err(fetch_error)
}

fn fetch_error(e: FetchError) -> AppError {
    match e {
        FetchError::NotFound => no_file(),
        FetchError::TooLarge => AppError::Status {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            code: CHAT_FILE_TOO_LARGE,
            message: "This file is larger than this server serves".to_string(),
        },
        FetchError::Failed(e) => {
            tracing::warn!(error = %e, "Matrix: media download failed");
            AppError::Status { status: StatusCode::BAD_GATEWAY, code: "CHAT_MEDIA_FAILED", message: "The file could not be fetched".to_string() }
        }
    }
}

/// A chat file as Files saves or converts it: bytes, type, a clean name.
pub(crate) struct ChatFile {
    pub data: Vec<u8>,
    pub mime: String,
    pub name: String,
    pub account: crate::matrix::Account,
}

/// The file of an image, file, video or audio message (not a sticker) the
/// user may see.
pub(crate) async fn chat_file(user: &str, id: &str, event_id: &str) -> Result<ChatFile, AppError> {
    let found = message_content(user, id, event_id).await?;
    let msgtype = found.msgtype.as_deref().filter(|t| MEDIA_TYPES.contains(t)).ok_or_else(no_file)?;
    let (data, mime) = fetch_bytes(&found.client, msgtype, &found.content, false).await?;
    Ok(ChatFile { data, mime, name: clean_filename(&content_name(&found.content)), account: found.client.account })
}

/// `GET /api/chat/rooms/{id}/media/{event_id}/preview.pdf`: an office file
/// posted in a chat as PDF for the preview, through the converter (and
/// cache) mail attachments and Files use.
pub async fn preview_pdf(
    Extension(session): Extension<SessionState>,
    services: super::AppServices,
    Path((id, event_id)): Path<(String, String)>,
) -> Result<Response, AppError> {
    use super::messages::office_preview::{busy, converted_pdf, pdf_stem, status as preview_status};
    use crate::office_preview::{looks_like, office_extension};
    let Some(converter) = services.office_preview.clone() else {
        return Err(AppError::NotFound("Office previews are not enabled on this server".into()));
    };
    let Some(_slot) = converter.begin(&session.user_hash) else {
        return Ok(busy(StatusCode::TOO_MANY_REQUESTS, "Other previews are still being converted", "5"));
    };
    let file = chat_file(&session.user_hash, &id, &event_id).await?;
    let Some(ext) = office_extension(&file.mime, Some(&file.name)).filter(|e| converter.handles(e)) else {
        return Err(preview_status(StatusCode::UNSUPPORTED_MEDIA_TYPE, "PREVIEW_UNSUPPORTED_TYPE", "Not an office document"));
    };
    if file.data.is_empty() {
        return Err(preview_status(StatusCode::UNPROCESSABLE_ENTITY, "PREVIEW_UNREADABLE", "The file is empty"));
    }
    if file.data.len() as u64 > converter.max_bytes {
        return Err(preview_status(StatusCode::PAYLOAD_TOO_LARGE, "PREVIEW_TOO_LARGE", "The file is too large to preview"));
    }
    // LibreOffice goes by the content, not the name.
    if !looks_like(ext, &file.data) {
        return Err(preview_status(StatusCode::UNSUPPORTED_MEDIA_TYPE, "PREVIEW_UNSUPPORTED_TYPE", "Not an office document"));
    }
    let stem = Some(pdf_stem(&file.name)).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "file".to_string());
    converted_pdf(&session.user_hash, &services.db_pool_manager, &converter, ext, &file.data, &stem).await
}

/// The largest HTML file shown as an email (#191); a larger one is only
/// downloaded.
const MAX_EMAIL_HTML: usize = 2 * 1024 * 1024;

/// An HTML file in a chat shown as an email (#191): its HTML as the reading
/// pane gets a mail's, and what the user's settings do with it.
#[derive(serde::Serialize)]
struct ChatEmail {
    html: String,
    /// Settings → Reading → Remote images for a sender Rave does not know.
    remote_images: crate::remote_images::RemoteImages,
    email_theme: Option<crate::email_theme::EmailTheme>,
}

/// `GET /api/chat/rooms/{id}/media/{event_id}/email`: a file message's HTML
/// (an email a Slack channel got, which the bridge passes on as a file) to
/// show as a mail is shown: remote images pointed at the image proxy and
/// links at the link proxy when they are on, with the user's remote image
/// decision. The file carries no sender, so *known* holds the images back
/// as for a stranger. The web app shows it in the mail's sandboxed frame;
/// nothing here makes it safe to put in a page of its own. Any file message
/// is served (the web app also goes by the content); up to
/// [`MAX_EMAIL_HTML`], read as UTF-8.
pub async fn email(
    Extension(session): Extension<SessionState>,
    services: super::AppServices,
    Path((id, event_id)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let too_large = || AppError::Status {
        status: StatusCode::PAYLOAD_TOO_LARGE,
        code: CHAT_FILE_TOO_LARGE,
        message: "This file is too large to show as an email".to_string(),
    };
    let found = message_content(&session.user_hash, &id, &event_id).await?;
    if found.msgtype.as_deref() != Some("m.file") {
        return Err(no_file());
    }
    // At most MAX_EMAIL_HTML is read, whatever size the message declares
    // (or none): the homeserver's size is asked first.
    let (data, _) = match media::fetch_at_most(&found.client.client, &found.content, MAX_EMAIL_HTML as u64).await {
        Ok(got) => got,
        Err(FetchError::TooLarge) => return Err(too_large()),
        Err(e) => return Err(fetch_error(e)),
    };
    let html = String::from_utf8_lossy(&data).into_owned();
    let base = services.config.base_path.as_deref().unwrap_or("");
    let proxy = crate::image_proxy::global();
    let html = match proxy {
        Some(p) => p.rewrite_html(&html, &session.user_hash, base).html,
        None => html,
    };
    let html = match &services.link_proxy_secret {
        Some(secret) => crate::link_proxy::rewrite_html_links(&html, &secret.0, &session.user_hash, base),
        None => html,
    };
    let email_theme = crate::email_theme::detect_email_theme(&html);
    let proxy_on = proxy.is_some();
    // No address: *proxy* loads them, *known* and *never* ask. A failure asks (the safe side).
    let remote_images = crate::db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| {
        crate::remote_images::decide(conn, "", proxy_on)
    })
    .await
    .unwrap_or(crate::remote_images::RemoteImages::Ask);
    Ok(Json(ChatEmail { html, remote_images, email_theme }).into_response())
}

/// Avatar thumbnail sizes the web app asks for (CSS pixels 24–48 at 1× and
/// 2×); anything else is the larger.
const AVATAR_SIZES: [u32; 2] = [48, 96];
/// A server that cannot make a thumbnail: the picture itself, up to this.
const MAX_AVATAR_FILE: usize = 2 * 1024 * 1024;
/// Avatars never change under an `mxc://` URI: kept for 30 days.
const AVATAR_CACHE: &str = "private, max-age=2592000, immutable";

#[derive(Deserialize)]
pub struct AvatarQuery {
    #[serde(default)]
    account: crate::matrix::Account,
    mxc: String,
    #[serde(default)]
    size: Option<u32>,
}

/// The `ETag` of an avatar: the URI and size it was made for (the bytes
/// under an `mxc://` URI do not change).
fn avatar_etag(mxc: &str, size: u32) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(mxc.as_bytes());
    h.update(size.to_be_bytes());
    let d = h.finalize();
    format!("\"{}\"", d[..12].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// `GET /api/chat/avatar?account=main|external&mxc=mxc://…&size=48|96`: a
/// person's or room's picture as a square thumbnail (cropped), fetched by
/// the user's own client of that account (authenticated media, so only what
/// the account could fetch anyway) through the SDK's media cache. Only PNG,
/// JPEG, WebP and GIF by their bytes (no SVG); hardened as chat media,
/// cached privately with an `ETag`.
pub async fn avatar(
    Extension(session): Extension<SessionState>,
    Query(q): Query<AvatarQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if !crate::matrix::rooms::valid_mxc(&q.mxc) {
        return Err(AppError::BadRequest("bad mxc URI".to_string()));
    }
    let size = q.size.filter(|s| AVATAR_SIZES.contains(s)).unwrap_or(AVATAR_SIZES[1]);
    let c = super::chat::account_client(&session.user_hash, q.account).await?;
    let etag = avatar_etag(&q.mxc, size);
    let fresh = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
    if fresh {
        let mut res = StatusCode::NOT_MODIFIED.into_response();
        avatar_headers(res.headers_mut(), &etag);
        return Ok(res);
    }
    let data = media::fetch_avatar(&c.client, &q.mxc, size, MAX_AVATAR_FILE).await.map_err(|e| match e {
        FetchError::NotFound => AppError::NotFound("No such picture".to_string()),
        FetchError::TooLarge => AppError::Status {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            code: CHAT_FILE_TOO_LARGE,
            message: "This picture is larger than this server serves".to_string(),
        },
        FetchError::Failed(e) => {
            tracing::debug!(error = %e, "Matrix: avatar download failed");
            AppError::Status { status: StatusCode::BAD_GATEWAY, code: "CHAT_MEDIA_FAILED", message: "The picture could not be fetched".to_string() }
        }
    })?;
    let Some(mime) = media::sniff_image(&data) else {
        return Err(AppError::Status {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            code: CHAT_FILE_NOT_ALLOWED,
            message: "Not a picture this server shows".to_string(),
        });
    };
    let mut res = super::untrusted::file_response(data, mime, "avatar");
    avatar_headers(res.headers_mut(), &etag);
    Ok(res)
}

fn avatar_headers(h: &mut HeaderMap, etag: &str) {
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(AVATAR_CACHE));
    if let Ok(v) = HeaderValue::from_str(etag) {
        h.insert(header::ETAG, v);
    }
    super::untrusted::harden(h);
}

/// The picture of a link preview (`?preview=<index>`): raster images only,
/// hardened as chat media, cached privately.
async fn preview_image(c: &UserClient, content: &Value, index: usize) -> Result<Response, AppError> {
    let data = media::fetch_preview_image(&c.client, content, index).await.map_err(|e| match e {
        FetchError::NotFound => AppError::NotFound("No such picture".to_string()),
        FetchError::TooLarge => AppError::Status {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            code: CHAT_FILE_TOO_LARGE,
            message: "This picture is larger than this server serves".to_string(),
        },
        FetchError::Failed(e) => {
            tracing::debug!(error = %e, "Matrix: preview picture download failed");
            AppError::Status { status: StatusCode::BAD_GATEWAY, code: "CHAT_MEDIA_FAILED", message: "The picture could not be fetched".to_string() }
        }
    })?;
    let Some(mime) = media::sniff_image(&data) else {
        return Err(AppError::Status {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            code: CHAT_FILE_NOT_ALLOWED,
            message: "Not a picture this server shows".to_string(),
        });
    };
    let mut res = super::untrusted::file_response(data, mime, "preview");
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=604800"));
    Ok(res)
}

/// The bytes as a hardened file response (see `routes::untrusted`), a
/// single byte range of them when asked.
fn file_response(data: Vec<u8>, mime: &str, filename: &str, download: bool, range: Option<&HeaderValue>) -> Response {
    let served = media::served_type(mime);
    let len = data.len() as u64;
    let (status, body, content_range) = match media::byte_range(range.and_then(|r| r.to_str().ok()), len) {
        Ok(None) => (StatusCode::OK, data, None),
        Ok(Some((a, b))) => (StatusCode::PARTIAL_CONTENT, data[a as usize..=b as usize].to_vec(), Some(format!("bytes {a}-{b}/{len}"))),
        Err(()) => {
            let mut res = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{len}")) {
                res.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            super::untrusted::harden(res.headers_mut());
            return res;
        }
    };
    let mut res = super::untrusted::file_response(body, &served, filename);
    *res.status_mut() = status;
    let h = res.headers_mut();
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    // A Matrix file never changes; the response is the user's own.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=604800"));
    if let Some(v) = content_range.and_then(|r| HeaderValue::from_str(&r).ok()) {
        h.insert(header::CONTENT_RANGE, v);
    }
    if download && let Ok(v) = HeaderValue::from_str(&super::messages::inline_image::disposition("attachment", filename)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    res
}

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post};

    Routes::new()
        .route("/chat/rooms/{id}/media/{event_id}", get(media))
        .route("/chat/rooms/{id}/media/{event_id}/preview.pdf", get(preview_pdf))
        .route("/chat/rooms/{id}/media/{event_id}/email", get(email))
        .route("/chat/rooms/{id}/media/{event_id}/video.mp4", get(super::video_preview::chat))
        .route("/chat/avatar", get(avatar))
        .route(
            "/chat/rooms/{id}/attachments",
            post(send_attachment)
                .layer(axum::extract::DefaultBodyLimit::max(attachment_body_limit())),
        )
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_etags() {
        let a = avatar_etag("mxc://example.com/a", 48);
        assert!(a.starts_with('"') && a.ends_with('"') && a.len() == 26);
        assert_eq!(a, avatar_etag("mxc://example.com/a", 48));
        assert_ne!(a, avatar_etag("mxc://example.com/a", 96));
        assert_ne!(a, avatar_etag("mxc://example.com/b", 48));
        let mut h = HeaderMap::new();
        avatar_headers(&mut h, &a);
        assert_eq!(h[header::CACHE_CONTROL], AVATAR_CACHE);
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    }

    #[test]
    fn frames_are_taken_of_video_messages_and_video_files_up_to_a_size() {
        let video = serde_json::json!({ "msgtype": "m.video", "body": "clip", "info": { "size": 1000 } });
        assert!(video_message("m.video", &video) && frame_allowed(&video));
        let file = serde_json::json!({ "msgtype": "m.file", "body": "IMG_0001.MOV", "info": { "mimetype": "application/octet-stream" } });
        assert!(video_message("m.file", &file) && frame_allowed(&file), "a video sent as a file, its size not noted");
        let pdf = serde_json::json!({ "msgtype": "m.file", "body": "a.pdf", "info": { "mimetype": "application/pdf" } });
        assert!(!video_message("m.file", &pdf) && !video_message("m.image", &video));
        let large = serde_json::json!({ "msgtype": "m.video", "body": "long.mp4", "info": { "size": MAX_FRAME_SOURCE + 1 } });
        assert!(!frame_allowed(&large));
        let edge = serde_json::json!({ "msgtype": "m.video", "body": "x.mp4", "info": { "size": MAX_FRAME_SOURCE } });
        assert!(frame_allowed(&edge));
    }

    #[test]
    fn a_failed_poster_is_not_tried_again_for_a_while() {
        let path = std::path::Path::new("/nonexistent/poster-test-key");
        assert!(!poster_failed(path, false));
        poster_failed(path, true);
        assert!(poster_failed(path, false));
        POSTER_FAILED.lock().unwrap().insert(path.to_path_buf(), std::time::Instant::now() - POSTER_FAILED_FOR);
        assert!(!poster_failed(path, false));
    }

    #[test]
    fn served_files_are_hardened_and_ranged() {
        let res = file_response(b"<svg onload=alert(1)/>".to_vec(), "image/svg+xml", "x.svg", false, None);
        let h = res.headers();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(h[header::CONTENT_TYPE], "application/octet-stream");
        assert!(h[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment;"));
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert!(h[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("sandbox"));

        let res = file_response(b"<html>".to_vec(), "text/html", "x.html", false, None);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "application/octet-stream");

        let res = file_response(vec![1, 2, 3], "image/png", "a.png", false, None);
        assert!(res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("inline;"));
        let res = file_response(vec![1, 2, 3], "image/png", "a.png", true, None);
        assert!(res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment;"));

        let range = HeaderValue::from_static("bytes=1-");
        let res = file_response(vec![1, 2, 3], "video/mp4", "v.mp4", false, Some(&range));
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(res.headers()[header::CONTENT_RANGE], "bytes 1-2/3");
        assert_eq!(res.headers()[header::CONTENT_TYPE], "video/mp4");
        let bad = HeaderValue::from_static("bytes=9-");
        let res = file_response(vec![1, 2, 3], "video/mp4", "v.mp4", false, Some(&bad));
        assert_eq!(res.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(res.headers()[header::CONTENT_RANGE], "bytes */3");
    }
}
