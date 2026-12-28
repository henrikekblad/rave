//! Saving from mail to Files: a message's attachment and a picture in its
//! text (`POST /api/messages/{folder}/{uid}/.../save-to-files`). They fetch
//! from the mail server and the image proxy, so they stay with the mail
//! core; the rest of Files' routes are rave-files-app's (`web::files`, at
//! `crate::routes::files`), whose helpers these use.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::Response;
use axum::{Extension, Json};
use serde::Deserialize;

use rave_app::Services;
use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::files::db::FilesError;
use crate::files::ops::{Saved, cipher, codes, files_error, status};
use crate::files::{image_edit, kinds, names};
use crate::routes::files::{SAVED_FROM_MAIL, edit_picture, image_edit_error, optional_json, save_copy};

// ---------------------------------------------------------------------------
// Save a mail attachment to Files
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SaveToFilesBody {
    /// The folder; absent: *Saved from mail* at the top (made when missing).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub parent_id: Option<i64>,
    /// Another name; absent: the attachment's (made storable).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub name: Option<String>,
    /// A picture edited first (#107): the copy saved is the edit (as
    /// `POST /api/files/{id}/image-edit`; a GIF as `name.png`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub image_ops: Option<Vec<image_edit::ImageOp>>,
    /// Save even when the same bytes are a file in My files already
    /// (else 409 `FILES_DUPLICATE` with that file as `existing`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub allow_duplicate: Option<bool>,
}

/// `POST /api/messages/{folder}/{uid}/attachments/{id}/save-to-files`: the
/// attachment as a new file (a numbered name when the name is taken), with
/// a link back to the message and the message's tags. The same bytes saved
/// twice share one blob.
pub async fn save_attachment(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path((folder_id, uid, attachment_id)): Path<(crate::folder_cipher::FolderId, u32, String)>,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    if !services.config.files_enabled {
        return Err(status(StatusCode::NOT_FOUND, codes::DISABLED, "Files are not enabled on this server"));
    }
    let body: SaveToFilesBody = optional_json(&body)?;
    if let Some(ops) = &body.image_ops {
        image_edit::check_ops(ops).map_err(image_edit_error)?;
    }
    let folder = cipher(&session).decrypt(&folder_id)?;
    super::messages::may_read(&session, &folder)?;
    let (index, mut attachment) = super::messages::fetch_attachment(&session, &services.imap_client, &services.db_pool_manager, &folder_id, uid, &attachment_id).await?;
    let fallback = format!("attachment_{index}");
    let mut name = match body.name.as_deref() {
        Some(n) => names::clean_name(n).map_err(|e| files_error(FilesError::BadName(e)))?,
        None => names::sanitize(attachment.filename.as_deref().unwrap_or(&fallback), &fallback),
    };
    let mut ct = super::messages::attachment_content_type(&attachment.content_type, Some(&name), &attachment.data);
    if let Some(ops) = body.image_ops {
        let edited = edit_picture(&services, std::mem::take(&mut attachment.data), ops).await?;
        if edited.converted {
            name = image_edit::converted_name(&name, edited.extension());
        }
        ct = edited.mime().to_string();
        attachment.data = edited.bytes;
    }
    let mime = kinds::mime_for(&name, Some(&ct));
    let saved = Saved { parent: body.parent_id, name, mime, source: format!("attachment:{folder}/{uid}/{index}"), default_folder: Some(SAVED_FROM_MAIL), tags_of: Some((uid, folder)), dedupe: body.allow_duplicate != Some(true) };
    save_copy(&services, &session, saved, attachment.data).await
}

// ---------------------------------------------------------------------------
// Save a picture in a mail's text to Files
// ---------------------------------------------------------------------------

/// The largest request body of [`save_body_image`]: a `data:` picture of
/// [`crate::image_proxy::MAX_BYTES`] in base64, and the rest of the JSON.
pub const BODY_IMAGE_REQUEST_LIMIT: usize = crate::image_proxy::MAX_BYTES / 3 * 4 + 64 * 1024;

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SaveBodyImageBody {
    /// The picture's address as the message shows it: a remote picture's
    /// image proxy address (`.../api/img/...`), or a `data:image/...;base64,`
    /// URI the sender wrote into the mail. (Inline `cid:` pictures are
    /// attachments: `.../attachments/{id}/save-to-files`.)
    pub src: String,
    /// The folder; absent: *Saved from mail* at the top (made when missing).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub parent_id: Option<i64>,
    /// Another name; absent: the picture's (from its address, else `image.<ext>`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub name: Option<String>,
    /// Save even when the same bytes are a file in My files already
    /// (else 409 `FILES_DUPLICATE` with that file as `existing`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub allow_duplicate: Option<bool>,
}

/// `POST /api/messages/{folder}/{uid}/images/save-to-files`: a picture in
/// the message's text as a new file, linked back to the message and with
/// its tags, like an attachment. A remote picture comes through the image
/// proxy (its signed address, for this user only), so its guards hold: public
/// addresses only, image types, at most [`crate::image_proxy::MAX_BYTES`],
/// and its cache. Nothing else is fetched.
pub async fn save_body_image(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path((folder_id, uid)): Path<(crate::folder_cipher::FolderId, u32)>,
    Json(body): Json<SaveBodyImageBody>,
) -> Result<Response, AppError> {
    if !services.config.files_enabled {
        return Err(status(StatusCode::NOT_FOUND, codes::DISABLED, "Files are not enabled on this server"));
    }
    let folder = cipher(&session).decrypt(&folder_id)?;
    super::messages::may_read(&session, &folder)?;
    let picture = body_image(&session.user_hash, &body.src).await?;
    let name = match body.name.as_deref() {
        Some(n) => names::clean_name(n).map_err(|e| files_error(FilesError::BadName(e)))?,
        None => names::sanitize(&picture.name, "image"),
    };
    let mime = kinds::mime_for(&name, Some(&picture.content_type));
    let source = format!("attachment:{folder}/{uid}/image");
    let saved = Saved { parent: body.parent_id, name, mime, source, default_folder: Some(SAVED_FROM_MAIL), tags_of: Some((uid, folder)), dedupe: body.allow_duplicate != Some(true) };
    save_copy(&services, &session, saved, picture.data).await
}

/// A picture of a mail's text, with its type and a name for it.
struct BodyImage {
    data: Vec<u8>,
    content_type: String,
    name: String,
}

fn image_unavailable(status_code: StatusCode, message: &str) -> AppError {
    status(status_code, codes::IMAGE_UNAVAILABLE, message.to_string())
}

/// The picture at `src` ([`SaveBodyImageBody::src`]).
async fn body_image(user_hash: &str, src: &str) -> Result<BodyImage, AppError> {
    let src = src.trim();
    if src.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) {
        return data_image(&src[5..]);
    }
    let Some((_, path)) = src.split_once("/api/img/") else {
        return Err(AppError::BadRequest("Only pictures shown through this server or embedded in the mail can be saved".into()));
    };
    let path = path.split(['?', '#']).next().unwrap_or("");
    let parts: Vec<&str> = path.split('/').collect();
    let [user, exp, sig, u] = parts.as_slice() else {
        return Err(image_unavailable(StatusCode::NOT_FOUND, "Not an image proxy address"));
    };
    // Signed for this user only (the address is in the user's own mail).
    if *user != user_hash {
        return Err(image_unavailable(StatusCode::NOT_FOUND, "Not an image proxy address"));
    }
    let proxy = crate::image_proxy::global().ok_or_else(|| image_unavailable(StatusCode::NOT_FOUND, "The image proxy is not enabled"))?;
    let exp: i64 = exp.parse().map_err(|_| image_unavailable(StatusCode::NOT_FOUND, "Not an image proxy address"))?;
    let url = crate::link_proxy::verify(proxy.secret(), u, exp, sig, user)
        .map_err(|_| image_unavailable(StatusCode::NOT_FOUND, "The picture's address has expired; open the message again"))?;
    let (data, content_type) = proxy.get(user_hash, &url).await.map_err(|e| {
        tracing::debug!(error = %e, "Files: a picture of a mail could not be loaded");
        image_unavailable(StatusCode::BAD_GATEWAY, "The picture could not be loaded")
    })?;
    let name = super::image_proxy::filename_from_url(&url, &content_type);
    Ok(BodyImage { data, content_type, name })
}

/// A `data:` URI's picture (`rest` is what follows `data:`): base64, a
/// raster type by its bytes (never SVG, which can carry script), at most
/// [`crate::image_proxy::MAX_BYTES`].
fn data_image(rest: &str) -> Result<BodyImage, AppError> {
    use base64::Engine;
    let not_a_picture = || status(StatusCode::UNSUPPORTED_MEDIA_TYPE, codes::IMAGE_UNSUPPORTED, "Not a picture");
    let too_large = || status(StatusCode::PAYLOAD_TOO_LARGE, codes::TOO_LARGE, "The picture is too large");
    let (meta, payload) = rest.split_once(',').ok_or_else(not_a_picture)?;
    let meta = meta.to_ascii_lowercase();
    if !meta.starts_with("image/") || !meta.ends_with(";base64") {
        return Err(not_a_picture());
    }
    let max = crate::image_proxy::MAX_BYTES;
    let clean: String = payload.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let clean = clean.trim_end_matches('=');
    if clean.len() / 4 * 3 > max {
        return Err(too_large());
    }
    let data = base64::engine::general_purpose::STANDARD_NO_PAD.decode(clean).map_err(|_| not_a_picture())?;
    if data.len() > max {
        return Err(too_large());
    }
    let content_type = crate::image_proxy::sniff_image_type(&data).ok_or_else(not_a_picture)?.to_string();
    let name = format!("image.{}", super::messages::inline_image::extension_for(&content_type));
    Ok(BodyImage { data, content_type, name })
}

/// This module's routes (`routes::registry`): signed in, with CSRF; outside `guard` (it checks FILES_ENABLED itself).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::post;

    Routes::new()
        // Files (#79): 404 FILES_DISABLED unless FILES_ENABLED (checked inside).
        .route(
            "/messages/{folder}/{uid}/attachments/{attachment_id}/save-to-files",
            post(save_attachment).layer(axum::extract::DefaultBodyLimit::max(crate::files::image_edit::REQUEST_LIMIT)),
        )
        // A picture in a message's text (image proxy or data: URI).
        .route(
            "/messages/{folder}/{uid}/images/save-to-files",
            post(save_body_image).layer(axum::extract::DefaultBodyLimit::max(BODY_IMAGE_REQUEST_LIMIT)),
        )
        .authed()
}
