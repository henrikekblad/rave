//! Sending files to a chat (`POST /api/chat/rooms/{id}/attachments`,
//! registered by the server's `routes::chat_media`, which has the contract)
//! and the message a served file is in ([`message_content`]).

use std::time::Duration;

use axum::extract::{Multipart, Path};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use matrix_sdk::attachment::{AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo, Thumbnail};
use matrix_sdk::media::MediaError;
use matrix_sdk::ruma::events::room::message::{RoomMessageEventContent, TextMessageEventContent};
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::{OwnedEventId, UInt};
use serde_json::{json, Value};

use crate::chat::joined;
use crate::media::{self, FileRefusal};
use crate::rooms::{cap, MAX_BODY, MEDIA_TYPES};
use crate::web::ChatUser;
use crate::{unkept, upload, ChatError};

/// The room's network or the homeserver does not take a file this large.
pub const CHAT_FILE_TOO_LARGE: &str = "CHAT_FILE_TOO_LARGE";
/// The room's network does not take this kind of file.
pub const CHAT_FILE_NOT_ALLOWED: &str = "CHAT_FILE_NOT_ALLOWED";
/// Longest file name kept, in bytes.
pub const MAX_FILENAME: usize = 255;

/// A file name fit for a header and a disk: no control characters, no
/// directories, not empty.
/// Most waveform points kept.
pub const MAX_WAVEFORM: usize = 256;

/// A voice message's waveform as the web app sends it (comma-separated
/// numbers 0–1); anything else is dropped.
pub fn waveform(s: &str) -> Vec<f32> {
    s.split(',').filter_map(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0)).take(MAX_WAVEFORM).collect()
}

pub fn clean_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = base.chars().filter(|c| !c.is_control()).collect();
    let s = cap(s.trim(), MAX_FILENAME);
    if s.is_empty() || s == "." || s == ".." { "file".to_string() } else { s }
}

/// The new content of a message's latest edit (as the room's timeline has
/// it, so only an edit by the message's sender) when that is a media message.
async fn latest_media_edit(c: &crate::UserClient, room: &matrix_sdk::Room, eid: &OwnedEventId) -> Option<Value> {
    let t = c.timeline(room.room_id()).await.ok()?;
    let item = t.item_by_event_id(eid).await?;
    let edit: Value = item.latest_edit_json()?.deserialize_as().ok()?;
    media_edit_content(&edit)
}

/// An edit event's `m.new_content` when it is a media message.
fn media_edit_content(edit: &Value) -> Option<Value> {
    let new = &edit["content"]["m.new_content"];
    new["msgtype"].as_str().filter(|t| MEDIA_TYPES.contains(t))?;
    Some(new.clone())
}

fn no_file() -> ChatError {
    ChatError::NotFound("No such file".to_string())
}

/// A message of a joined room the user may see, with the content its file
/// is in.
pub struct MessageContent {
    pub client: std::sync::Arc<crate::UserClient>,
    /// The content shown: a media edit's new content, a kept file's noted one.
    pub content: Value,
    /// `m.image`, `m.file`, `m.video`, `m.audio` or `m.sticker`; `None` for
    /// a message without a file.
    pub msgtype: Option<String>,
}

/// The message `event_id` of the user's joined room `id`, as its file is
/// served (not one hidden by a removal of history or of the message).
pub async fn message_content(user: &str, id: &str, event_id: &str) -> Result<MessageContent, ChatError> {
    let (c, room) = joined(user, id).await?;
    super::actions::check_visible(user, &c, id, event_id).await?;
    let eid = OwnedEventId::try_from(event_id).map_err(|_| ChatError::BadRequest("bad event id".to_string()))?;
    let ev = room.load_or_fetch_event(&eid, None).await.map_err(|_| no_file())?;
    let v: Value = ev.raw().deserialize_as().unwrap_or_default();
    // A deleted file the user kept (its content noted when it arrived; the
    // homeserver pruned the event's): that content.
    let kept = if v["unsigned"]["redacted_because"].is_object() || v["content"].as_object().is_some_and(|o| o.is_empty()) {
        crate::index::kept_media(user, c.account, event_id).await
    } else {
        None
    };
    let (kind, content) = match kept {
        Some(k) => (Some("m.room.message".to_string()), k),
        None => {
            let content = match latest_media_edit(&c, &room, &eid).await {
                // A placeholder the bridge later edited into the file (Google
                // Messages sends "Waiting for attachment …" until the phone
                // has delivered it): the edit's file, as the timeline shows it.
                Some(edited) => edited,
                None => v["content"].clone(),
            };
            (v["type"].as_str().map(str::to_string), content)
        }
    };
    let msgtype = match kind.as_deref() {
        Some("m.room.message") => content["msgtype"].as_str().filter(|t| MEDIA_TYPES.contains(t)).map(str::to_string),
        Some("m.sticker") => Some("m.sticker".to_string()),
        _ => None,
    };
    Ok(MessageContent { client: c, content, msgtype })
}

pub fn refusal(r: FileRefusal) -> ChatError {
    match r {
        FileRefusal::TooLarge { max } => ChatError::Status {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            code: CHAT_FILE_TOO_LARGE,
            message: format!("This chat takes files up to {max} bytes"),
        },
        FileRefusal::NotAllowed => ChatError::Status {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            code: CHAT_FILE_NOT_ALLOWED,
            message: "This chat does not take this kind of file".to_string(),
        },
    }
}

/// What the web app sent with a file: the file itself staged on disk.
#[derive(Default)]
struct Upload {
    file: Option<(String, String, upload::Staged)>,
    thumbnail: Option<Vec<u8>>,
    caption: Option<String>,
    width: Option<u64>,
    height: Option<u64>,
    duration_ms: Option<u64>,
    thumbnail_width: Option<u64>,
    thumbnail_height: Option<u64>,
    /// A recorded voice message (MSC3245), with its waveform (0–1 each).
    voice: bool,
    waveform: Option<Vec<f32>>,
    reply_to: Option<String>,
    thread: Option<String>,
    /// `keep=0`: the user chose not to keep a large file here ([`unkept`]).
    not_kept: bool,
}

fn upload_error(e: upload::UploadError) -> ChatError {
    match e {
        upload::UploadError::TooLarge { max } => refusal(FileRefusal::TooLarge { max }),
        upload::UploadError::Body(e) => ChatError::BadRequest(format!("The file did not arrive: {e}")),
        upload::UploadError::Io(e) => {
            tracing::warn!(error = %e, "Matrix: staging a file failed");
            ChatError::InternalError("The file could not be stored for sending".to_string())
        }
        upload::UploadError::Failed(e) => {
            tracing::warn!(error = %e, "Matrix: uploading a file failed");
            ChatError::Status { status: StatusCode::BAD_GATEWAY, code: "CHAT_SEND_FAILED", message: "The file could not be sent".to_string() }
        }
    }
}

/// Read the form; the file is streamed to `dir` (at most `max` bytes),
/// whatever order the fields come in.
async fn read_upload(mut multipart: Multipart, dir: &std::path::Path, max: u64) -> Result<Upload, ChatError> {
    let bad = |e: axum::extract::multipart::MultipartError| ChatError::BadRequest(format!("Invalid multipart data: {e}"));
    let mut u = Upload::default();
    while let Some(field) = multipart.next_field().await.map_err(bad)? {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "file" => {
                let filename = clean_filename(field.file_name().unwrap_or("file"));
                let ct = field.content_type().unwrap_or("application/octet-stream").to_string();
                let staged = upload::stage(dir, field, max).await.map_err(upload_error)?;
                u.file = Some((filename, ct, staged));
            }
            "thumbnail" => {
                let data = field.bytes().await.map_err(bad)?;
                if data.len() > media::MAX_THUMBNAIL {
                    return Err(ChatError::BadRequest("thumbnail too large".to_string()));
                }
                u.thumbnail = Some(data.to_vec());
            }
            "caption" => u.caption = Some(cap(&field.text().await.map_err(bad)?, MAX_BODY)),
            "voice" => u.voice = field.text().await.map_err(bad)?.trim() == "1",
            "keep" => u.not_kept = field.text().await.map_err(bad)?.trim() == "0",
            "waveform" => u.waveform = Some(waveform(&field.text().await.map_err(bad)?)),
            "reply_to" | "thread" => {
                let v = field.text().await.map_err(bad)?.trim().to_string();
                let v = (!v.is_empty()).then_some(v);
                if name == "thread" { u.thread = v } else { u.reply_to = v }
            }
            "width" | "height" | "duration" | "thumbnail_width" | "thumbnail_height" => {
                let v = field.text().await.map_err(bad)?.trim().parse::<u64>().ok();
                match name.as_str() {
                    "width" => u.width = v,
                    "height" => u.height = v,
                    "duration" => u.duration_ms = v,
                    "thumbnail_width" => u.thumbnail_width = v,
                    _ => u.thumbnail_height = v,
                }
            }
            _ => {}
        }
    }
    Ok(u)
}


/// Whether a file sent to this room may go "not kept": a bridged room of
/// the main account on this server's homeserver, deleting set up, and a
/// file at least [`upload::ASK_KEEP_BYTES`].
async fn may_not_keep(c: &crate::UserClient, room: &matrix_sdk::Room, size: u64) -> bool {
    size >= upload::ASK_KEEP_BYTES
        && c.account == crate::Account::Main
        && unkept::available()
        && crate::global().is_some_and(|m| m.internal().is_some())
        && c.meta.is_bridged(room).await
}

/// `POST /api/chat/rooms/{id}/attachments` (multipart): upload a file and
/// send it as an image, video, audio or file message (encrypted in an
/// encrypted room), with the image size, a thumbnail and a caption the web
/// app made; `voice=1` (with `waveform`) makes a recorded clip a voice
/// message, `reply_to` / `thread` relate it as text does
/// ([`super::chat_compose`]); `keep=0` sends a large file to a bridged chat
/// without keeping it here ([`unkept`]). The file is streamed to disk and
/// from there to the homeserver ([`upload`]), never held in memory whole.
/// Checked against `CHAT_MAX_UPLOAD_MB` as it comes, then the network's
/// `com.beeper.room_features` and the homeserver's upload limit.
pub async fn send_attachment(
    ChatUser(session): ChatUser,
    Path(id): Path<String>,
    multipart: Multipart,
) -> Result<Response, ChatError> {
    let (c, room) = joined(&session.user_hash, &id).await?;
    let m = crate::global().ok_or_else(|| ChatError::InternalError("Chat is not set up".to_string()))?;
    let u = read_upload(multipart, &m.upload_dir(&session.user_hash), upload::max_upload_bytes()).await?;
    let (filename, ct, staged) = u.file.ok_or_else(|| ChatError::BadRequest("No file".to_string()))?;
    let mime: mime::Mime = ct.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
    let msgtype = media::msgtype_for(mime.essence_str());
    let size = staged.size;
    let features = c.meta.features(&room).await;
    // A voice message goes by the network's voice entry when it has one.
    let kind = match features.as_ref() {
        Some(f) if u.voice && msgtype == "m.audio" && f["file"][media::VOICE_TYPE].is_object() => media::VOICE_TYPE,
        _ => msgtype,
    };
    media::check_file(features.as_ref(), kind, mime.essence_str(), size).map_err(refusal)?;
    if let Ok(max) = c.client.load_or_fetch_max_upload_size().await
        && size > u64::from(max)
    {
        return Err(refusal(FileRefusal::TooLarge { max: max.into() }));
    }
    let not_kept = u.not_kept && may_not_keep(&c, &room, size).await;

    let n = |v: Option<u64>| v.and_then(UInt::new);
    let duration = u.duration_ms.map(Duration::from_millis);
    let info = match msgtype {
        "m.image" => AttachmentInfo::Image(BaseImageInfo { width: n(u.width), height: n(u.height), size: UInt::new(size), ..Default::default() }),
        "m.video" => AttachmentInfo::Video(BaseVideoInfo { width: n(u.width), height: n(u.height), size: UInt::new(size), duration, ..Default::default() }),
        "m.audio" if u.voice => AttachmentInfo::Voice(BaseAudioInfo { duration, size: UInt::new(size), waveform: u.waveform }),
        "m.audio" => AttachmentInfo::Audio(BaseAudioInfo { duration, size: UInt::new(size), ..Default::default() }),
        _ => AttachmentInfo::File(BaseFileInfo { size: UInt::new(size) }),
    };
    // A thumbnail only for pictures and videos, and only a raster image.
    let thumbnail = u.thumbnail.filter(|_| matches!(msgtype, "m.image" | "m.video")).and_then(|t| {
        let ty: mime::Mime = media::sniff_image(&t)?.parse().ok()?;
        Some(Thumbnail {
            size: UInt::new(t.len() as u64)?,
            width: n(u.thumbnail_width)?,
            height: n(u.thumbnail_height)?,
            content_type: ty,
            data: t,
        })
    });
    let reply = crate::chat::send::reply_for(u.reply_to.as_deref(), u.thread.as_deref())?;
    let caption = u.caption.filter(|c| !c.trim().is_empty()).map(TextMessageEventContent::markdown);

    let sdk_failed = |e: matrix_sdk::Error| match e {
        matrix_sdk::Error::Media(MediaError::MediaTooLargeToUpload { max, .. }) => refusal(FileRefusal::TooLarge { max: max.into() }),
        e => {
            tracing::warn!(error = %e, "Matrix: sending a file failed");
            ChatError::Status { status: StatusCode::BAD_GATEWAY, code: "CHAT_SEND_FAILED", message: "The file could not be sent".to_string() }
        }
    };
    let encrypted = room.latest_encryption_state().await.map_err(sdk_failed)?.is_encrypted();
    let (source, thumbnail) = if encrypted {
        let file = upload::upload_encrypted(&c.client, &staged).await.map_err(upload_error)?;
        let thumb = match thumbnail {
            Some(t) => {
                let (data, _, info) = t.into_parts();
                let f = c.client.upload_encrypted_file(&mut std::io::Cursor::new(data)).await.map_err(sdk_failed)?;
                Some((MediaSource::Encrypted(Box::new(f)), info))
            }
            None => None,
        };
        (MediaSource::Encrypted(Box::new(file)), thumb)
    } else {
        let uri = upload::upload_plain(&c.client, &staged, mime.essence_str()).await.map_err(upload_error)?;
        let thumb = match thumbnail {
            Some(t) => {
                let (data, ty, info) = t.into_parts();
                let r = c.client.media().upload(&ty, data, None).await.map_err(sdk_failed)?;
                Some((MediaSource::Plain(r.content_uri), info))
            }
            None => None,
        };
        (MediaSource::Plain(uri), thumb)
    };
    // The bytes are on the homeserver: the temporary file goes now.
    drop(staged);
    let mxc = match &source {
        MediaSource::Plain(u) => u.to_string(),
        MediaSource::Encrypted(f) => f.url.to_string(),
    };
    let mut content = RoomMessageEventContent::new(upload::message_type(&mime, filename, source, caption, info, thumbnail));
    if let Some(reply) = reply {
        content = room.make_reply_event(content.into(), reply).await.map_err(|e| {
            tracing::debug!(error = %e, "Matrix: reply target of a file");
            ChatError::NotFound("The message to answer was not found".to_string())
        })?;
    }
    let event_id = if not_kept {
        let mut raw = serde_json::to_value(&content).map_err(|e| ChatError::InternalError(e.to_string()))?;
        raw[unkept::NOT_KEPT_FIELD] = Value::Bool(true);
        room.send_raw("m.room.message", raw).await.map_err(sdk_failed)?.response.event_id
    } else {
        room.send(content).await.map_err(sdk_failed)?.response.event_id
    };
    if not_kept {
        let p = unkept::Pending { room: room.room_id().to_string(), event: event_id.to_string(), mxc, at: chrono::Utc::now().timestamp(), tries: 0, retry_at: 0 };
        unkept::add(&m.unkept_file(&session.user_hash), &session.user_hash, p).await;
    }
    Ok(Json(json!({ "status": "sent", "kept": !not_kept })).into_response())
}

/// The body a file request may bring: the largest file, its thumbnail and
/// the other fields.
pub fn attachment_body_limit() -> usize {
    usize::try_from(upload::max_upload_bytes()).unwrap_or(usize::MAX).saturating_add(media::MAX_THUMBNAIL + 256 * 1024)
}



#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_placeholder_edited_into_a_file_serves_the_file() {
        // Google Messages: "Waiting for attachment" first, the picture as an edit.
        let edit = json!({"type": "m.room.message", "content": {
            "msgtype": "m.image", "body": "* photo.jpeg",
            "m.new_content": {"msgtype": "m.image", "body": "photo.jpeg", "url": "mxc://example.com/p", "info": {"mimetype": "image/jpeg"}},
            "m.relates_to": {"rel_type": "m.replace", "event_id": "$placeholder"}}});
        let new = media_edit_content(&edit).expect("the edit's file");
        assert_eq!(new["url"], "mxc://example.com/p");
        assert!(media::source(&new).is_some());
        // A text edit is not a file.
        let text = json!({"content": {"m.new_content": {"msgtype": "m.text", "body": "hi"}}});
        assert!(media_edit_content(&text).is_none());
        assert!(media_edit_content(&json!({"content": {}})).is_none());
    }

    #[test]
    fn waveforms_are_clamped() {
        assert_eq!(waveform("0, 0.5,2,-1,x,NaN"), vec![0.0, 0.5, 1.0, 0.0]);
        assert_eq!(waveform(&"0.1,".repeat(1000)).len(), MAX_WAVEFORM);
    }

    #[test]
    fn file_names_are_cleaned() {
        assert_eq!(clean_filename("../../etc/passwd"), "passwd");
        assert_eq!(clean_filename("C:\\x\\a b.png"), "a b.png");
        assert_eq!(clean_filename("a\r\nb.txt"), "ab.txt");
        assert_eq!(clean_filename(""), "file");
        assert_eq!(clean_filename(".."), "file");
        assert!(clean_filename(&"å".repeat(400)).len() <= MAX_FILENAME);
    }
}
