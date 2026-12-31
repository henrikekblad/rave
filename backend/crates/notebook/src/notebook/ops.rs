//! The notebook as the web (`crate::web::notebook`) and AI agents (rave-mcp's `tools::notebook`)
//! use it: the signed-in user's database, the notes the API answers with,
//! making a note, the search, and the event every change publishes.

use std::collections::{HashMap, HashSet};

use axum::http::StatusCode;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::db::tags::MessageTag;
use crate::error::AppError;
use crate::notebook::db::{self as ndb, NoteRow, NotebookError};
use crate::realtime::events::MailEvent;
use rave_app::Services;
use crate::search::highlight::{Highlighter, Target};

pub mod codes {
    pub const DISABLED: &str = "NOTEBOOK_DISABLED";
    pub const NOT_FOUND: &str = "NOTEBOOK_NOT_FOUND";
    pub const CYCLE: &str = "NOTEBOOK_CYCLE";
    pub const EXISTS: &str = "NOTEBOOK_ALREADY_THERE";
    pub const IN_TRASH: &str = "NOTEBOOK_IN_TRASH";
    pub const NOT_IN_TRASH: &str = "NOTEBOOK_NOT_IN_TRASH";
    pub const CONFLICT: &str = "NOTEBOOK_CONFLICT";
    pub const IF_MATCH_REQUIRED: &str = "NOTEBOOK_IF_MATCH_REQUIRED";
    pub const INVALID: &str = "NOTEBOOK_INVALID";
    pub const TOO_LARGE: &str = "NOTEBOOK_TOO_LARGE";
    pub const QUOTA_EXCEEDED: &str = "FILES_QUOTA_EXCEEDED";
    pub const IMPORT_BUSY: &str = "NOTEBOOK_IMPORT_BUSY";
}

pub fn status(status: StatusCode, code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Status { status, code, message: message.into() }.with_code(code)
}

pub fn notebook_error(e: NotebookError) -> AppError {
    match e {
        NotebookError::NotFound => status(StatusCode::NOT_FOUND, codes::NOT_FOUND, "No such note"),
        NotebookError::Cycle => status(StatusCode::BAD_REQUEST, codes::CYCLE, "A note cannot go below itself"),
        NotebookError::Exists => status(StatusCode::CONFLICT, codes::EXISTS, "The note is in that place already"),
        NotebookError::Trashed => status(StatusCode::CONFLICT, codes::IN_TRASH, "The note is in the trash"),
        NotebookError::NotInTrash => status(StatusCode::BAD_REQUEST, codes::NOT_IN_TRASH, "Not in the trash (restore the note that took it along)"),
        NotebookError::Conflict(rev) => {
            status(StatusCode::CONFLICT, codes::CONFLICT, "The note changed since it was opened; what was sent is kept as a revision").with_detail(rev.to_string())
        }
        NotebookError::OverQuota => status(StatusCode::INSUFFICIENT_STORAGE, codes::QUOTA_EXCEEDED, "Your files are at their quota"),
        NotebookError::TooLarge => status(StatusCode::PAYLOAD_TOO_LARGE, codes::TOO_LARGE, "Too large"),
        NotebookError::Invalid(why) => status(StatusCode::BAD_REQUEST, codes::INVALID, why),
        NotebookError::Db(e) => AppError::InternalError(format!("Notes: {e}")),
        NotebookError::Internal(e) => AppError::InternalError(format!("Notes: {e}")),
    }
}

/// Run `f` on the user's database.
pub async fn run<T: Send + 'static>(
    services: &Services,
    session: &SessionState,
    f: impl FnOnce(&Connection) -> ndb::R<T> + Send + 'static,
) -> Result<T, AppError> {
    if services.db_pool_manager.gate().is_deleted(&session.user_hash) {
        return Err(AppError::NotFound("This user's data is being removed".into()));
    }
    crate::db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| Ok::<_, crate::db::DbError>(f(c)))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?
        .map_err(notebook_error)
}

/// Tell the user's other tabs and devices, and update the search index.
pub async fn publish(services: &Services, session: &SessionState, ids: Vec<String>) {
    services.event_bus.publish(&session.user_hash, MailEvent::NotebookChanged { ids }).await;
    crate::notebook::index::changed(&services.search_engine, &services.db_pool_manager, &session.user_hash);
}

pub fn note_id(raw: &str) -> Result<String, AppError> {
    crate::notebook::valid_id(raw).then(|| raw.to_string()).ok_or_else(|| notebook_error(NotebookError::NotFound))
}

/// `"root"`, empty or absent: the top.
pub fn parent_param(raw: Option<&str>) -> Result<Option<String>, AppError> {
    match raw.map(str::trim) {
        None | Some("") | Some("root") => Ok(None),
        Some(p) => note_id(p).map(Some),
    }
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NoteCrumb {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
}

/// One place of a note with the notes above it (breadcrumbs).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NotePlace {
    pub entry_id: i64,
    pub parent_id: Option<String>,
    pub prefix: Option<String>,
    /// From the top down to the parent (empty: at the top).
    pub path: Vec<NoteCrumb>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NoteAttachmentEntry {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub created_at: i64,
    pub created_by: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NoteAttribute {
    /// `label` or `relation` (a relation's value is a note id).
    pub kind: String,
    pub name: String,
    pub value: String,
}

/// A note with its body and everything around it.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NoteDetail {
    pub id: String,
    pub title: String,
    /// `text` (Markdown with the allowed HTML subset) or `code`.
    pub kind: String,
    /// A code note's language.
    pub lang: Option<String>,
    /// As in [`NotebookChild`].
    pub source_type: String,
    pub body: String,
    pub created_at: i64,
    pub modified_at: i64,
    /// `web`, `android`, `mcp:<token>`, `import`.
    pub created_by: String,
    pub modified_by: String,
    pub hidden: bool,
    pub protected: bool,
    pub trashed_at: Option<i64>,
    /// Send it back as `If-Match` with a change of title or body.
    pub etag: String,
    pub tags: Vec<MessageTag>,
    /// Its live places (more than one: a clone), each with its path.
    pub places: Vec<NotePlace>,
    pub attributes: Vec<NoteAttribute>,
    pub attachments: Vec<NoteAttachmentEntry>,
    /// Notes linking here.
    pub backlinks: i64,
    /// For a day note: its date (`YYYY-MM-DD`).
    pub day: Option<String>,
    /// Its emoji icon (the label `iconEmoji`, or Trilium's `iconClass` as an emoji).
    pub icon: Option<String>,
    /// Marked "Use as template" (the label `template`).
    pub template: bool,
    /// The template new day notes are made from (the label `dayTemplate`).
    pub day_template: bool,
    /// The body sent was changed when saved (HTML outside the subset made text): load it again.
    pub sanitized: bool,
}

/// A note in a list (backlinks, search, trash).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NoteSummary {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub modified_at: i64,
    /// Its first place's path (`Projects / Garden`), empty at the top.
    pub path: String,
    pub tags: Vec<MessageTag>,
    pub icon: Option<String>,
    /// In search results: plain text around the match.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub snippet: Option<String>,
    /// `[start, end)` of the matched words in `snippet`, UTF-16 units.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub snippet_highlights: Option<Vec<[u32; 2]>>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NoteListResponse {
    pub items: Vec<NoteSummary>,
    pub total: i64,
}

#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct CreateNoteBody {
    /// `null` or absent: at the top.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub parent_id: Option<String>,
    /// Among the parent's children (0 first); absent: last.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub position: Option<u32>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub body: Option<String>,
    /// `text` (default) or `code`.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub kind: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub lang: Option<String>,
    /// Tag ids.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub tags: Option<Vec<String>>,
    /// Made from this template: its text, icon, tags and the notes below it
    /// (`body`, `kind` and `lang` are not used then; an empty title takes
    /// the template's).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub template_id: Option<String>,
}

fn crumbs(path: Vec<(String, String)>, icons: &HashMap<String, String>) -> Vec<NoteCrumb> {
    path.into_iter().map(|(id, title)| NoteCrumb { icon: icons.get(&id).cloned(), id, title }).collect()
}

/// The note as the API gives it.
pub fn detail(c: &Connection, n: NoteRow) -> ndb::R<NoteDetail> {
    let tags = ndb::tags_of(c, std::slice::from_ref(&n.id))?.remove(&n.id).unwrap_or_default();
    let paths = ndb::paths(c, &n.id)?;
    let above: Vec<String> = paths.iter().flat_map(|(_, p)| p.iter().map(|(id, _)| id.clone())).collect();
    let icons = ndb::icons_of(c, &above)?;
    let places = paths.into_iter().map(|(e, path)| NotePlace { entry_id: e.id, parent_id: e.parent_id, prefix: e.prefix, path: crumbs(path, &icons) }).collect();
    let attrs = ndb::attributes(c, &n.id)?;
    let icon = ndb::icon_of(&attrs);
    let label = |name: &str| attrs.iter().any(|a| a.kind == "label" && a.name == name);
    let (template, day_template) = (label(ndb::TEMPLATE), label(ndb::DAY_TEMPLATE));
    let attributes = attrs.into_iter().map(|a| NoteAttribute { kind: a.kind, name: a.name, value: a.value }).collect();
    let attachments = ndb::attachments_of(c, &n.id)?
        .into_iter()
        .map(|a| NoteAttachmentEntry { id: a.id, name: a.name, mime: a.mime, size: a.size, created_at: a.created_at, created_by: a.created_by })
        .collect();
    let backlinks = ndb::backlinks(c, &n.id)?.len() as i64;
    let day = ndb::date_of(c, &n.id)?;
    Ok(NoteDetail {
        id: n.id,
        title: n.title,
        kind: n.kind,
        lang: n.lang,
        source_type: n.source_type,
        body: n.body,
        created_at: n.created_at,
        modified_at: n.modified_at,
        created_by: n.created_by,
        modified_by: n.modified_by,
        hidden: n.hidden,
        protected: n.protected,
        trashed_at: n.trashed_at,
        etag: n.etag,
        tags,
        places,
        attributes,
        attachments,
        backlinks,
        day,
        icon,
        template,
        day_template,
        sanitized: false,
    })
}

/// The first place's path as text (`A / B`).
fn path_text(c: &Connection, id: &str) -> ndb::R<String> {
    Ok(ndb::paths(c, id)?.into_iter().next().map(|(_, p)| p.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join(" / ")).unwrap_or_default())
}

pub fn summaries(c: &Connection, rows: Vec<NoteRow>) -> ndb::R<Vec<NoteSummary>> {
    let ids: Vec<String> = rows.iter().map(|n| n.id.clone()).collect();
    let mut tags = ndb::tags_of(c, &ids)?;
    let mut icons = ndb::icons_of(c, &ids)?;
    rows.into_iter()
        .map(|n| {
            Ok(NoteSummary {
                path: path_text(c, &n.id)?,
                tags: tags.remove(&n.id).unwrap_or_default(),
                icon: icons.remove(&n.id),
                id: n.id,
                title: n.title,
                kind: n.kind,
                modified_at: n.modified_at,
                snippet: None,
                snippet_highlights: None,
            })
        })
        .collect()
}

/// Make a note (the web's and agents' way).
pub async fn create_note(services: &Services, session: &SessionState, body: CreateNoteBody, by: String) -> Result<NoteDetail, AppError> {
    let parent = parent_param(body.parent_id.as_deref())?;
    let template = body.template_id.as_deref().map(note_id).transpose()?;
    let sent = body.body.clone().unwrap_or_default();
    let tags = body.tags.unwrap_or_default();
    let new = ndb::NewNote {
        parent,
        index: body.position.map(|p| p as usize),
        title: body.title,
        body: sent.clone(),
        kind: body.kind,
        lang: body.lang,
        by,
        ..Default::default()
    };
    let d = run(services, session, move |c| {
        ndb::tx(c, |c| {
            let n = match &template {
                Some(tpl) => ndb::create_from_template(c, tpl, new.parent.as_deref(), new.index, Some(&new.title), &new.by, crate::notebook::now())?,
                None => ndb::create(c, &new, crate::notebook::now())?,
            };
            for t in &tags {
                ndb::set_tag(c, &n.id, t, true)?;
            }
            let sanitized = template.is_none() && n.body != sent;
            Ok(NoteDetail { sanitized, ..detail(c, n)? })
        })
    })
    .await?;
    publish(services, session, vec![d.id.clone()]).await;
    Ok(d)
}

/// The parts of a notes search: free words, `title:` words, `tag:` names.
#[derive(Debug, Default, PartialEq)]
pub struct NotesQuery {
    pub words: Vec<String>,
    pub title_words: Vec<String>,
    pub tags: Vec<String>,
    pub not_tags: Vec<String>,
}

/// Words of a query; `"quoted words"` stay one.
fn split_query(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in q.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn parse_query(q: &str) -> NotesQuery {
    let mut out = NotesQuery::default();
    for w in split_query(q) {
        let lower = w.to_lowercase();
        if let Some(t) = lower.strip_prefix("tag:").or_else(|| lower.strip_prefix('#')).filter(|t| !t.is_empty()) {
            out.tags.push(t.to_string());
        } else if let Some(t) = lower.strip_prefix("-tag:").filter(|t| !t.is_empty()) {
            out.not_tags.push(t.to_string());
        } else if let Some(t) = w.strip_prefix("title:").filter(|t| !t.is_empty()) {
            out.title_words.push(t.to_string());
        } else {
            out.words.push(w);
        }
    }
    out
}

const SNIPPET_CHARS: usize = 160;

/// Plain text of a Markdown body for a snippet (markup characters out).
fn plain(body: &str) -> String {
    body.chars().map(|c| if matches!(c, '#' | '*' | '_' | '`' | '>' | '|' | '[' | ']') { ' ' } else { c }).collect()
}

/// Search the notebook: notes (live, not protected; `hidden`: also those
/// hidden from agents) matching every word in their title, body or tags,
/// `title:` words in the title, with every `tag:` and none of the `-tag:`.
/// Best first; without words, newest change first.
pub async fn search_notes(services: &Services, session: &SessionState, q: &str, offset: u32, limit: u32, with_hidden: bool) -> Result<NoteListResponse, AppError> {
    let parsed = parse_query(q);
    let user = session.user_hash.clone();
    let engine = services.search_engine.clone();
    let words = parsed.words.clone();
    let title_words = parsed.title_words.clone();
    let (tags, not_tags) = (parsed.tags.clone(), parsed.not_tags.clone());
    let (mut items, total) = run(services, session, move |c| {
        let all_tags = crate::db::tags::all_tags(c)?;
        let tag_ids = |names: &[String]| -> Vec<Option<String>> {
            names.iter().map(|n| all_tags.iter().find(|t| t.name.to_lowercase() == *n).map(|t| t.id.clone())).collect()
        };
        let mut must: Option<HashSet<String>> = None;
        for t in tag_ids(&tags) {
            let set = match t {
                Some(id) => ndb::with_tag(c, &id)?,
                None => HashSet::new(),
            };
            must = Some(match must {
                Some(m) => m.intersection(&set).cloned().collect(),
                None => set,
            });
        }
        let mut never: HashSet<String> = HashSet::new();
        for id in tag_ids(&not_tags).into_iter().flatten() {
            never.extend(ndb::with_tag(c, &id)?);
        }
        if !with_hidden {
            never.extend(ndb::hidden_ids(c)?);
        }
        let ranked: Vec<String> = if words.is_empty() && title_words.is_empty() {
            let mut stmt = c.prepare("SELECT id FROM notes WHERE trashed_at IS NULL AND protected = 0 ORDER BY modified_at DESC")?;
            stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?
        } else {
            crate::notebook::index::sync_blocking(&engine, c, &user).map_err(NotebookError::Internal)?;
            let ix = engine.open_notebook_index(&user).map_err(NotebookError::Internal)?;
            ix.search(&words, &title_words, 5_000).map_err(NotebookError::Internal)?.into_iter().map(|(id, _)| id).collect()
        };
        let hits: Vec<String> = ranked.into_iter().filter(|id| !never.contains(id) && must.as_ref().is_none_or(|m| m.contains(id))).collect();
        let total = hits.len() as i64;
        let page: Vec<NoteRow> = hits.iter().skip(offset as usize).take(limit as usize).filter_map(|id| ndb::get(c, id).ok()).collect();
        Ok((summaries(c, page.clone())?.into_iter().zip(page).collect::<Vec<_>>(), total))
    })
    .await?;
    let highlighter = Highlighter::parse(&parsed.words.join(" "));
    let out = items
        .drain(..)
        .map(|(mut s, n)| {
            if !parsed.words.is_empty()
                && let Some(snippet) = highlighter.fragment(Target::AttachmentText, &plain(&n.body), SNIPPET_CHARS)
            {
                s.snippet_highlights = Some(highlighter.ranges(Target::AttachmentText, &snippet));
                s.snippet = Some(snippet);
            }
            s
        })
        .collect();
    Ok(NoteListResponse { items: out, total })
}

/// The journal's top note's name unless the browser gives one.
pub const JOURNAL: &str = "Journal";
