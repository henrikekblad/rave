//! The text the Files search read from a file (`GET /api/files/{id}/text`):
//! what the readers found in it (a document's text, a PDF's text layer, the
//! OCR of a scan or picture), for the *Text* section of its details. The
//! same reach as the file's content (`GET /api/files/{id}/content`): the
//! signed-in user's own files. Not on public links; the recipient of a
//! share reads it through the share (`routes::files_guest`, `.../text`).

use axum::extract::Path;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Serialize;

use super::AppServices;
use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::files::db::{self as fdb, FileRow, VersionRow};
use crate::files::ops::run;
use crate::routes::files::parse_id;
use crate::search::files::{DONE, FileDoc, NONE};

/// Most of a text sent, in bytes (the rest is cut, `truncated`).
pub const MAX_TEXT_BYTES: usize = 200 * 1024;

/// Where reading a file's text stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "FileTextState"))]
pub enum TextState {
    /// Its current content is still waiting to be read.
    Pending,
    /// Read, and no text found (or a type nothing reads).
    None,
    /// Read, with text.
    Ready,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "FileTextResponse"))]
pub struct TextResponse {
    pub state: TextState,
    /// The text (`ready`), at most [`MAX_TEXT_BYTES`] of it.
    pub text: Option<String>,
    /// Only the start of the text is sent.
    pub truncated: bool,
    /// The whole text's size in bytes.
    pub total_bytes: usize,
    /// The version the text was read from (the current one).
    pub version_id: Option<i64>,
    /// When that version was saved (seconds since the epoch).
    pub version_created_at: Option<i64>,
    /// Queued to be read again (*Read the text again*): the text is the one
    /// read before until the new one is in.
    pub reading_again: bool,
}

impl TextResponse {
    fn empty(state: TextState) -> Self {
        Self { state, text: None, truncated: false, total_bytes: 0, version_id: None, version_created_at: None, reading_again: false }
    }
}

/// The first `max` bytes of `text`, cut at a character boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// What a file's index document says of the content it has now (`sha`).
/// `trashed`: a file in the trash is not read any more, so without a
/// document of its content it has none.
fn answer(doc: Option<FileDoc>, sha: &str, trashed: bool) -> TextResponse {
    let doc = doc.filter(|d| d.sha == sha);
    let Some(doc) = doc else {
        return TextResponse::empty(if trashed { TextState::None } else { TextState::Pending });
    };
    if doc.text.is_empty() {
        let state = if doc.state == DONE || doc.state == NONE || trashed { TextState::None } else { TextState::Pending };
        return TextResponse::empty(state);
    }
    let sent = cut(&doc.text, MAX_TEXT_BYTES);
    TextResponse {
        state: TextState::Ready,
        truncated: sent.len() < doc.text.len(),
        total_bytes: doc.text.len(),
        text: Some(sent.to_string()),
        version_id: None,
        version_created_at: None,
        reading_again: doc.state != DONE && doc.state != NONE && !trashed,
    }
}

/// `GET /api/files/{id}/text`: the text the Files search read from the
/// file's current version. A folder, or a file without content: `none`.
pub async fn text(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    let (f, v) = run(&services.base(), &session, move |c| {
        let f = fdb::get(c, id)?;
        let v = match f.current_version_id {
            Some(vid) if !f.is_folder() => Some(fdb::version(c, id, vid)?),
            _ => None,
        };
        Ok((f, v))
    })
    .await?;
    let Some(v) = v else { return Ok(Json(TextResponse::empty(TextState::None)).into_response()) };
    Ok(Json(text_of(&services, &session.user_hash, &f, &v).await).into_response())
}

/// The text `user`'s Files index read from the file `f` at its current
/// version `v` (also for the recipient of a share: `routes::files_guest`,
/// from the owner's index).
pub(crate) async fn text_of(services: &AppServices, user: &str, f: &FileRow, v: &VersionRow) -> TextResponse {
    let engine = services.search_engine.clone();
    let (user, id) = (user.to_string(), f.id);
    let doc = if engine.has_files_index(&user) {
        tokio::task::spawn_blocking(move || engine.open_files_index(&user).ok().and_then(|ix| ix.get(id))).await.ok().flatten()
    } else {
        None
    };
    let mut out = answer(doc, &v.sha256, f.trashed_at.is_some());
    if out.state == TextState::Ready {
        out.version_id = Some(v.id);
        out.version_created_at = Some(v.created_at);
    }
    out
}

/// This module's routes (`routes::registry`): signed in, and 404
/// FILES_DISABLED unless FILES_ENABLED (`files::guard`). Reading only, so
/// the demo serves it as it does the file's content.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    Routes::new().route("/files/{id}/text", get(text)).layer(axum::middleware::from_fn(crate::routes::files::guard)).authed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::files::{PENDING, RETRY};

    fn doc(sha: &str, text: &str, state: u64) -> FileDoc {
        FileDoc { file_id: 1, sha: sha.into(), text: text.into(), state, ..Default::default() }
    }

    #[test]
    fn states_follow_the_index() {
        assert_eq!(answer(None, "a", false).state, TextState::Pending);
        assert_eq!(answer(None, "a", true).state, TextState::None);
        // Another content's text: the new one is not read yet.
        assert_eq!(answer(Some(doc("b", "old words", DONE)), "a", false).state, TextState::Pending);
        assert_eq!(answer(Some(doc("a", "", PENDING)), "a", false).state, TextState::Pending);
        assert_eq!(answer(Some(doc("a", "", RETRY)), "a", false).state, TextState::Pending);
        assert_eq!(answer(Some(doc("a", "", NONE)), "a", false).state, TextState::None);
        assert_eq!(answer(Some(doc("a", "", DONE)), "a", false).state, TextState::None);
        let r = answer(Some(doc("a", "Invoice 42", DONE)), "a", false);
        assert_eq!((r.state, r.text.as_deref(), r.truncated, r.total_bytes, r.reading_again), (TextState::Ready, Some("Invoice 42"), false, 10, false));
        // Read again: the old text until the new one is in.
        let r = answer(Some(doc("a", "Invoice 42", PENDING)), "a", false);
        assert_eq!((r.state, r.reading_again), (TextState::Ready, true));
    }

    #[test]
    fn long_texts_are_cut_at_a_character() {
        let long = "å".repeat(MAX_TEXT_BYTES); // two bytes each
        let r = answer(Some(doc("a", &long, DONE)), "a", false);
        let sent = r.text.unwrap();
        assert!(r.truncated);
        assert_eq!(r.total_bytes, long.len());
        assert_eq!(sent.len(), MAX_TEXT_BYTES);
        assert!(sent.chars().all(|c| c == 'å'));
        assert_eq!(cut("abcå", 4), "abc");
    }
}
