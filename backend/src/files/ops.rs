//! A user's files as the web (`routes::files`), WebDAV (`crate::webdav`) and
//! AI agents (`crate::mcp`) change and find them: the store and quota of the
//! signed-in user, the entries the API answers with, search, folders, moves
//! and renames, tags and new files, and the event every change publishes.

use std::collections::{HashMap, HashSet};

use axum::http::StatusCode;
use rusqlite::Connection;
use serde::Serialize;

use crate::auth::session::SessionState;
use crate::db::tags::MessageTag;
use crate::error::AppError;
use crate::files::db::{self as fdb, FileRow, FilesError, NewContent, OnExisting};
use crate::files::ingest::{Ingest, IngestError};
use crate::files::store::{self, StageError, Store};
use crate::files::{kinds, names, query};
use crate::folder_cipher::FolderCipher;
use crate::realtime::events::MailEvent;
use crate::app::AppServices;
use crate::search::highlight::{Highlighter, Target};

/// Items per page at most.
pub(crate) const MAX_LIMIT: u32 = 500;

/// Trash in `FilesChanged.folders`.
pub(crate) const TRASH: i64 = -1;

pub mod codes {
    pub const DISABLED: &str = "FILES_DISABLED";
    pub const NOT_FOUND: &str = "FILES_NOT_FOUND";
    pub const BAD_NAME: &str = "FILES_BAD_NAME";
    pub const NAME_TAKEN: &str = "FILES_NAME_TAKEN";
    pub const NOT_A_FOLDER: &str = "FILES_NOT_A_FOLDER";
    pub const MOVE_INTO_ITSELF: &str = "FILES_MOVE_INTO_ITSELF";
    pub const IN_TRASH: &str = "FILES_IN_TRASH";
    pub const NOT_IN_TRASH: &str = "FILES_NOT_IN_TRASH";
    pub const QUOTA_EXCEEDED: &str = "FILES_QUOTA_EXCEEDED";
    pub const TOO_LARGE: &str = "FILES_TOO_LARGE";
    pub const IF_MATCH_REQUIRED: &str = "FILES_IF_MATCH_REQUIRED";
    pub const CONFLICT: &str = "FILES_CONFLICT";
    pub const UPLOAD_FAILED: &str = "FILES_UPLOAD_FAILED";
    pub const TOO_MANY_UPLOADS: &str = "FILES_TOO_MANY_UPLOADS";
    pub const IMAGE_UNSUPPORTED: &str = "FILES_IMAGE_UNSUPPORTED";
    pub const IMAGE_TOO_LARGE: &str = "FILES_IMAGE_TOO_LARGE";
    pub const IMAGE_BAD_OPS: &str = "FILES_IMAGE_BAD_OPS";
    pub const IMAGE_FAILED: &str = "FILES_IMAGE_FAILED";
    pub const NO_THUMBNAIL: &str = "FILES_NO_THUMBNAIL";
    pub const IMAGE_UNAVAILABLE: &str = "FILES_IMAGE_UNAVAILABLE";
    /// `FILES_DIR` is set but the user's files are not there (left in
    /// `DATA_DIR`, or the share missing): Files is refused until an
    /// administrator fixes it (the log says how).
    pub const STORAGE_UNAVAILABLE: &str = "FILES_STORAGE_UNAVAILABLE";
    /// The same bytes are a live file already (`detail`: its path); see
    /// [`super::duplicate_response`].
    pub const DUPLICATE: &str = "FILES_DUPLICATE";
    /// A folder's retention lock holds the file (`detail`: until which day,
    /// `YYYY-MM-DD`): not deleted, moved out or its versions removed.
    pub const RETAINED: &str = "FILES_RETAINED";
    /// Only for a folder: a file has no retention lock of its own.
    pub const RETENTION_FOLDER_ONLY: &str = "FILES_RETENTION_FOLDER_ONLY";
}

/// An error with its code, so a `detail` (a name, a path) can be added.
pub(crate) fn status(status: StatusCode, code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Status { status, code, message: message.into() }.with_code(code)
}

pub(crate) fn files_error(e: FilesError) -> AppError {
    match e {
        FilesError::NotFound => status(StatusCode::NOT_FOUND, codes::NOT_FOUND, "No such file or folder"),
        FilesError::BadName(n) => AppError::BadRequest("This name cannot be used".into()).with_code(codes::BAD_NAME).with_detail(n.detail()),
        FilesError::Exists(name) => status(StatusCode::CONFLICT, codes::NAME_TAKEN, "An item of that name is already there").with_detail(name),
        FilesError::NotAFolder => status(StatusCode::BAD_REQUEST, codes::NOT_A_FOLDER, "Not a folder"),
        FilesError::Cycle => status(StatusCode::BAD_REQUEST, codes::MOVE_INTO_ITSELF, "A folder cannot go into itself"),
        FilesError::Trashed => status(StatusCode::CONFLICT, codes::IN_TRASH, "It is in the trash"),
        FilesError::NotInTrash => status(StatusCode::BAD_REQUEST, codes::NOT_IN_TRASH, "Not in the trash (restore the folder it is in)"),
        FilesError::OverQuota => status(StatusCode::INSUFFICIENT_STORAGE, codes::QUOTA_EXCEEDED, "Your files are at their quota"),
        FilesError::TooLarge => status(StatusCode::PAYLOAD_TOO_LARGE, codes::TOO_LARGE, "The file is too large"),
        FilesError::Retained(until) => {
            let day = crate::files::retention_lock::day(until);
            status(StatusCode::LOCKED, codes::RETAINED, format!("Kept by a folder's retention lock until {day}")).with_detail(day)
        }
        FilesError::Db(e) => AppError::InternalError(format!("Files: {e}")),
    }
}

/// One of the user's few upload slots (`store::MAX_UPLOADS`) in `store`
/// with `quota`, or 429.
pub(crate) fn begin_ingest(services: &AppServices, session: &SessionState, store: Store, quota: Option<u64>) -> Result<Ingest, AppError> {
    Ingest::begin(services.db_pool_manager.clone(), &session.user_hash, store, quota, crate::files::max_upload_bytes(&services.config)).ok_or_else(|| {
        status(StatusCode::TOO_MANY_REQUESTS, codes::TOO_MANY_UPLOADS, format!("At most {} uploads at once", store::MAX_UPLOADS))
    })
}

/// [`begin_ingest`] with the user's store and quota.
pub(crate) async fn ingest(services: &AppServices, session: &SessionState) -> Result<Ingest, AppError> {
    let store = store_for(services, session).await?;
    let quota = quota(services, session).await?;
    begin_ingest(services, session, store, quota)
}

pub(crate) fn stage_error(e: StageError) -> AppError {
    match e {
        StageError::TooLarge => files_error(FilesError::TooLarge),
        StageError::OverQuota => files_error(FilesError::OverQuota),
        StageError::Body(e) => status(StatusCode::BAD_REQUEST, codes::UPLOAD_FAILED, format!("The upload broke off: {e}")),
        StageError::Io(e) => AppError::InternalError(format!("Files: could not store the upload: {e}")),
    }
}

pub(crate) fn ingest_error(e: IngestError<FilesError>) -> AppError {
    match e {
        IngestError::Stage(e) => stage_error(e),
        IngestError::Place(e) => AppError::InternalError(format!("Files: could not store the upload: {e}")),
        IngestError::Internal(e) => AppError::from(e),
        IngestError::Refused(e) => files_error(e),
    }
}

/// Run `f` on the user's database.
pub(crate) async fn run<T: Send + 'static>(
    services: &AppServices,
    session: &SessionState,
    f: impl FnOnce(&Connection) -> fdb::R<T> + Send + 'static,
) -> Result<T, AppError> {
    crate::db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| Ok(f(c)))
        .await
        .map_err(AppError::InternalError)?
        .map_err(files_error)
}

/// What a user is told when their files are not where `FILES_DIR` says
/// (the paths and what to do are in the server's log).
const STORAGE_MESSAGE: &str =
    "Your files are not available right now: the server's file storage needs an administrator's attention. Nothing has been deleted.";

pub(crate) fn storage_unavailable() -> AppError {
    status(StatusCode::SERVICE_UNAVAILABLE, codes::STORAGE_UNAVAILABLE, STORAGE_MESSAGE)
}

pub(crate) async fn store_for(services: &AppServices, session: &SessionState) -> Result<Store, AppError> {
    if services.db_pool_manager.gate().is_deleted(&session.user_hash) {
        return Err(AppError::NotFound("This user's data is being removed".into()));
    }
    let store = Store::of(&services.config, &session.user_hash).ok_or_else(|| AppError::BadRequest("Not a user".into()))?;
    // Also for what reaches the handlers without the guard (agents' tools).
    crate::files::check_placement(&services.config, &services.db_pool_manager, &session.user_hash)
        .await
        .map_err(|_| storage_unavailable())?;
    Ok(store)
}

/// The user's quota in bytes (`None`: no limit).
pub(crate) async fn quota(services: &AppServices, session: &SessionState) -> Result<Option<u64>, AppError> {
    let hash = session.user_hash.clone();
    let mb = crate::db::server::with_server_db(&services.server_db, move |c| crate::db::server::files_quota_for_hash(c, &hash))
        .await
        .map_err(AppError::from)?;
    Ok(crate::files::quota_bytes(&services.config, mb))
}

pub(crate) async fn publish(services: &AppServices, session: &SessionState, folders: Vec<i64>, ids: Vec<i64>) {
    let mut folders = folders;
    folders.sort_unstable();
    folders.dedup();
    services.event_bus.publish(&session.user_hash, MailEvent::FilesChanged { folders, ids }).await;
    crate::files::text::changed(&session.user_hash);
}

pub(crate) fn folder_of(f: &FileRow) -> i64 {
    f.parent_id.unwrap_or(0)
}

/// 404 `FILES_DISABLED`: for what takes from Files outside its routes (a note's attachment).
pub(crate) fn disabled() -> AppError {
    status(StatusCode::NOT_FOUND, codes::DISABLED, "Files are not enabled on this server")
}

/// A mail attachment a file was saved from.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FileSourceMessage {
    /// The folder's id for this session (as the message routes take it).
    pub folder_id: String,
    pub uid: u32,
    pub attachment_id: String,
}

/// The chat message a file was saved from.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FileSourceChat {
    /// `main` or `external`.
    pub account: String,
    pub room_id: String,
    pub event_id: String,
}

/// A file or folder of My files.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FileEntry {
    pub id: i64,
    /// `null`: at the top of My files.
    pub parent_id: Option<i64>,
    pub name: String,
    /// `file` or `folder`.
    pub kind: String,
    /// `docs`, `sheets`, `slides`, `pdf`, `images`, `other`, or `folder`.
    pub file_type: String,
    /// The current version's bytes (0 for a folder).
    pub size: i64,
    pub mime: String,
    /// Seconds since the epoch.
    pub created_at: i64,
    pub modified_at: i64,
    pub trashed_at: Option<i64>,
    /// Changes with each new current version; send it back as `If-Match`.
    pub etag: String,
    pub version_id: Option<i64>,
    /// `upload`, `attachment`, `chat`, `editor`, `import`.
    pub source: String,
    /// For `attachment`: the message it came from.
    pub source_message: Option<FileSourceMessage>,
    /// For `chat`: the chat message it came from.
    pub source_chat: Option<FileSourceChat>,
    pub tags: Vec<MessageTag>,
    /// The folders it is in (`Projects/Specs`), in search results.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub path: Option<String>,
    /// In search results that matched the file's text: plain text around
    /// the match (from the file: not HTML).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub snippet: Option<String>,
    /// `[start, end)` of the matched words in `snippet`, in UTF-16 code
    /// units.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub snippet_highlights: Option<Vec<[u32; 2]>>,
    /// Its document fields (date, correspondent, type, ASN), when any is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub document: Option<crate::files::docs::DocSummary>,
    /// A folder's own retention lock: keep what is in it this many years
    /// after the end of the year each file was added.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub retention_years: Option<u32>,
    /// A file a retention lock holds: until then (seconds since the epoch)
    /// it cannot be deleted, moved out of its locked folder or have versions
    /// removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub held_until: Option<i64>,    /// A document's pages (a PDF's, a Word, PowerPoint or OpenDocument
    /// file's own count), when counted (`crate::files::pages`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub pages: Option<i64>,
}

/// `chat:<account>/<room>/<event>` (room IDs hold no `/`; an event ID may).
pub(crate) fn chat_source_parts(source: &str) -> Option<FileSourceChat> {
    let rest = source.strip_prefix("chat:")?;
    let mut parts = rest.splitn(3, '/');
    let (account, room, event) = (parts.next()?, parts.next()?, parts.next()?);
    (!account.is_empty() && !room.is_empty() && !event.is_empty())
        .then(|| FileSourceChat { account: account.to_string(), room_id: room.to_string(), event_id: event.to_string() })
}

pub(crate) fn source_parts(source: &str, cipher: &FolderCipher) -> (String, Option<FileSourceMessage>) {
    let (kind, rest) = source.split_once(':').unwrap_or((source, ""));
    if kind != "attachment" {
        return (kind.to_string(), None);
    }
    // attachment:<folder>/<uid>/<part>; the folder may hold `/`.
    let mut parts = rest.rsplitn(3, '/');
    let (part, uid, folder) = (parts.next(), parts.next().and_then(|u| u.parse().ok()), parts.next());
    let message = match (folder, uid, part) {
        (Some(folder), Some(uid), Some(part)) => {
            Some(FileSourceMessage { folder_id: cipher.encrypt(folder).as_str().to_string(), uid, attachment_id: part.to_string() })
        }
        _ => None,
    };
    (kind.to_string(), message)
}

pub(crate) fn entry(f: FileRow, tags: Vec<MessageTag>, cipher: &FolderCipher) -> FileEntry {
    let (source, source_message) = source_parts(&f.source, cipher);
    let source_chat = chat_source_parts(&f.source);
    let file_type = if f.is_folder() { "folder" } else { kinds::kind_of(&f.name, &f.mime) };
    FileEntry {
        id: f.id,
        parent_id: f.parent_id,
        file_type: file_type.to_string(),
        name: f.name,
        kind: f.kind,
        size: f.size,
        mime: f.mime,
        created_at: f.created_at,
        modified_at: f.modified_at,
        trashed_at: f.trashed_at,
        etag: f.etag,
        version_id: f.current_version_id,
        source,
        source_message,
        source_chat,
        tags,
        path: None,
        snippet: None,
        snippet_highlights: None,
        document: None,
        retention_years: None,
        held_until: None,
        pages: None,
    }
}

/// The retention lock of each entry: a folder's own years, until when a
/// file is held (nothing to do when no folder has a lock).
pub(crate) fn add_retention(conn: &Connection, items: &mut [FileEntry]) -> fdb::R<()> {
    let mut holds = crate::files::retention_lock::Holds::load(conn)?;
    if holds.is_empty() {
        return Ok(());
    }
    let now = crate::files::now();
    for f in items.iter_mut() {
        if f.kind == fdb::KIND_FOLDER {
            f.retention_years = holds.own(f.id).map(|l| l.years);
        } else {
            f.held_until = holds.file_held_until(conn, f.parent_id, &f.name, f.created_at, now)?;
        }
    }
    Ok(())
}

pub(crate) fn cipher(session: &SessionState) -> FolderCipher {
    FolderCipher::new(&session.folder_key)
}

/// Rows with their tags, as entries.
pub(crate) fn entries(conn: &Connection, rows: Vec<FileRow>, cipher: &FolderCipher) -> fdb::R<Vec<FileEntry>> {
    let ids = rows.iter().map(|f| f.id).collect::<Vec<_>>();
    let mut tags = fdb::tags_of(conn, &ids)?;
    let mut docs = crate::files::docs::store::summaries(conn, &ids).map_err(doc_db_error)?;
    let mut pages = fdb::pages_of(conn, &ids)?;
    let mut out: Vec<FileEntry> = rows
        .into_iter()
        .map(|f| {
            let (t, d, p) = (tags.remove(&f.id).unwrap_or_default(), docs.remove(&f.id), pages.remove(&f.id));
            FileEntry { document: d, pages: p, ..entry(f, t, cipher) }
        })
        .collect();
    add_retention(conn, &mut out)?;
    Ok(out)
}

/// A document fields read failure as a Files one.
pub(crate) fn doc_db_error(e: crate::files::docs::DocError) -> FilesError {
    match e {
        crate::files::docs::DocError::NotFound => FilesError::NotFound,
        crate::files::docs::DocError::Db(e) => FilesError::Db(e),
        other => FilesError::Db(crate::db::DbError::corrupt(format!("{other:?}"))),
    }
}

pub(crate) fn one(conn: &Connection, f: FileRow, cipher: &FolderCipher) -> fdb::R<FileEntry> {
    Ok(entries(conn, vec![f], cipher)?.remove(0))
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FileItemsResponse {
    pub items: Vec<FileEntry>,
    pub total: i64,
}

/// The folder path of each row (lower case, `/`-separated, empty at the top).
pub(crate) fn paths(rows: &[FileRow]) -> HashMap<i64, String> {
    let by_id: HashMap<i64, &FileRow> = rows.iter().map(|f| (f.id, f)).collect();
    let mut out = HashMap::new();
    for f in rows {
        let mut parts = Vec::new();
        let mut up = f.parent_id;
        while let Some(p) = up.and_then(|id| by_id.get(&id)) {
            if parts.len() > 4096 {
                break;
            }
            parts.push(p.name.as_str());
            up = p.parent_id;
        }
        parts.reverse();
        out.insert(f.id, parts.join("/"));
    }
    out
}

/// Most text matches looked at per search.
const MAX_TEXT_HITS: usize = 1000;

/// Longest snippet of a file's text, in characters.
const SNIPPET_CHARS: usize = 200;

/// What the Files index found for a query: score per file id, for the whole
/// query and (with both free text and `content:`) for `content:` alone.
#[derive(Default)]
struct TextHits {
    all: HashMap<i64, f32>,
    content_only: HashMap<i64, f32>,
}

/// Ask the user's Files index (none yet: nothing found there).
async fn text_hits(services: &AppServices, user: &str, parsed: &query::FileQuery) -> TextHits {
    if parsed.trash || !parsed.has_text() || !services.search_engine.has_files_index(user) {
        return TextHits::default();
    }
    let (engine, user, words, content) = (services.search_engine.clone(), user.to_string(), parsed.words.clone(), parsed.content_words.clone());
    let found = tokio::task::spawn_blocking(move || -> Result<TextHits, String> {
        let ix = engine.open_files_index(&user)?;
        let all = ix.search(&words, &content, MAX_TEXT_HITS)?.into_iter().collect();
        let content_only = if !words.is_empty() && !content.is_empty() { ix.search(&[], &content, MAX_TEXT_HITS)?.into_iter().collect() } else { HashMap::new() };
        Ok(TextHits { all, content_only })
    })
    .await;
    match found {
        Ok(Ok(hits)) => hits,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "Files search: the text index could not be searched; names only");
            TextHits::default()
        }
        Err(_) => TextHits::default(),
    }
}

/// How a file matched: a name match first (newest first, as without
/// text), then text matches, best first.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Rank {
    Name,
    Text(f32),
}

/// How `f` matches `parsed` (with the index's `hits`), if it does.
fn rank(parsed: &query::FileQuery, hits: &TextHits, f: &FileRow) -> Option<Rank> {
    let name_hit = parsed.name_has_words(&f.name);
    let text = hits.all.get(&f.id).copied();
    if parsed.content_words.is_empty() {
        return if name_hit { Some(Rank::Name) } else { text.map(Rank::Text) };
    }
    // `content:` words must be in the text; free words in the name or text.
    if name_hit && (parsed.words.is_empty() || hits.content_only.contains_key(&f.id)) {
        return match (parsed.words.is_empty(), text) {
            (true, Some(score)) => Some(Rank::Text(score)),
            (true, None) => None,
            (false, _) => Some(Rank::Name),
        };
    }
    text.map(Rank::Text)
}

/// A snippet of each text-matched file's text with the query's words
/// highlighted (plain text, from untrusted files; ranges in UTF-16 units).
async fn add_snippets(services: &AppServices, user: &str, parsed: &query::FileQuery, items: &mut [FileEntry], text_matched: &HashSet<i64>) {
    let ids: Vec<i64> = items.iter().map(|f| f.id).filter(|id| text_matched.contains(id)).collect();
    if ids.is_empty() {
        return;
    }
    let (engine, user) = (services.search_engine.clone(), user.to_string());
    let texts = tokio::task::spawn_blocking(move || engine.open_files_index(&user).map(|ix| ix.texts(&ids))).await;
    let Ok(Ok(texts)) = texts else { return };
    let words: Vec<String> = parsed.words.iter().chain(&parsed.content_words).cloned().collect();
    let highlighter = Highlighter::parse(&words.join(" "));
    for item in items.iter_mut() {
        let Some(text) = texts.get(&item.id) else { continue };
        if let Some(snippet) = highlighter.fragment(Target::AttachmentText, text, SNIPPET_CHARS) {
            item.snippet_highlights = Some(highlighter.ranges(Target::AttachmentText, &snippet));
            item.snippet = Some(snippet);
        }
    }
}

/// The files of `within` (a share's items, `routes::files_guest`) whose
/// name or text in `user`'s Files index has all of `words`, with their
/// scores, best first. The index is searched among `within` only: the
/// owner's other files neither show nor take places, and every match in
/// the share is found.
pub(crate) async fn text_hits_within(services: &AppServices, user: &str, words: &[String], within: &HashSet<i64>) -> HashMap<i64, f32> {
    if words.is_empty() || within.is_empty() || !services.search_engine.has_files_index(user) {
        return HashMap::new();
    }
    let (engine, user, words) = (services.search_engine.clone(), user.to_string(), words.to_vec());
    let only: Vec<i64> = within.iter().copied().collect();
    let found = tokio::task::spawn_blocking(move || -> Result<Vec<(i64, f32)>, String> {
        let ix = engine.open_files_index(&user)?;
        ix.search_in(&words, &[], Some(&only), only.len())
    })
    .await;
    match found {
        Ok(Ok(hits)) => hits.into_iter().filter(|(id, _)| within.contains(id)).collect(),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "Share search: the text index could not be searched; names only");
            HashMap::new()
        }
        Err(_) => HashMap::new(),
    }
}

/// A snippet of the text of each of `ids` in `user`'s Files index with
/// `words` highlighted (as Files' search: plain text, ranges in UTF-16
/// units). The caller passes only ids it may show.
pub(crate) async fn snippets_of(services: &AppServices, user: &str, words: &[String], ids: Vec<i64>) -> HashMap<i64, (String, Vec<[u32; 2]>)> {
    let mut out = HashMap::new();
    if ids.is_empty() || words.is_empty() {
        return out;
    }
    let (engine, user) = (services.search_engine.clone(), user.to_string());
    let texts = tokio::task::spawn_blocking(move || engine.open_files_index(&user).map(|ix| ix.texts(&ids))).await;
    let Ok(Ok(texts)) = texts else { return out };
    let highlighter = Highlighter::parse(&words.join(" "));
    for (id, text) in texts {
        if let Some(snippet) = highlighter.fragment(Target::AttachmentText, &text, SNIPPET_CHARS) {
            let ranges = highlighter.ranges(Target::AttachmentText, &snippet);
            out.insert(id, (snippet, ranges));
        }
    }
    out
}

/// A copy to keep in Files (`routes::files`' save_copy, [`save_agent_file`]).
pub(crate) struct Saved {
    /// The folder; `None`: `default_folder` at the top (made when missing),
    /// or the top itself without one.
    pub(crate) parent: Option<i64>,
    pub(crate) name: String,
    pub(crate) mime: String,
    /// The link back (`attachment:...`, `chat:...`).
    pub(crate) source: String,
    pub(crate) default_folder: Option<&'static str>,
    /// The message (UID, folder) whose tags the file gets.
    pub(crate) tags_of: Option<(u32, String)>,
    /// Check for a live file with the same bytes first ([`SaveOutcome::AlreadyThere`]):
    /// copies the user keeps from mail, chat and elsewhere; not a new blank
    /// document or an agent's file.
    pub(crate) dedupe: bool,
}

/// What a save came to.
pub(crate) enum SaveOutcome {
    /// The new file.
    Saved(FileEntry),
    /// With [`Saved::dedupe`]: a live file already has these bytes, nothing
    /// was stored; that file, with its `path`.
    AlreadyThere(FileEntry),
}

impl SaveOutcome {
    /// The file, new or there before.
    pub(crate) fn entry(self) -> FileEntry {
        match self {
            SaveOutcome::Saved(f) | SaveOutcome::AlreadyThere(f) => f,
        }
    }
}

/// The live file with these bytes (`fdb::live_with_content`) as an entry
/// with its folder path, for a duplicate answer.
pub(crate) fn existing_entry(c: &Connection, sha256: &str, cipher: &FolderCipher) -> fdb::R<Option<FileEntry>> {
    let Some(f) = fdb::live_with_content(c, sha256)? else { return Ok(None) };
    let path = fdb::display_path(c, f.id)?;
    Ok(Some(FileEntry { path: Some(path), ..one(c, f, cipher)? }))
}

/// 409 `FILES_DUPLICATE`: the same bytes are in Files already. The usual
/// error body (`detail`: the file's path, name included) and `existing`:
/// that file, so the client can open it or send again with the check off.
pub(crate) fn duplicate_response(existing: &FileEntry) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = existing.path.clone().unwrap_or_else(|| existing.name.clone());
    let body = serde_json::json!({
        "error": {
            "code": codes::DUPLICATE,
            "message": format!("Already in Files: {path}"),
            "status": StatusCode::CONFLICT.as_u16(),
            "detail": path,
        },
        "existing": existing,
    });
    (StatusCode::CONFLICT, axum::Json(body)).into_response()
}

/// The user's quota and the room it leaves now (`u64::MAX`: no quota).
pub(crate) async fn quota_and_room(services: &AppServices, session: &SessionState) -> Result<(Option<u64>, u64), AppError> {
    let quota = quota(services, session).await?;
    let used = run(services, session, |c| fdb::usage(c).map(|u| u.used)).await?;
    Ok((quota, quota.map(|q| q.saturating_sub(used)).unwrap_or(u64::MAX)))
}

/// Store `data` as a new file (a numbered name when the name is taken)
/// within the quota, its version by `created_by`.
pub(crate) async fn save_copy_as(services: &AppServices, session: &SessionState, saved: Saved, data: Vec<u8>, created_by: String) -> Result<SaveOutcome, AppError> {
    let mut ingest = ingest(services, session).await?;
    let staged = ingest.stage_bytes(data).await.map_err(ingest_error)?;
    save_staged(services, session, &mut ingest, saved, staged, created_by).await
}

/// A staged blob as a new file ([`save_copy_as`], `routes::files`' save_streamed): the
/// rows written under the user's lock, the quota checked exactly there.
pub(crate) async fn save_staged(
    services: &AppServices,
    session: &SessionState,
    ingest: &mut Ingest,
    saved: Saved,
    staged: store::Staged,
    created_by: String,
) -> Result<SaveOutcome, AppError> {
    let Saved { parent, name, mime, source, default_folder, tags_of, dedupe } = saved;
    let has_default = default_folder.is_some();
    let content = NewContent { sha256: staged.sha256.clone(), size: staged.size, mime, created_by, note: None, source };

    let quota = ingest.quota();
    let cipher = cipher(session);
    let now = crate::files::now();
    let sha = staged.sha256.clone();
    let written = ingest
        .commit(staged, move |c| {
            // Under the user's lock: a save of the same bytes a moment ago counts.
            if dedupe && let Some(existing) = existing_entry(c, &sha, &cipher)? {
                return Ok(SaveOutcome::AlreadyThere(existing));
            }
            let parent = match (parent, default_folder) {
                (Some(p), _) => Some(p),
                (None, Some(d)) => fdb::ensure_folders(c, None, &[d.to_string()], now)?.0,
                (None, None) => None,
            };
            let (f, _) = fdb::add_file(c, parent, &name, &content, OnExisting::Rename, quota, now)?;
            // The message's tags become the file's own.
            if let Some((uid, folder)) = &tags_of {
                let tags = crate::db::tags::get_message_tags(c, *uid, folder)?;
                for t in tags {
                    fdb::set_tag(c, f.id, &t.id, true)?;
                }
            }
            Ok(SaveOutcome::Saved(one(c, fdb::get(c, f.id)?, &cipher)?))
        })
        .await
        .map_err(ingest_error)?;
    let f = match written {
        SaveOutcome::Saved(f) => f,
        there @ SaveOutcome::AlreadyThere(_) => return Ok(there),
    };
    // The default folder may be new at the top.
    let mut folders = vec![f.parent_id.unwrap_or(0)];
    if parent.is_none() && has_default {
        folders.push(0);
    }
    publish(services, session, folders, vec![f.id]).await;
    Ok(SaveOutcome::Saved(f))
}

/// A new file an AI agent writes (MCP `create_text_file`) in `parent`: a
/// numbered name when the name is taken (never a new version of a file
/// that is there), within the quota; its version is by `created_by`
/// (`mcp:<token>`).
pub(crate) async fn save_agent_file(
    services: &AppServices,
    session: &SessionState,
    parent: Option<i64>,
    name: &str,
    mime: String,
    data: Vec<u8>,
    created_by: String,
) -> Result<FileEntry, AppError> {
    let name = names::clean_name(name).map_err(|e| files_error(FilesError::BadName(e)))?;
    // A missing or trashed folder before anything is stored.
    run(services, session, move |c| fdb::live_folder(c, parent)).await?;
    let saved = Saved { parent, name, mime, source: "upload".into(), default_folder: None, tags_of: None, dedupe: false };
    save_copy_as(services, session, saved, data, created_by).await.map(SaveOutcome::entry)
}

/// My files (or the trash with `in:trash`) matching `q` (see
/// `crate::files::query`), `limit` (default 100) from `offset`: name matches
/// first, newest change first, then text matches, best first, each with a
/// snippet of the text. Without free text, newest change first.
/// `sort:` of a search (`query::ResultOrder`): ties by name, then id.
fn in_order(order: query::ResultOrder, a: &FileRow, b: &FileRow) -> std::cmp::Ordering {
    use query::ResultOrder as O;
    let name = || names::name_key(&a.name).cmp(&names::name_key(&b.name)).then(a.id.cmp(&b.id));
    match order {
        O::Name => name(),
        O::Newest => b.modified_at.cmp(&a.modified_at).then_with(name),
        O::Oldest => a.modified_at.cmp(&b.modified_at).then_with(name),
        O::Largest => b.size.cmp(&a.size).then_with(name),
        O::Smallest => a.size.cmp(&b.size).then_with(name),
        O::Type => {
            let kind = |f: &FileRow| if f.is_folder() { "" } else { kinds::kind_of(&f.name, &f.mime) };
            kind(a).cmp(kind(b)).then_with(name)
        }
    }
}

pub(crate) async fn search(services: &AppServices, session: &SessionState, q: &str, offset: Option<u32>, limit: Option<u32>) -> Result<FileItemsResponse, AppError> {
    let parsed = query::parse(q);
    let cipher = cipher(session);
    let (offset, limit) = (offset.unwrap_or(0) as usize, limit.unwrap_or(100).clamp(1, MAX_LIMIT) as usize);
    let hits = text_hits(services, &session.user_hash, &parsed).await;
    let p = parsed.clone();
    let (mut resp, text_matched) = run(services, session, move |c| {
        let parsed = p;
        let rows = fdb::all(c)?;
        let paths = paths(&rows);
        let mut tags = fdb::all_tags(c)?;
        let docs = crate::files::docs::all_docs(c).map_err(doc_db_error)?;
        let mut found: Vec<(Rank, FileRow)> = rows
            .into_iter()
            // In the trash, as its list: what was deleted, not what is inside
            // a deleted folder (that comes back with its folder).
            .filter(|f| if parsed.trash { f.trashed_by == Some(f.id) } else { f.trashed_at.is_none() })
            .filter(|f| {
                let path = paths.get(&f.id).map(|p| p.to_lowercase()).unwrap_or_default();
                let doc = docs.get(&f.id);
                parsed.matches_filters(&query::Candidate {
                    name: &f.name,
                    mime: &f.mime,
                    size: f.size.max(0) as u64,
                    // The document date where there is one, else when it last
                    // changed (as the Date sort, `fdb::Sort::Date`).
                    time: doc.and_then(|d| d.date).unwrap_or(f.modified_at),
                    added: f.created_at,
                    modified: f.modified_at,
                    folder: f.is_folder(),
                    path: &path,
                    tags: tags.get(&f.id).map(Vec::as_slice).unwrap_or_default(),
                    from: None,
                    doc,
                })
            })
            .filter_map(|f| rank(&parsed, &hits, &f).map(|r| (r, f)))
            .collect();
        match parsed.sort {
            Some(order) => found.sort_by(|(_, a), (_, b)| in_order(order, a, b)),
            None => found.sort_by(|(ra, a), (rb, b)| match (ra, rb) {
                (Rank::Name, Rank::Text(_)) => std::cmp::Ordering::Less,
                (Rank::Text(_), Rank::Name) => std::cmp::Ordering::Greater,
                (Rank::Text(x), Rank::Text(y)) if x != y => y.partial_cmp(x).unwrap_or(std::cmp::Ordering::Equal),
                _ => b.modified_at.cmp(&a.modified_at).then(b.id.cmp(&a.id)),
            }),
        }
        let total = found.len() as i64;
        let mut text_matched = HashSet::new();
        let page: Vec<(Rank, FileRow)> = found.into_iter().skip(offset).take(limit).collect();
        let mut summaries = crate::files::docs::store::summaries(c, &page.iter().map(|(_, f)| f.id).collect::<Vec<_>>()).map_err(doc_db_error)?;
        let items = page
            .into_iter()
            .map(|(r, f)| {
                if matches!(r, Rank::Text(_)) || hits.all.contains_key(&f.id) {
                    text_matched.insert(f.id);
                }
                let path = paths.get(&f.id).cloned();
                let t = tags.remove(&f.id).unwrap_or_default();
                let document = summaries.remove(&f.id);
                FileEntry { path, document, ..entry(f, t, &cipher) }
            })
            .collect::<Vec<_>>();
        let mut items = items;
        add_retention(c, &mut items)?;
        Ok((FileItemsResponse { items, total }, text_matched))
    })
    .await?;
    add_snippets(services, &session.user_hash, &parsed, &mut resp.items, &text_matched).await;
    Ok(resp)
}

/// A new folder in `parent` (`None`: at the top of My files).
pub(crate) async fn create_folder(services: &AppServices, session: &SessionState, parent: Option<i64>, name: &str) -> Result<FileEntry, AppError> {
    let cipher = cipher(session);
    let now = crate::files::now();
    let name = name.to_string();
    let f = run(services, session, move |c| {
        let f = fdb::create_folder(c, parent, &name, now)?;
        one(c, f, &cipher)
    })
    .await?;
    publish(services, session, vec![f.parent_id.unwrap_or(0)], vec![f.id]).await;
    Ok(f)
}

/// Rename and/or move `id`: `parent` absent (no move), `Some(None)` (to the
/// top) or a folder's id.
pub(crate) async fn rename_move(
    services: &AppServices,
    session: &SessionState,
    id: i64,
    name: Option<String>,
    parent: Option<Option<i64>>,
) -> Result<FileEntry, AppError> {
    let cipher = cipher(session);
    let now = crate::files::now();
    let (before, f) = run(services, session, move |c| {
        let before = fdb::get(c, id)?;
        let f = fdb::rename_move(c, id, name.as_deref(), parent, now)?;
        Ok((before, one(c, f, &cipher)?))
    })
    .await?;
    publish(services, session, vec![folder_of(&before), f.parent_id.unwrap_or(0)], vec![id]).await;
    Ok(f)
}

/// Put the tag `tag_id` on `id` or take it off.
pub(crate) async fn set_tag(services: &AppServices, session: &SessionState, id: i64, tag_id: String, on: bool) -> Result<FileEntry, AppError> {
    let cipher = cipher(session);
    let f = run(services, session, move |c| {
        fdb::set_tag(c, id, &tag_id, on)?;
        one(c, fdb::get(c, id)?, &cipher)
    })
    .await?;
    publish(services, session, vec![f.parent_id.unwrap_or(0)], vec![id]).await;
    Ok(f)
}
