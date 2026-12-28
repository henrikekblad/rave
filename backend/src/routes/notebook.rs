//! Notes (`crate::notebook`): `/api/notebook`, each user's notebook. 404
//! `NOTEBOOK_DISABLED` unless `NOTES_ENABLED` (on by default; never in the
//! demo). The shapes are the `Notebook*`/`Note*` types below (exported for
//! the web app); `docs/design/notes-api.md` has the overview.
//!
//! Note ids are strings (12 letters and digits); a place in the tree is an
//! entry (`entry_id`, a number): a note in two places (a clone) has two.
//! Saves of a title or body send the note's `etag` as `If-Match`; a stale
//! one is 409 `NOTEBOOK_CONFLICT` and what was sent is kept as a revision.

use std::collections::HashSet;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use futures::StreamExt;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::AppServices;
use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db::tags::MessageTag;
use crate::error::AppError;
use crate::files::ingest::{Ingest, IngestError};
use crate::files::store::StageError;
use crate::notebook::db::{self as ndb, NotebookError};
use crate::notebook::ops::{
    CreateNoteBody, JOURNAL, NoteAttachmentEntry, NoteDetail, NoteListResponse, codes, create_note, detail, note_id, notebook_error, parent_param, publish, run,
    search_notes, status, summaries,
};

/// 404 `NOTEBOOK_DISABLED` for every route unless Notes is on.
pub async fn guard(req: Request, next: Next) -> Response {
    #[cfg(test)]
    if crate::routes::probe::passes(&req, "notebook") {
        return next.run(req).await;
    }
    if !req.extensions().get::<Arc<AppConfig>>().is_some_and(|c| c.notebook_on()) {
        return status(StatusCode::NOT_FOUND, codes::DISABLED, "Notes are not enabled on this server").into_response();
    }
    next.run(req).await
}

fn entry_id(raw: &str) -> Result<i64, AppError> {
    raw.parse::<i64>().ok().filter(|id| *id > 0).ok_or_else(|| notebook_error(NotebookError::NotFound))
}

/// The largest request that makes or changes a note: a body of
/// `MAX_BODY` bytes, escaped in JSON (quotes, backslashes and line breaks
/// take two bytes), and the rest of the fields. Axum's default (2 MiB) would
/// refuse notes well below the body limit.
pub const NOTE_REQUEST_LIMIT: usize = 2 * crate::notebook::MAX_BODY + 64 * 1024;

/// Who made a change: `web`, or `android` from the app.
fn client(headers: &HeaderMap) -> String {
    match headers.get("x-rave-client").and_then(|v| v.to_str().ok()) {
        Some("android") => "android".into(),
        _ => "web".into(),
    }
}

// ---------------------------------------------------------------------------
// Wire types
// ---------------------------------------------------------------------------

/// A child in the tree (one place of a note).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookChild {
    /// This place (move, prefix, expand, remove from here).
    pub entry_id: i64,
    pub note_id: String,
    /// `null`: at the top.
    pub parent_id: Option<String>,
    pub position: i64,
    /// Shown before the title in this place only.
    pub prefix: Option<String>,
    pub expanded: bool,
    pub title: String,
    /// `text` or `code`.
    pub kind: String,
    /// What it was made as: `text`, `code`, or an imported Trilium type
    /// (`mermaid`, `image`, `file`, `canvas`, `mindMap`, `relationMap`,
    /// `book`, ...) a later version may show (its original is an attachment).
    pub source_type: String,
    /// Live children (0: a leaf).
    pub children: i64,
    /// Places of the note (more than 1: a clone).
    pub places: i64,
    /// Hidden from agents (itself; a note below a hidden one is hidden too).
    pub hidden: bool,
    pub modified_at: i64,
    pub tags: Vec<MessageTag>,
    /// Its emoji icon (`null`: the default icon of its kind).
    pub icon: Option<String>,
    /// Marked "Use as template" (Trilium's `#template`).
    pub template: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookTreeResponse {
    pub parent_id: Option<String>,
    pub children: Vec<NotebookChild>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NoteRevisionEntry {
    pub id: i64,
    pub title: String,
    /// `markdown`, or `html`: an imported note's original (to look at; not restorable).
    pub format: String,
    pub created_at: i64,
    pub created_by: String,
    /// `interval`, `restore`, `agent`, `conflict`, `import`.
    pub reason: String,
    pub pinned: bool,
    /// The body's length in bytes.
    pub size: i64,
    /// With `GET .../revisions/{id}` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub body: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookTrashEntry {
    pub id: String,
    pub title: String,
    pub trashed_at: i64,
    /// Notes it took along (itself included).
    pub notes: i64,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookTitle {
    pub id: String,
    pub title: String,
    /// Its first place's parent (`null`: the top).
    pub parent_id: Option<String>,
    /// Its emoji icon, if it has one.
    pub icon: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookDay {
    pub date: String,
    pub note_id: String,
}

/// What a tree change answers: the place and what else changed.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookEntryResponse {
    pub entry_id: i64,
    pub note_id: String,
    pub parent_id: Option<String>,
    pub position: i64,
    pub prefix: Option<String>,
    pub expanded: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookRemoveResponse {
    /// The notes put in the trash (empty: only that place went).
    pub trashed: Vec<String>,
}

fn some<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Ok(Some(Option::<T>::deserialize(d)?))
}

/// A change of a note. A change of `title`, `body` or `kind` needs `If-Match`.
#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PatchNoteBody {
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub title: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub body: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub kind: Option<String>,
    /// `null` clears it.
    #[serde(default, deserialize_with = "some")]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "string | null"))]
    pub lang: Option<Option<String>>,
    /// Hidden from agents (and everything below it).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub hidden: Option<bool>,
    /// Its emoji icon; `null` removes it (Trilium's icon too). No If-Match needed.
    #[serde(default, deserialize_with = "some")]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "string | null"))]
    pub icon: Option<Option<String>>,
    /// "Use as template" on or off.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub template: Option<bool>,
    /// The template of new day notes (one note at most; on makes it a template).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub day_template: Option<bool>,
}

/// A template (New note from template).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookTemplate {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    /// The template of new day notes.
    pub day: bool,
    /// Notes below it (copied along).
    pub children: i64,
}

#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MoveEntryBody {
    /// `null`: the top.
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Among the new parent's children (0 first); absent: last.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub position: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct CloneNoteBody {
    /// `null`: the top.
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub position: Option<u32>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub prefix: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PatchEntryBody {
    /// `null` or empty clears it.
    #[serde(default, deserialize_with = "some")]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "string | null"))]
    pub prefix: Option<Option<String>>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub expanded: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct EmptyNotebookTrashBody {
    /// Only these trash entries; absent: all.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Default)]
pub struct TreeQuery {
    pub parent: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: String,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
pub struct DaysQuery {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Deserialize, Default)]
pub struct DayQuery {
    /// The journal's top note's name when it is made (the user's language).
    pub journal: Option<String>,
}

// ---------------------------------------------------------------------------
// Building answers
// ---------------------------------------------------------------------------

fn entry_response(e: ndb::EntryRow) -> NotebookEntryResponse {
    NotebookEntryResponse { entry_id: e.id, note_id: e.note_id, parent_id: e.parent_id, position: e.position, prefix: e.prefix, expanded: e.expanded }
}

fn if_match(headers: &HeaderMap) -> Option<String> {
    let v = headers.get(header::IF_MATCH)?.to_str().ok()?.trim();
    let v = v.strip_prefix("W/").unwrap_or(v);
    Some(v.trim_matches('"').to_string())
}

// ---------------------------------------------------------------------------
// Tree and notes
// ---------------------------------------------------------------------------

/// `GET /api/notebook/tree?parent=<id|root>`: the live children of a note
/// (or of the top), in their order. Lazy: one level per call.
pub async fn tree(Extension(session): Extension<SessionState>, services: AppServices, Query(q): Query<TreeQuery>) -> Result<Response, AppError> {
    let parent = parent_param(q.parent.as_deref())?;
    let p = parent.clone();
    let children = run(&services.base(), &session, move |c| {
        if let Some(p) = &p {
            ndb::get_live(c, p)?;
        }
        let kids = ndb::children(c, p.as_deref())?;
        let ids: Vec<String> = kids.iter().map(|k| k.note.id.clone()).collect();
        let mut tags = ndb::tags_of(c, &ids)?;
        let mut icons = ndb::icons_of(c, &ids)?;
        let templates: HashSet<String> = ndb::templates(c)?.into_iter().map(|(n, _)| n.id).collect();
        Ok(kids
            .into_iter()
            .map(|k| NotebookChild {
                entry_id: k.entry.id,
                tags: tags.remove(&k.note.id).unwrap_or_default(),
                icon: icons.remove(&k.note.id),
                template: templates.contains(&k.note.id),
                note_id: k.note.id,
                parent_id: k.entry.parent_id,
                position: k.entry.position,
                prefix: k.entry.prefix,
                expanded: k.entry.expanded,
                title: k.note.title,
                kind: k.note.kind,
                source_type: k.note.source_type,
                children: k.children,
                places: k.places,
                hidden: k.note.hidden,
                modified_at: k.note.modified_at,
            })
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(NotebookTreeResponse { parent_id: parent, children }).into_response())
}

/// `GET /api/notebook/titles`: every live note's id, title, first
/// parent and icon, newest change first (the jump box filters them in the browser).
pub async fn titles(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let rows = run(&services.base(), &session, ndb::titles).await?;
    Ok(Json(rows.into_iter().map(|(id, title, parent_id, icon)| NotebookTitle { id, title, parent_id, icon }).collect::<Vec<_>>()).into_response())
}

/// `GET /api/notebook/templates`: the notes marked "Use as template", by title.
pub async fn templates(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let rows = run(&services.base(), &session, |c| {
        let tpls = ndb::templates(c)?;
        let ids: Vec<String> = tpls.iter().map(|(n, _)| n.id.clone()).collect();
        let mut icons = ndb::icons_of(c, &ids)?;
        tpls.into_iter()
            .map(|(n, day)| {
                let children = ndb::children(c, Some(&n.id))?.len() as i64;
                Ok(NotebookTemplate { icon: icons.remove(&n.id), id: n.id, title: n.title, day, children })
            })
            .collect::<ndb::R<Vec<_>>>()
    })
    .await?;
    Ok(Json(rows).into_response())
}

/// `GET /api/notebook/notes/{id}`.
pub async fn get(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let d = run(&services.base(), &session, move |c| detail(c, ndb::get(c, &id)?)).await?;
    Ok(Json(d).into_response())
}

/// `POST /api/notebook/notes`.
pub async fn create(Extension(session): Extension<SessionState>, services: AppServices, headers: HeaderMap, Json(body): Json<CreateNoteBody>) -> Result<Response, AppError> {
    let d = create_note(&services.base(), &session, body, client(&headers)).await?;
    Ok((StatusCode::CREATED, Json(d)).into_response())
}

/// `PATCH /api/notebook/notes/{id}` (`If-Match: "<etag>"` with a title,
/// body or kind).
pub async fn patch(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<PatchNoteBody>,
) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let etag = if_match(&headers);
    if (body.title.is_some() || body.body.is_some() || body.kind.is_some()) && etag.is_none() {
        return Err(status(StatusCode::PRECONDITION_REQUIRED, codes::IF_MATCH_REQUIRED, "Send the note's etag as If-Match"));
    }
    let meta = body.icon.is_some() || body.template.is_some() || body.day_template.is_some();
    let (icon, template, day) = (body.icon, body.template, body.day_template);
    let change = ndb::NoteChange { title: body.title, body: body.body, kind: body.kind, lang: body.lang, hidden: body.hidden, if_match: etag, by: client(&headers), snapshot: None };
    let sent = change.body.clone();
    let nid = id.clone();
    let d = run(&services.base(), &session, move |c| {
        // The icon and template change only with the rest: a stale save
        // (a conflict) changes nothing.
        if meta {
            ndb::tx(c, |c| {
                let cur = ndb::get_live(c, &nid)?;
                if change.if_match.as_ref().is_some_and(|e| *e != cur.etag) {
                    return Ok(());
                }
                if let Some(icon) = &icon {
                    ndb::set_icon(c, &nid, icon.as_deref())?;
                }
                ndb::set_template(c, &nid, template, day)
            })?;
        }
        let n = ndb::update(c, &nid, &change, crate::notebook::now())?;
        let sanitized = sent.as_ref().is_some_and(|b| *b != n.body);
        Ok(NoteDetail { sanitized, ..detail(c, n)? })
    })
    .await?;
    publish(&services.base(), &session, vec![id]).await;
    Ok(Json(d).into_response())
}

/// `POST /api/notebook/notes/{id}/clone`: another place for the note.
pub async fn clone(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>, Json(body): Json<CloneNoteBody>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let parent = parent_param(body.parent_id.as_deref())?;
    let nid = id.clone();
    let e = run(&services.base(), &session, move |c| ndb::clone_to(c, &nid, parent.as_deref(), body.position.map(|p| p as usize), body.prefix.as_deref())).await?;
    publish(&services.base(), &session, vec![id]).await;
    Ok((StatusCode::CREATED, Json(entry_response(e))).into_response())
}

/// `POST /api/notebook/entries/{entry}/move`: move one place of a note.
pub async fn move_entry(Extension(session): Extension<SessionState>, services: AppServices, Path(entry): Path<String>, Json(body): Json<MoveEntryBody>) -> Result<Response, AppError> {
    let entry = entry_id(&entry)?;
    let parent = parent_param(body.parent_id.as_deref())?;
    let e = run(&services.base(), &session, move |c| ndb::move_entry(c, entry, parent.as_deref(), body.position.map(|p| p as usize))).await?;
    publish(&services.base(), &session, vec![e.note_id.clone()]).await;
    Ok(Json(entry_response(e)).into_response())
}

/// `PATCH /api/notebook/entries/{entry}`: its prefix, and whether it is open.
pub async fn patch_entry(Extension(session): Extension<SessionState>, services: AppServices, Path(entry): Path<String>, Json(body): Json<PatchEntryBody>) -> Result<Response, AppError> {
    let entry = entry_id(&entry)?;
    let prefix_changed = body.prefix.is_some();
    let e = run(&services.base(), &session, move |c| ndb::set_entry(c, entry, body.prefix, body.expanded)).await?;
    // Opening a branch is this device's view; a prefix is shown everywhere.
    if prefix_changed {
        publish(&services.base(), &session, vec![e.note_id.clone()]).await;
    }
    Ok(Json(entry_response(e)).into_response())
}

/// `DELETE /api/notebook/entries/{entry}`: remove the note from this place;
/// its last place puts it in the trash instead.
pub async fn remove_entry(Extension(session): Extension<SessionState>, services: AppServices, Path(entry): Path<String>) -> Result<Response, AppError> {
    let entry = entry_id(&entry)?;
    let (note, trashed) = run(&services.base(), &session, move |c| {
        let e = ndb::entry(c, entry)?;
        Ok((e.note_id, ndb::remove_entry(c, entry, crate::notebook::now())?))
    })
    .await?;
    let mut ids = trashed.clone();
    ids.push(note);
    publish(&services.base(), &session, ids).await;
    Ok(Json(NotebookRemoveResponse { trashed }).into_response())
}

/// `DELETE /api/notebook/notes/{id}`: to the trash, with every note below it
/// that is nowhere else.
pub async fn delete(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let trashed = run(&services.base(), &session, move |c| ndb::trash(c, &id, crate::notebook::now())).await?;
    publish(&services.base(), &session, trashed.clone()).await;
    Ok(Json(NotebookRemoveResponse { trashed }).into_response())
}

/// `POST /api/notebook/notes/{id}/restore`.
pub async fn restore(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let nid = id.clone();
    let (ids, d) = run(&services.base(), &session, move |c| {
        let ids = ndb::restore(c, &nid)?;
        Ok((ids, detail(c, ndb::get(c, &nid)?)?))
    })
    .await?;
    publish(&services.base(), &session, ids).await;
    Ok(Json(d).into_response())
}

/// `GET /api/notebook/trash`: what the user put in the trash, newest first.
pub async fn trash_list(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let rows = run(&services.base(), &session, ndb::list_trash).await?;
    let out: Vec<NotebookTrashEntry> =
        rows.into_iter().map(|(n, count)| NotebookTrashEntry { id: n.id, title: n.title, trashed_at: n.trashed_at.unwrap_or(0), notes: count }).collect();
    Ok(Json(out).into_response())
}

/// Run `f`, which deletes rows and returns the blobs no row uses any more,
/// then remove those blobs, all under one hold of the user's store lock:
/// were the lock let go in between, an upload of the same bytes could
/// record a new row for a blob that is about to be unlinked.
async fn removing<T: Send + 'static>(
    services: &AppServices,
    session: &SessionState,
    f: impl FnOnce(&Connection) -> ndb::R<(T, Vec<String>)> + Send + 'static,
) -> Result<T, AppError> {
    let lock = crate::files::store::lock(&session.user_hash);
    let _held = lock.lock().await;
    let (out, shas) = run(&services.base(), session, f).await?;
    if !shas.is_empty()
        && let Some(store) = crate::files::store::Store::of(&services.config, &session.user_hash)
    {
        let _ = tokio::task::spawn_blocking(move || crate::files::store::remove_blobs(&store, &shas)).await;
    }
    Ok(out)
}

/// `POST /api/notebook/trash/empty` (`{ids?}`): delete for good.
pub async fn empty_trash(Extension(session): Extension<SessionState>, services: AppServices, body: axum::body::Bytes) -> Result<Response, AppError> {
    let body: EmptyNotebookTrashBody = if body.iter().all(u8::is_ascii_whitespace) {
        EmptyNotebookTrashBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| AppError::BadRequest(format!("Invalid JSON: {e}")))?
    };
    if let Some(ids) = &body.ids
        && ids.iter().any(|i| !crate::notebook::valid_id(i))
    {
        return Err(notebook_error(NotebookError::NotInTrash));
    }
    removing(&services, &session, move |c| Ok(((), ndb::empty_trash(c, body.ids.as_deref())?))).await?;
    publish(&services.base(), &session, Vec::new()).await;
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

/// `GET /api/notebook/notes/{id}/backlinks`: live notes linking here.
pub async fn backlinks(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let items = run(&services.base(), &session, move |c| {
        ndb::get(c, &id)?;
        summaries(c, ndb::backlinks(c, &id)?)
    })
    .await?;
    let total = items.len() as i64;
    Ok(Json(NoteListResponse { items, total }).into_response())
}

async fn tag(session: SessionState, services: AppServices, id: String, tag_id: String, on: bool) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let nid = id.clone();
    let d = run(&services.base(), &session, move |c| {
        ndb::set_tag(c, &nid, &tag_id, on)?;
        detail(c, ndb::get(c, &nid)?)
    })
    .await?;
    publish(&services.base(), &session, vec![id]).await;
    Ok(Json(d).into_response())
}

/// `PUT /api/notebook/notes/{id}/tags/{tag_id}`.
pub async fn add_tag(Extension(session): Extension<SessionState>, services: AppServices, Path((id, tag_id)): Path<(String, String)>) -> Result<Response, AppError> {
    tag(session, services, id, tag_id, true).await
}

/// `DELETE /api/notebook/notes/{id}/tags/{tag_id}`.
pub async fn remove_tag(Extension(session): Extension<SessionState>, services: AppServices, Path((id, tag_id)): Path<(String, String)>) -> Result<Response, AppError> {
    tag(session, services, id, tag_id, false).await
}

// ---------------------------------------------------------------------------
// Revisions
// ---------------------------------------------------------------------------

fn revision_entry(r: ndb::RevisionRow, with_body: bool) -> NoteRevisionEntry {
    NoteRevisionEntry {
        id: r.id,
        size: r.size,
        title: r.title,
        format: r.format,
        created_at: r.created_at,
        created_by: r.created_by,
        reason: r.reason,
        pinned: r.pinned,
        body: with_body.then_some(r.body),
    }
}

/// `GET /api/notebook/notes/{id}/revisions`: newest first, without bodies.
pub async fn revisions(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let rows = run(&services.base(), &session, move |c| ndb::revisions(c, &id)).await?;
    Ok(Json(rows.into_iter().map(|r| revision_entry(r, false)).collect::<Vec<_>>()).into_response())
}

/// `GET /api/notebook/notes/{id}/revisions/{rev}`: with its body.
pub async fn revision(Extension(session): Extension<SessionState>, services: AppServices, Path((id, rev)): Path<(String, String)>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let rev = entry_id(&rev)?;
    let r = run(&services.base(), &session, move |c| ndb::revision(c, &id, rev)).await?;
    Ok(Json(revision_entry(r, true)).into_response())
}

/// `POST /api/notebook/notes/{id}/revisions/{rev}/restore`: the note's text
/// becomes the revision's (what it was is kept as a revision first).
pub async fn restore_revision(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path((id, rev)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let rev = entry_id(&rev)?;
    let by = client(&headers);
    let nid = id.clone();
    let d = run(&services.base(), &session, move |c| detail(c, ndb::restore_revision(c, &nid, rev, &by, crate::notebook::now())?)).await?;
    publish(&services.base(), &session, vec![id]).await;
    Ok(Json(d).into_response())
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PinRevisionBody {
    pub pinned: bool,
}

/// `PUT /api/notebook/notes/{id}/revisions/{rev}/pin` (`{pinned}`): kept whatever its age.
pub async fn pin_revision(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path((id, rev)): Path<(String, String)>,
    Json(body): Json<PinRevisionBody>,
) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let rev = entry_id(&rev)?;
    let r = run(&services.base(), &session, move |c| ndb::pin_revision(c, &id, rev, body.pinned)).await?;
    Ok(Json(revision_entry(r, false)).into_response())
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

const MAX_SEARCH: u32 = 200;

/// `GET /api/notebook/search?q=&offset=&limit=`: words (title, text, tags),
/// `title:word`, `tag:name` (or `#name`), `-tag:name`.
pub async fn search(Extension(session): Extension<SessionState>, services: AppServices, Query(q): Query<SearchQuery>) -> Result<Response, AppError> {
    let limit = q.limit.unwrap_or(50).clamp(1, MAX_SEARCH);
    let r = search_notes(&services.base(), &session, &q.q, q.offset.unwrap_or(0), limit, true).await?;
    Ok(Json(r).into_response())
}

// ---------------------------------------------------------------------------
// Journal
// ---------------------------------------------------------------------------

/// `GET /api/notebook/day/{date}`: the day note (404 when there is none).
pub async fn day(Extension(session): Extension<SessionState>, services: AppServices, Path(date): Path<String>) -> Result<Response, AppError> {
    let d = run(&services.base(), &session, move |c| match ndb::day_note(c, &date)? {
        Some(n) => detail(c, n),
        None => Err(NotebookError::NotFound),
    })
    .await?;
    Ok(Json(d).into_response())
}

/// Get or make the day note (the web's and agents' way).
pub(crate) async fn day_note(services: &AppServices, session: &SessionState, date: String, journal: Option<String>, by: String) -> Result<(NoteDetail, bool), AppError> {
    let title = journal.map(|j| j.trim().chars().take(100).collect::<String>()).filter(|j| !j.is_empty()).unwrap_or_else(|| JOURNAL.to_string());
    let (d, made) = run(&services.base(), session, move |c| {
        let (n, made) = ndb::day_note_or_create(c, &date, &title, &by, crate::notebook::now())?;
        Ok((detail(c, n)?, made))
    })
    .await?;
    if made {
        publish(&services.base(), session, vec![d.id.clone()]).await;
    }
    Ok((d, made))
}

/// `POST /api/notebook/day/{date}?journal=`: the day note, made (with its
/// year and month notes) when there is none: 201 then, else 200.
pub async fn day_or_create(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(date): Path<String>,
    Query(q): Query<DayQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let (d, made) = day_note(&services, &session, date, q.journal, client(&headers)).await?;
    Ok((if made { StatusCode::CREATED } else { StatusCode::OK }, Json(d)).into_response())
}

/// `GET /api/notebook/days?from=&to=`: days with a day note (the calendar's marks).
pub async fn days(Extension(session): Extension<SessionState>, services: AppServices, Query(q): Query<DaysQuery>) -> Result<Response, AppError> {
    let rows = run(&services.base(), &session, move |c| ndb::days_with_notes(c, &q.from, &q.to)).await?;
    Ok(Json(rows.into_iter().map(|(date, note_id)| NotebookDay { date, note_id }).collect::<Vec<_>>()).into_response())
}

// ---------------------------------------------------------------------------
// Attachments
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
pub struct AttachmentQuery {
    pub name: Option<String>,
}

/// `POST /api/notebook/notes/{id}/attachments?name=`: the file as the raw
/// body (`Content-Type` its type), at most `FILES_MAX_UPLOAD_MB`, counted in
/// the Files quota. Answers the attachment (reference it as
/// `attachment:<id>` in the body).
pub async fn upload_attachment(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Query(q): Query<AttachmentQuery>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let name = crate::files::names::sanitize(q.name.as_deref().unwrap_or("attachment"), "attachment");
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|m| m.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .filter(|m| !m.is_empty() && m.len() < 128 && m.contains('/') && m != "application/x-www-form-urlencoded")
        .unwrap_or_else(|| mime_guess::from_path(&name).first_or_octet_stream().to_string());
    let by = client(&headers);
    let a = store_attachment(&services, &session, id, name, mime, body.into_data_stream().boxed(), by).await?;
    Ok((StatusCode::CREATED, Json(entry_of(a))).into_response())
}

fn entry_of(a: ndb::AttachmentRow) -> NoteAttachmentEntry {
    NoteAttachmentEntry { id: a.id, name: a.name, mime: a.mime, size: a.size, created_at: a.created_at, created_by: a.created_by }
}

/// An attachment's bytes that could not be kept, as the API says it.
fn attachment_error(e: IngestError<NotebookError>) -> AppError {
    match e {
        IngestError::Stage(StageError::TooLarge) => notebook_error(NotebookError::TooLarge),
        IngestError::Stage(StageError::OverQuota) => notebook_error(NotebookError::OverQuota),
        IngestError::Stage(StageError::Body(e)) => AppError::BadRequest(format!("The upload broke off: {e}")),
        IngestError::Stage(StageError::Io(e)) => AppError::InternalError(format!("Notes: could not store the upload: {e}")),
        IngestError::Place(e) => AppError::InternalError(format!("Notes: {e}")),
        IngestError::Internal(e) => AppError::from(e),
        IngestError::Refused(e) => notebook_error(e),
    }
}

/// Stream `body` into the Files store (within the upload limit and what
/// the quota leaves) and record it as an attachment of the note `id`.
async fn store_attachment<S, E>(services: &AppServices, session: &SessionState, id: String, name: String, mime: String, body: S, by: String) -> Result<ndb::AttachmentRow, AppError>
where
    S: futures::Stream<Item = Result<axum::body::Bytes, E>> + Unpin,
    E: std::fmt::Display,
{
    let nid = id.clone();
    run(&services.base(), session, move |c| ndb::get_live(c, &nid).map(|_| ())).await?;
    let store = crate::files::ops::store_for(&services.base(), session).await?;
    store.ensure_root().await.map_err(|_| crate::files::ops::storage_unavailable())?;
    let quota = crate::files::ops::quota(&services.base(), session).await?;
    let max = crate::files::max_upload_bytes(&services.config);
    let mut ingest = Ingest::begin(services.db_pool_manager.clone(), &session.user_hash, store, quota, max)
        .ok_or_else(|| status(StatusCode::TOO_MANY_REQUESTS, "FILES_TOO_MANY_UPLOADS", "Too many uploads at once"))?;
    let staged = ingest.stage(body).await.map_err(attachment_error)?;
    let (sha, size) = (staged.sha256.clone(), staged.size);
    let a = ingest
        .commit(staged, move |c| ndb::add_attachment(c, ndb::NewAttachment { note: &id, id: None, name: &name, mime: &mime, sha256: &sha, size, by: &by }, quota, crate::notebook::now()))
        .await
        .map_err(attachment_error)?;
    publish(&services.base(), session, vec![a.note_id.clone()]).await;
    Ok(a)
}

/// What `POST /api/notebook/notes/{id}/attachments/from` takes: one of a
/// file of My files or a photo of the connected Immich server.
#[derive(Debug, Deserialize)]
pub struct AttachFromBody {
    pub file_id: Option<i64>,
    pub immich_asset_id: Option<String>,
}

/// Pictures every browser shows (what a note shows in its text).
fn web_picture(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp")
}

/// `POST /api/notebook/notes/{id}/attachments/from`: a file of My files or
/// an Immich photo made an attachment of the note, without the browser
/// fetching and sending it again. A file of My files shares its current
/// version's blob (no bytes copied, nothing more counted in the quota), so
/// the note keeps it when the file later changes, moves or is deleted. An
/// Immich photo is fetched by the server: the original when browsers show
/// its type, else Immich's preview (a JPEG of a HEIC photo, say).
pub async fn attach_from(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<AttachFromBody>,
) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    // Both are parts of Files (Immich is a place in it), off with it.
    if !services.config.files_enabled {
        return Err(crate::files::ops::disabled());
    }
    let by = client(&headers);
    let a = match (body.file_id, body.immich_asset_id) {
        (Some(file), None) => attach_file(&services, &session, id, file, by).await?,
        (None, Some(asset)) => attach_immich(&services, &session, id, &asset, by).await?,
        _ => return Err(notebook_error(NotebookError::Invalid("Give file_id or immich_asset_id"))),
    };
    Ok((StatusCode::CREATED, Json(entry_of(a))).into_response())
}

async fn attach_file(services: &AppServices, session: &SessionState, id: String, file: i64, by: String) -> Result<ndb::AttachmentRow, AppError> {
    use crate::files::db as fdb;
    let nid = id.clone();
    run(&services.base(), session, move |c| ndb::get_live(c, &nid).map(|_| ())).await?;
    let store = crate::files::ops::store_for(&services.base(), session).await?;
    store.ensure_root().await.map_err(|_| crate::files::ops::storage_unavailable())?;
    // Under the store's lock, so the blob is not removed (the file deleted
    // for good) between reading its version and counting the note's use.
    let lock = crate::files::store::lock(&session.user_hash);
    let held = lock.lock().await;
    let (f, v) = crate::files::ops::run(&services.base(), session, move |c| {
        let f = fdb::get_live(c, file)?;
        if f.is_folder() {
            return Err(fdb::FilesError::NotFound);
        }
        let vid = f.current_version_id.ok_or(fdb::FilesError::NotFound)?;
        let v = fdb::version(c, file, vid)?;
        Ok((f, v))
    })
    .await?;
    let mime = Some(f.mime.trim().to_ascii_lowercase())
        .filter(|m| !m.is_empty() && m.contains('/'))
        .unwrap_or_else(|| mime_guess::from_path(&f.name).first_or_octet_stream().to_string());
    let a = run(&services.base(), session, move |c| {
        ndb::add_attachment(c, ndb::NewAttachment { note: &id, id: None, name: &f.name, mime: &mime, sha256: &v.sha256, size: v.size.max(0) as u64, by: &by }, None, crate::notebook::now())
    })
    .await;
    drop(held);
    let a = a?;
    publish(&services.base(), session, vec![a.note_id.clone()]).await;
    Ok(a)
}

async fn attach_immich(services: &AppServices, session: &SessionState, id: String, asset: &str, by: String) -> Result<ndb::AttachmentRow, AppError> {
    use super::files_immich as fi;
    crate::immich::checked_id(asset).map_err(fi::fail_error)?;
    let (svc, conn, s) = fi::connection(&services.base(), &session.user_hash).await?;
    let a = svc.asset(&conn, asset).await.map_err(fi::fail_error)?;
    let stem = a.filename.rsplit_once('.').map_or(a.filename.as_str(), |(s, _)| s).to_string();
    if a.media == "image" && !web_picture(&a.content_type) {
        // A picture browsers do not show (HEIC, RAW): Immich's preview of it.
        let (bytes, mime) = svc.thumbnail(&conn, asset, crate::immich::ThumbSize::Preview).await.map_err(fi::fail_error)?;
        let ext = if mime == "image/webp" { "webp" } else { "jpg" };
        let name = crate::files::names::sanitize(&format!("{stem}.{ext}"), "photo.jpg");
        let once = futures::stream::once(async move { Ok::<_, std::convert::Infallible>(axum::body::Bytes::from(bytes)) });
        return store_attachment(services, session, id, name, mime, Box::pin(once), by).await;
    }
    fi::needs(&s, crate::immich::DOWNLOAD)?;
    let max = crate::files::max_upload_bytes(&services.config);
    if a.size > max {
        return Err(notebook_error(NotebookError::TooLarge));
    }
    let resp = svc.original(&conn, asset, None).await.map_err(fi::fail_error)?;
    let name = crate::files::names::sanitize(&a.filename, "photo");
    let mime = Some(a.content_type.trim().to_ascii_lowercase()).filter(|m| m.contains('/')).unwrap_or_else(|| "application/octet-stream".into());
    store_attachment(services, session, id, name, mime, crate::immich::body_stream(resp), by).await
}

/// `GET /api/notebook/attachments/{id}`: the bytes. Pictures (PNG, JPEG,
/// GIF, WebP by their first bytes) inline so the editor shows them, the rest
/// as a download; always `nosniff` and sandboxed.
pub async fn attachment(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let a = run(&services.base(), &session, move |c| ndb::attachment(c, &id)).await?;
    let store = crate::files::ops::store_for(&services.base(), &session).await?;
    let path = store.blob_path(&a.sha256);
    let p = path.clone();
    let head = tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut buf = [0u8; 16];
        let n = std::fs::File::open(&p).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
        buf[..n].to_vec()
    })
    .await
    .unwrap_or_default();
    let inline = crate::files::sharing::inline_picture(&a.mime, &head);
    let req = Request::builder().method("GET").uri("/").body(Body::empty()).map_err(|e| AppError::InternalError(e.to_string()))?;
    let res = tower::ServiceExt::oneshot(tower_http::services::ServeFile::new(&path), req).await.unwrap_or_else(|e| match e {});
    if res.status() == StatusCode::NOT_FOUND {
        tracing::error!("Notes: an attachment's blob is missing");
        return Err(AppError::InternalError("The attachment's content is missing".into()));
    }
    let mut res = res.map(Body::new);
    let h = res.headers_mut();
    h.remove(header::LAST_MODIFIED);
    let ct = if inline { HeaderValue::from_str(&a.mime).ok() } else { None }.unwrap_or(HeaderValue::from_static("application/octet-stream"));
    h.insert(header::CONTENT_TYPE, ct);
    let disposition = crate::routes::messages::inline_image::disposition(if inline { "inline" } else { "attachment" }, &a.name);
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400, immutable"));
    super::untrusted::harden(h);
    Ok(res)
}

/// `GET /api/notebook/attachments/{id}/preview.pdf`: an office document
/// attached to a note as PDF for the viewer, through the same converter
/// (and cache) as mail attachments and Files (capability `office_preview`).
pub async fn attachment_preview_pdf(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    use super::messages::office_preview::{busy, converted_pdf, pdf_stem, status as preview_status};
    use crate::office_preview::{looks_like, office_extension};
    let Some(converter) = services.office_preview.clone() else {
        return Err(AppError::NotFound("Office previews are not enabled on this server".into()));
    };
    let id = note_id(&id)?;
    let a = run(&services.base(), &session, move |c| ndb::attachment(c, &id)).await?;
    let Some(ext) = office_extension(&a.mime, Some(&a.name)).filter(|e| converter.handles(e)) else {
        return Err(preview_status(StatusCode::UNSUPPORTED_MEDIA_TYPE, "PREVIEW_UNSUPPORTED_TYPE", "Not an office document"));
    };
    if a.size <= 0 {
        return Err(preview_status(StatusCode::UNPROCESSABLE_ENTITY, "PREVIEW_UNREADABLE", "The file is empty"));
    }
    if a.size as u64 > converter.max_bytes {
        return Err(preview_status(StatusCode::PAYLOAD_TOO_LARGE, "PREVIEW_TOO_LARGE", "The file is too large to preview"));
    }
    let Some(_slot) = converter.begin(&session.user_hash) else {
        return Ok(busy(StatusCode::TOO_MANY_REQUESTS, "Other previews are still being converted", "5"));
    };
    let store = crate::files::ops::store_for(&services.base(), &session).await?;
    let data = tokio::fs::read(store.blob_path(&a.sha256)).await.map_err(|_| {
        tracing::error!("Notes: an attachment's blob could not be read");
        AppError::InternalError("The attachment's content is missing".into())
    })?;
    // LibreOffice goes by the content, not the name.
    if !looks_like(ext, &data) {
        return Err(preview_status(StatusCode::UNSUPPORTED_MEDIA_TYPE, "PREVIEW_UNSUPPORTED_TYPE", "Not an office document"));
    }
    let stem = Some(pdf_stem(&a.name)).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "attachment".to_string());
    converted_pdf(&session.user_hash, &services.db_pool_manager, &converter, ext, &data, &stem).await
}

/// `DELETE /api/notebook/attachments/{id}`.
pub async fn delete_attachment(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = note_id(&id)?;
    let note = removing(&services, &session, move |c| {
        let a = ndb::attachment(c, &id)?;
        Ok((a.note_id, ndb::delete_attachment(c, &id)?))
    })
    .await?;
    publish(&services.base(), &session, vec![note]).await;
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

// ---------------------------------------------------------------------------
// Export and import
// ---------------------------------------------------------------------------

/// `GET /api/notebook/export?parent=<id>`: the subtree (or the whole notebook)
/// as a zip of Markdown files (`crate::notebook::export`).
pub async fn export(Extension(session): Extension<SessionState>, services: AppServices, Query(q): Query<TreeQuery>) -> Result<Response, AppError> {
    let root = parent_param(q.parent.as_deref())?;
    let store = crate::files::store::Store::of(&services.config, &session.user_hash);
    let dir = std::path::Path::new(&services.config.data_dir).join(&session.user_hash);
    if !crate::db::pool::valid_user_hash(&session.user_hash) {
        return Err(AppError::BadRequest("Not a user".into()));
    }
    let tmp = TempFile(dir.join(format!("{}{}.zip", crate::notebook::export::TEMP_PREFIX, uuid::Uuid::new_v4())));
    let r = root.clone();
    // The zip goes with `tmp` whatever happens: an error, or the request
    // dropped while it is written (the result, `tmp` in it, is dropped
    // then). A crash leaves it to the start-up sweep.
    let tmp = run(&services.base(), &session, move |c| {
        let file = std::fs::File::create(&tmp.0).map_err(|e| NotebookError::Db(e.to_string()))?;
        let blob = |sha: &str| store.as_ref().map(|s| s.blob_path(sha));
        crate::notebook::export::write_zip(c, r.as_deref(), &blob, file)?;
        Ok(tmp)
    })
    .await?;
    // Opened, then its name removed: the bytes go when the answer is sent.
    let file = tokio::fs::File::open(&tmp.0).await.map_err(|e| AppError::InternalError(e.to_string()));
    drop(tmp);
    let file = file?;
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let name = match &root {
        Some(id) => {
            let id = id.clone();
            let title = run(&services.base(), &session, move |c| Ok(ndb::get(c, &id)?.title)).await?;
            format!("{}.zip", crate::notebook::export::file_name(&title))
        }
        None => "Notes.zip".to_string(),
    };
    let mut res = Body::from_stream(tokio_util_stream(file)).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    if let Ok(v) = HeaderValue::from_str(&crate::routes::messages::inline_image::disposition("attachment", &name)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    super::untrusted::harden(h);
    Ok(res)
}

/// A file removed when this is dropped.
struct TempFile(std::path::PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A file as a stream of chunks.
fn tokio_util_stream(file: tokio::fs::File) -> impl futures::Stream<Item = std::io::Result<axum::body::Bytes>> {
    futures::stream::unfold(file, |mut f| async move {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 64 * 1024];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(axum::body::Bytes::from(buf)), f))
            }
            Err(e) => Some((Err(e), f)),
        }
    })
}

#[derive(Debug, Deserialize, Default)]
pub struct ImportQuery {
    pub name: Option<String>,
    /// The note to import into (absent: the top).
    pub parent: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotebookImportListResponse {
    pub jobs: Vec<crate::notebook::trilium::NotebookImportView>,
    /// The largest archive one upload may bring (`FILES_MAX_UPLOAD_MB`).
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub max_archive_bytes: u64,
}

/// `GET /api/notebook/import`: the imports, newest first, with progress.
pub async fn imports(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let user = session.user_hash.clone();
    let jobs = run(&services.base(), &session, move |c| crate::notebook::trilium::jobs(c, &user).map_err(NotebookError::Db)).await?;
    Ok(Json(NotebookImportListResponse { jobs, max_archive_bytes: crate::files::max_upload_bytes(&services.config) }).into_response())
}

/// `GET /api/notebook/import/{id}`.
pub async fn import_job(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = entry_id(&id)?;
    let user = session.user_hash.clone();
    let job = run(&services.base(), &session, move |c| crate::notebook::trilium::job(c, &user, id).map_err(NotebookError::Db)?.ok_or(NotebookError::NotFound)).await?;
    Ok(Json(job).into_response())
}

/// `DELETE /api/notebook/import/{id}`: forget a finished import (what it brought stays).
pub async fn delete_import(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = entry_id(&id)?;
    let user = session.user_hash.clone();
    let gone = run(&services.base(), &session, move |c| crate::notebook::trilium::delete_job(c, &user, id).map_err(NotebookError::Db)).await?;
    if !gone {
        return Err(status(StatusCode::CONFLICT, codes::IMPORT_BUSY, "The import is running, or it is gone"));
    }
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

/// `POST /api/notebook/import/trilium?name=&parent=`: a Trilium export zip
/// as the raw body (at most `FILES_MAX_UPLOAD_MB`), imported in the
/// background: 202 with the job (`GET /api/notebook/import/{id}` follows it).
pub async fn import_trilium(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Query(q): Query<ImportQuery>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, AppError> {
    let max = crate::files::max_upload_bytes(&services.config);
    let too_large = || notebook_error(NotebookError::TooLarge);
    if headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).is_some_and(|n| n > max) {
        return Err(too_large());
    }
    let parent = parent_param(q.parent.as_deref())?;
    let name = crate::files::names::sanitize(q.name.as_deref().unwrap_or("trilium.zip"), "trilium.zip");
    if !crate::db::pool::valid_user_hash(&session.user_hash) {
        return Err(AppError::BadRequest("Not a user".into()));
    }
    let p = parent.clone();
    let now = crate::notebook::now();
    let (user, data_dir, pools) = (session.user_hash.clone(), services.config.data_dir.clone(), services.db_pool_manager.clone());
    // The job counts as running from here; dropped (the request cut off
    // while the upload comes in), it goes with its archive.
    let job = run(&services.base(), &session, move |c| {
        if let Some(p) = &p {
            ndb::get_live(c, p)?;
        }
        let id = crate::notebook::trilium::create_job(c, &user, &name, p.as_deref(), now).map_err(NotebookError::Db)?;
        Ok(id.and_then(|id| Some(crate::notebook::trilium::Pending::new(&user, id, crate::notebook::trilium::archive_path(&data_dir, &user, id)?, pools))))
    })
    .await?
    .ok_or_else(|| status(StatusCode::CONFLICT, codes::IMPORT_BUSY, "Another import is running; one at a time"))?;
    let id = job.id();
    let size = match receive(job.path(), body, max).await {
        Ok(n) => n,
        Err(e) => {
            job.abandon().await;
            return Err(e);
        }
    };
    run(&services.base(), &session, move |c| crate::notebook::trilium::set_size(c, id, size).map_err(NotebookError::Db)).await?;
    let quota = crate::files::ops::quota(&services.base(), &session).await?;
    let env = crate::notebook::trilium::Env {
        config: services.config.clone(),
        pools: services.db_pool_manager.clone(),
        engine: services.search_engine.clone(),
        events: services.event_bus.clone(),
        quota,
    };
    crate::notebook::trilium::spawn(env, job, parent);
    let user = session.user_hash.clone();
    let job = run(&services.base(), &session, move |c| crate::notebook::trilium::job(c, &user, id).map_err(NotebookError::Db)?.ok_or(NotebookError::NotFound)).await?;
    Ok((StatusCode::ACCEPTED, Json(job)).into_response())
}

/// Stream the upload to `path`, at most `max` bytes.
async fn receive(path: &std::path::Path, body: Body, max: u64) -> Result<u64, AppError> {
    use tokio::io::AsyncWriteExt;
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(|e| AppError::InternalError(format!("Notes: {e}")))?;
    }
    let mut f = tokio::fs::File::create(path).await.map_err(|e| AppError::InternalError(format!("Notes: {e}")))?;
    let mut stream = body.into_data_stream();
    let mut size = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| AppError::BadRequest(format!("The upload broke off: {e}")))?;
        size += chunk.len() as u64;
        if size > max {
            return Err(notebook_error(NotebookError::TooLarge));
        }
        f.write_all(&chunk).await.map_err(|e| AppError::InternalError(format!("Notes: {e}")))?;
    }
    f.sync_all().await.map_err(|e| AppError::InternalError(format!("Notes: {e}")))?;
    Ok(size)
}

/// This module's routes (`routes::registry`): signed in, with CSRF, and 404
/// NOTEBOOK_DISABLED unless NOTES_ENABLED (`guard`; never in the demo).
/// Attachment uploads and Trilium imports stream to disk and check
/// FILES_MAX_UPLOAD_MB themselves.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, put};

    Routes::new()
        .route("/notebook/tree", get(tree))
        .route("/notebook/titles", get(titles))
        .route("/notebook/templates", get(templates))
        .route("/notebook/search", get(search))
        .route("/notebook/notes", post(create).layer(axum::extract::DefaultBodyLimit::max(NOTE_REQUEST_LIMIT)))
        .demo_capped(Method::POST, Demo::Write, "notes", 400)
        .route(
            "/notebook/notes/{id}",
            get(self::get).patch(self::patch).delete(self::delete).layer(axum::extract::DefaultBodyLimit::max(NOTE_REQUEST_LIMIT)),
        )
        .demo(Method::PATCH, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route("/notebook/notes/{id}/clone", post(clone))
        .demo_capped(Method::POST, Demo::Write, "note_tree", 600)
        .route("/notebook/notes/{id}/restore", post(restore))
        .demo(Method::POST, Demo::Write)
        .route("/notebook/notes/{id}/backlinks", get(backlinks))
        .route("/notebook/notes/{id}/tags/{tag_id}", put(add_tag).delete(remove_tag))
        .demo(Method::PUT, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route("/notebook/notes/{id}/revisions", get(revisions))
        .route("/notebook/notes/{id}/revisions/{rev}", get(revision))
        .route("/notebook/notes/{id}/revisions/{rev}/restore", post(restore_revision))
        .demo(Method::POST, Demo::Write)
        .route("/notebook/notes/{id}/revisions/{rev}/pin", put(pin_revision))
        .demo(Method::PUT, Demo::Write)
        .route("/notebook/notes/{id}/attachments", post(upload_attachment).layer(axum::extract::DefaultBodyLimit::disable()))
        .route("/notebook/notes/{id}/attachments/from", post(attach_from))
        .demo_capped(Method::POST, Demo::Write, "note_attachments", 100)
        .route("/notebook/attachments/{id}", get(attachment).delete(delete_attachment))
        .demo(Method::DELETE, Demo::Write)
        .route("/notebook/attachments/{id}/preview.pdf", get(attachment_preview_pdf))
        .route("/notebook/entries/{entry}", axum::routing::patch(patch_entry).delete(remove_entry))
        .demo(Method::PATCH, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route("/notebook/entries/{entry}/move", post(move_entry))
        .demo(Method::POST, Demo::Write)
        .route("/notebook/trash", get(trash_list))
        .route("/notebook/trash/empty", post(empty_trash))
        .route("/notebook/day/{date}", get(day).post(day_or_create))
        .demo_capped(Method::POST, Demo::Write, "notes", 400)
        .route("/notebook/days", get(days))
        .route("/notebook/export", get(export))
        .route("/notebook/import", get(imports))
        .route("/notebook/import/trilium", post(import_trilium).layer(axum::extract::DefaultBodyLimit::disable()))
        .route("/notebook/import/{id}", get(import_job).delete(delete_import))
        .layer(axum::middleware::from_fn(guard))
        .authed()
}
