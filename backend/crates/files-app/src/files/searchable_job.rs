//! *Make searchable* for files already in Files (`super::searchable` makes
//! the files read after its switch is on): on a file, a selection, a folder
//! (with its subfolders, if asked) or all files, whether the switch is on or
//! not, as a background job.
//!
//! - **What is offered** ([`checked`]): a picture the OCR reads, or a PDF of
//!   scanned pages without a text layer, never made searchable before, not
//!   over the OCR's size limit, and (when its text was read already) with
//!   enough text to be a document. Whether a PDF has a text layer is found
//!   by the worker's quick look (`Ocr::probe_searchable`, a few PDFs per
//!   check, a few seconds at most) and kept per content
//!   (`searchable::Look`); a PDF not looked at yet is `unknown`.
//! - **The job** is a row of `tag_jobs` (kind [`KIND`], apart from the tag
//!   and bulk jobs), its plan the files (fixed when it starts; a second
//!   *Make searchable* while one runs adds to it) and how far it got, so a
//!   restart resumes it ([`resume_pending`]: at start and when the client
//!   lists the jobs). One per user. Stop ends it after the files being
//!   made; it can be resumed. Each file ends in one of [`Counts`].
//! - **The same rules as the switch**: the quota, the size limits, the
//!   original pinned, a file made once (`searchable::Maker::store_pdf`).
//! - **The OCR's workers**: every file goes through the OCR's slots
//!   (`OCR_CONCURRENCY`, first come first served, so the Files search's
//!   reader gets its turn), and all jobs together make at most one file
//!   fewer than there are slots at a time (one when there is one), so
//!   reading new files' text is never shut out.
//! - **Read the text again** ([`read_again`]): on any scan or picture the
//!   OCR takes, made searchable or not, with text or not: the Files search
//!   reads its content again (`text::read_again`), ahead of the backfill;
//!   no job, the search's reader does it.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::Duration;

use dashmap::DashMap;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::searchable::{self, CREATED_BY, Look, Maker};
use super::store::Store;
use crate::db;
use crate::db::tag_jobs::{self as jobs, state};
use crate::ocr::{Ocr, OcrError};
use crate::search::engine::SearchEngine;

/// The `tag_jobs.kind` of a *Make searchable* job.
pub const KIND: &str = crate::db::tag_jobs::FILES_SEARCHABLE;
/// Files one job makes searchable at most.
pub const MAX_FILES: usize = 100_000;
/// Files one check asks about at most.
pub const MAX_CHECK: usize = 1000;
/// PDFs one check looks at (`probe_searchable`), at most, and for how long.
const PROBES_PER_CHECK: usize = 8;
const PROBE_BUDGET: Duration = Duration::from_secs(3);
/// Pause between two rounds of a job.
#[cfg(not(any(test, feature = "test-support")))]
const PAUSE: Duration = Duration::from_millis(250);
#[cfg(any(test, feature = "test-support"))]
const PAUSE: Duration = Duration::ZERO;
/// Wait after start before resuming jobs: the server comes up first.
#[cfg(not(any(test, feature = "test-support")))]
const START_DELAY: Duration = Duration::from_secs(45);

/// Whether *Make searchable* does something for a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "SearchableStatus"))]
pub enum Status {
    // A picture, or a PDF looked at and found to be a scan.
    Candidate,
    // A PDF not looked at yet.
    Unknown,
    // Made searchable before.
    Made,
    // A PDF with text of its own.
    HasText,
    // Signed, encrypted, damaged, too little text, too small a picture.
    NotReadable,
    TooLarge,
    // A folder, or a type the OCR does not read.
    NotAScan,
}

/// What the services a job needs: the maker of searchable PDFs, the OCR and
/// the Files search's index (the text read before, the language to read
/// first).
#[derive(Clone)]
pub struct Env {
    pub maker: Arc<Maker>,
    pub ocr: Arc<Ocr>,
    pub engine: Option<Arc<SearchEngine>>,
}

static ENGINE: OnceLock<Arc<SearchEngine>> = OnceLock::new();

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests: the environment (an OCR whose worker is a script).
    static TEST_ENV: std::cell::RefCell<Option<Env>> = const { std::cell::RefCell::new(None) };
}

/// Tests: use `env` on this thread (a current-thread runtime's tasks).
#[cfg(any(test, feature = "test-support"))]
pub fn set_test_env(env: Option<Env>) {
    TEST_ENV.with(|e| *e.borrow_mut() = env);
}

/// The services, when Files and the OCR are on.
pub fn env() -> Option<Env> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(e) = TEST_ENV.with(|e| e.borrow().clone()) {
        return Some(e);
    }
    Some(Env { maker: Arc::clone(searchable::global()?), ocr: crate::ocr::global()?, engine: ENGINE.get().cloned() })
}

/// Set up (after `searchable::init`), and resume the jobs a restart cut
/// short, a little after start.
pub fn init(engine: Arc<SearchEngine>) {
    let _ = ENGINE.set(engine);
    #[cfg(not(any(test, feature = "test-support")))]
    tokio::spawn(async {
        tokio::time::sleep(START_DELAY).await;
        let Some(env) = env() else { return };
        let config = Arc::clone(&env.maker.config);
        for user in super::users_with_files(&config.data_dir, config.files_dir()) {
            resume_pending(&env, &user).await;
        }
    });
}

// ---------------------------------------------------------------------------
// What is offered
// ---------------------------------------------------------------------------

/// A file as the checks need it.
#[derive(Debug, Clone)]
struct Item {
    id: i64,
    name: String,
    mime: String,
    is_file: bool,
    trashed: bool,
    /// The current version's bytes.
    sha: Option<String>,
    size: i64,
    /// Made searchable before (any version).
    made: bool,
    look: Option<Look>,
}

impl Item {
    /// The type the readers take it for.
    fn content_type(&self) -> String {
        crate::search::mime::effective_type(&self.mime, Some(&self.name))
    }
}

fn item(c: &Connection, id: i64) -> rusqlite::Result<Option<Item>> {
    let it = c
        .query_row(
            "SELECT f.id, f.name, f.mime, f.kind = 'file', f.trashed_at IS NOT NULL, v.sha256, f.size,
                    EXISTS (SELECT 1 FROM file_versions s WHERE s.file_id = f.id AND s.created_by = ?2)
             FROM files f LEFT JOIN file_versions v ON v.id = f.current_version_id WHERE f.id = ?1",
            params![id, CREATED_BY],
            |r| {
                Ok(Item {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    mime: r.get(2)?,
                    is_file: r.get(3)?,
                    trashed: r.get(4)?,
                    sha: r.get(5)?,
                    size: r.get(6)?,
                    made: r.get(7)?,
                    look: None,
                })
            },
        )
        .optional()?;
    let Some(mut it) = it else { return Ok(None) };
    if let Some(sha) = &it.sha {
        it.look = searchable::look(c, sha)?;
    }
    Ok(Some(it))
}

/// What *Make searchable* would do for `it`: `text` is what the Files search
/// read from it (when it did).
fn status_of(it: &Item, ocr: &Ocr, max_upload: u64, text: Option<&str>) -> Status {
    if !it.is_file || it.trashed || it.sha.is_none() {
        return Status::NotAScan;
    }
    if it.made {
        return Status::Made;
    }
    let ct = it.content_type();
    let Some(kind) = crate::ocr::kind_of(&ct) else { return Status::NotAScan };
    let size = it.size.max(0) as u64;
    if size > ocr.max_bytes || size > max_upload {
        return Status::TooLarge;
    }
    if !ocr.allows(&ct, size) {
        // A small picture (a logo, a signature).
        return Status::NotReadable;
    }
    match it.look {
        Some(Look::Text) => return Status::HasText,
        Some(Look::NotReadable) => return Status::NotReadable,
        Some(Look::TooLarge) => return Status::TooLarge,
        Some(Look::Scan) | None => {}
    }
    // Read before, with too little text: a photo, not a document (as the switch).
    if text.is_some_and(|t| !t.trim().is_empty() && crate::ocr::order::letters(t) < searchable::MIN_LETTERS) {
        return Status::NotReadable;
    }
    if kind == crate::ocr::worker::Kind::Pdf && it.look != Some(Look::Scan) { Status::Unknown } else { Status::Candidate }
}

/// The text the Files search read from each file of `files` (id, the bytes
/// it has now), where it did.
async fn indexed_texts(env: &Env, user: &str, files: Vec<(i64, String)>) -> HashMap<i64, String> {
    let Some(engine) = env.engine.clone() else { return HashMap::new() };
    if files.is_empty() || !engine.has_files_index(user) {
        return HashMap::new();
    }
    let user = user.to_string();
    tokio::task::spawn_blocking(move || {
        let Ok(ix) = engine.open_files_index(&user) else { return HashMap::new() };
        files
            .into_iter()
            .filter_map(|(id, sha)| {
                let doc = ix.get(id)?;
                (doc.sha == sha && !doc.text.is_empty()).then_some((id, doc.text))
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// The text the Files search read from file `id` when it had bytes `sha`.
async fn indexed_text(env: &Env, user: &str, id: i64, sha: &str) -> Option<String> {
    indexed_texts(env, user, vec![(id, sha.to_string())]).await.remove(&id)
}

async fn db_call<T: Send + 'static>(env: &Env, user: &str, f: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    db::pool::with_user_db(&env.maker.pools, user, f).await
}

/// Whether *Read the text again* runs the OCR on the file: a scan or a
/// picture the OCR takes (any status but "not a scan").
fn rereadable(it: &Item, ocr: &Ocr) -> bool {
    if !it.is_file || it.trashed || it.sha.is_none() {
        return false;
    }
    let ct = it.content_type();
    crate::ocr::kind_of(&ct).is_some() && ocr.allows(&ct, it.size.max(0) as u64)
}

/// *Read the text again* on the user's files `ids` (at most
/// [`MAX_CHECK`]): the Files search reads their contents again, the OCR
/// too, whether they had text or not; what was looked at for *Make
/// searchable* is forgotten, and with the setting on a scan read again
/// becomes a searchable PDF as a new one would. Returns how many files
/// were queued (copies of a content included).
pub async fn read_again(env: &Env, user: &str, ids: Vec<i64>) -> Result<usize, String> {
    let Some(engine) = env.engine.clone() else { return Ok(0) };
    let ids: Vec<i64> = ids.into_iter().take(MAX_CHECK).collect();
    let ocr = env.ocr.clone();
    let shas = db_call(env, user, move |c| {
        let mut shas = Vec::new();
        for id in ids {
            let Some(it) = item(c, id).map_err(|e| e.to_string())? else { continue };
            if !rereadable(&it, &ocr) {
                continue;
            }
            let sha = it.sha.expect("rereadable");
            searchable::forget_look(c, &sha).map_err(|e| e.to_string())?;
            if !shas.contains(&sha) {
                shas.push(sha);
            }
        }
        Ok(shas)
    })
    .await?;
    super::text::read_again(&engine, user, shas).await
}

/// [`checked`]'s status of each file (tests).
#[cfg(any(test, feature = "test-support"))]
pub async fn check(env: &Env, user: &str, ids: Vec<i64>) -> Result<HashMap<i64, Status>, String> {
    Ok(checked(env, user, ids).await?.status)
}

/// What [`checked`] found: the status of each file, and the files *Read
/// the text again* runs the OCR on.
pub struct Checked {
    pub status: HashMap<i64, Status>,
    pub rereadable: Vec<i64>,
}

/// The status of each of the user's files `ids` (at most [`MAX_CHECK`]),
/// unknown ones left out, and which of them can be read again. A few PDFs
/// not looked at yet are looked at now (what is found is kept); the rest
/// stay `unknown`, to ask again.
pub async fn checked(env: &Env, user: &str, ids: Vec<i64>) -> Result<Checked, String> {
    let ids: Vec<i64> = ids.into_iter().take(MAX_CHECK).collect();
    let items = db_call(env, user, move |c| {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(it) = item(c, id).map_err(|e| e.to_string())? {
                out.push(it);
            }
        }
        Ok(out)
    })
    .await?;
    let max_upload = env.maker.limits(user).await?.max;
    let store = Store::of(&env.maker.config, user);
    let started = std::time::Instant::now();
    let mut looked = 0usize;
    let read: Vec<(i64, String)> = items
        .iter()
        .filter(|it| it.is_file && crate::ocr::kind_of(&it.content_type()).is_some())
        .filter_map(|it| Some((it.id, it.sha.clone()?)))
        .collect();
    let mut texts = indexed_texts(env, user, read).await;
    let mut out = HashMap::with_capacity(items.len());
    let rereadable = items.iter().filter(|it| rereadable(it, &env.ocr)).map(|it| it.id).collect();
    for it in items {
        let text = texts.remove(&it.id);
        let mut status = status_of(&it, &env.ocr, max_upload, text.as_deref());
        if status == Status::Unknown
            && looked < PROBES_PER_CHECK
            && started.elapsed() < PROBE_BUDGET
            && let (Some(store), Some(sha)) = (&store, &it.sha)
        {
            looked += 1;
            if let Some(found) = probe(env, user, store, sha, &it.content_type(), started + PROBE_BUDGET).await {
                let mut seen = it.clone();
                seen.look = Some(found);
                status = status_of(&seen, &env.ocr, max_upload, text.as_deref());
            }
        }
        out.insert(it.id, status);
    }
    Ok(Checked { status: out, rereadable })
}

/// One quick look at a time, server-wide.
#[cfg(not(any(test, feature = "test-support")))]
fn probing() -> Arc<tokio::sync::Mutex<()>> {
    static PROBING: LazyLock<Arc<tokio::sync::Mutex<()>>> = LazyLock::new(Arc::default);
    Arc::clone(&PROBING)
}

/// Tests: one look at a time on each test's thread (tests running at once
/// do not wait on each other).
#[cfg(any(test, feature = "test-support"))]
fn probing() -> Arc<tokio::sync::Mutex<()>> {
    thread_local! {
        static PROBING: Arc<tokio::sync::Mutex<()>> = Arc::default();
    }
    PROBING.with(Arc::clone)
}

/// Look at the content `sha` (`probe_searchable`) and keep what was found
/// (a look that ran out of time or crashed: not readable); `None` when the
/// worker could not be started, or another look (another user's check)
/// held it past `until` (it is tried again on the next check).
async fn probe(env: &Env, user: &str, store: &Store, sha: &str, content_type: &str, until: std::time::Instant) -> Option<Look> {
    // Never queued behind looks without end: a check keeps to its budget.
    let _one = tokio::time::timeout_at(until.into(), probing().lock_owned()).await.ok()?;
    let data = tokio::fs::read(store.blob_path(sha)).await.ok()?;
    let found = match env.ocr.probe_searchable(&data, content_type).await {
        Ok(Ok(())) => Look::Scan,
        Ok(Err(why)) => Look::of_skip(&why),
        Err(OcrError::Unreadable(_)) => Look::NotReadable,
        // The worker could not be started: nothing known of the file.
        Err(e) if e.not_started() => {
            tracing::debug!(error = %e, "Files: could not look at a PDF");
            return None;
        }
        // Out of time, or it crashed (a quick look reads no page): a PDF
        // that would take the OCR as long. Kept, so it is not looked at on
        // every check; *Read the text again* forgets it.
        Err(e) => {
            tracing::debug!(error = %e, "Files: the quick look at a PDF failed; not offered");
            Look::NotReadable
        }
    };
    env.maker.remember(user, sha, found).await;
    Some(found)
}

// ---------------------------------------------------------------------------
// The job
// ---------------------------------------------------------------------------

/// What a job was started on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "SearchableScope"))]
pub enum Scope {
    /// Files picked (one, or a selection; folders in it with what is in them).
    Files { ids: Vec<i64> },
    /// A folder (`null`: the top of My files), with its subfolders or not.
    Folder { id: Option<i64>, subfolders: bool },
    /// Every file (offered when the switch is turned on).
    All,
}

/// How the files of a job ended.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "SearchableCounts"))]
pub struct Counts {
    /// Given a searchable PDF as their new version.
    pub made: u32,
    /// Searchable already: made before, or a PDF with text of its own.
    pub already_text: u32,
    /// Not a scan the OCR reads (another type, signed, encrypted, damaged,
    /// no text found).
    pub not_readable: u32,
    /// The PDF did not fit the quota: the original stays.
    pub quota_full: u32,
    /// Over the OCR's size or page limit.
    pub too_large: u32,
    /// Failed (out of time, the worker failed): can be tried again.
    pub failed: u32,
}

/// How one file ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Made,
    AlreadyText,
    NotReadable,
    QuotaFull,
    TooLarge,
    Failed,
}

impl Counts {
    fn add(&mut self, e: Ended) {
        let n = match e {
            Ended::Made => &mut self.made,
            Ended::AlreadyText => &mut self.already_text,
            Ended::NotReadable => &mut self.not_readable,
            Ended::QuotaFull => &mut self.quota_full,
            Ended::TooLarge => &mut self.too_large,
            Ended::Failed => &mut self.failed,
        };
        *n += 1;
    }

    fn merge(&mut self, o: &Counts) {
        self.made += o.made;
        self.already_text += o.already_text;
        self.not_readable += o.not_readable;
        self.quota_full += o.quota_full;
        self.too_large += o.too_large;
        self.failed += o.failed;
    }
}

/// A job's plan, kept as JSON in `tag_jobs.plan`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Plan {
    pub scope: Scope,
    /// The files, in order.
    pub files: Vec<i64>,
    /// Files done (the first `next` of `files`).
    #[serde(default)]
    pub next: usize,
    #[serde(default)]
    pub counts: Counts,
    /// The files that failed (`counts.failed`), to try again on *Resume*.
    #[serde(default)]
    pub failed: Vec<i64>,
}

impl Plan {
    /// Put the files that failed back in line, after those done (the
    /// summary no longer counts them as failed). Returns how many.
    pub fn retry_failed(&mut self) -> usize {
        let failed: std::collections::HashSet<i64> = self.failed.iter().copied().collect();
        if failed.is_empty() {
            return 0;
        }
        let next = self.next.min(self.files.len());
        let mut files: Vec<i64> = self.files[..next].iter().copied().filter(|f| !failed.contains(f)).collect();
        self.next = files.len();
        let again: Vec<i64> = self.files[..next].iter().copied().filter(|f| failed.contains(f)).collect();
        let n = again.len();
        files.extend(again);
        files.extend(self.files[next..].iter().copied().filter(|f| !failed.contains(f)));
        self.files = files;
        self.counts.failed = self.counts.failed.saturating_sub(n as u32);
        self.failed.clear();
        n
    }
}

/// A job as the client sees it.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "SearchableJob"))]
pub struct JobView {
    pub id: String,
    /// `running` | `done` | `failed` | `cancelled`
    pub state: String,
    pub scope: Scope,
    /// The file or folder it was started on (empty: several, or all).
    pub title: String,
    /// Files to look at, and looked at so far.
    pub total: u32,
    pub done: u32,
    pub counts: Counts,
    /// The file last done.
    pub current: Option<String>,
    /// Why it stopped (`failed`); it can be resumed.
    pub error: Option<String>,
    pub cancel_requested: bool,
    pub created_at: String,
    pub finished_at: Option<String>,
}

pub fn view(row: &jobs::JobRow) -> Option<JobView> {
    let plan: Plan = serde_json::from_str(&row.plan).ok()?;
    let j = &row.job;
    Some(JobView {
        id: j.id.clone(),
        state: j.state.clone(),
        scope: plan.scope,
        title: j.title.clone(),
        total: plan.files.len() as u32,
        done: plan.next.min(plan.files.len()) as u32,
        counts: plan.counts,
        current: j.current.clone().filter(|c| !c.is_empty()),
        error: j.error.clone(),
        cancel_requested: j.cancel_requested,
        created_at: j.created_at.clone(),
        finished_at: j.finished_at.clone(),
    })
}

/// The user's jobs, newest first (at most 50; those that ended over a week
/// ago left out).
pub fn views(c: &Connection) -> Result<Vec<JobView>, String> {
    let week_ago = (chrono::Utc::now() - chrono::Duration::days(7)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    Ok(jobs::list_of_kind(c, KIND)?
        .iter()
        .filter(|r| r.job.finished_at.as_deref().is_none_or(|at| at > week_ago.as_str()))
        .filter_map(view)
        .collect())
}

pub fn job(c: &Connection, id: &str) -> Result<Option<JobView>, String> {
    Ok(jobs::get_job(c, id)?.filter(|r| r.job.kind == KIND).as_ref().and_then(view))
}

/// The live files of `scope`, in a stable order (at most [`MAX_FILES`]): a
/// folder's (a folder picked too) or all of them only of the types the OCR
/// reads; files picked whatever they are.
pub fn files_of(c: &Connection, scope: &Scope) -> rusqlite::Result<Vec<i64>> {
    let mut out: Vec<i64> = Vec::new();
    let subtree = |root: Option<i64>, deep: bool, out: &mut Vec<i64>| -> rusqlite::Result<()> {
        let sql = if deep {
            "WITH RECURSIVE sub(id) AS (SELECT ?1 UNION ALL SELECT f.id FROM files f JOIN sub ON f.parent_id IS sub.id
                 WHERE f.kind = 'folder' AND f.trashed_at IS NULL)
             SELECT f.id FROM files f WHERE f.kind = 'file' AND f.trashed_at IS NULL AND f.parent_id IS NOT NULL AND f.parent_id IN (SELECT id FROM sub)
             UNION SELECT f.id FROM files f WHERE ?1 IS NULL AND f.parent_id IS NULL AND f.kind = 'file' AND f.trashed_at IS NULL ORDER BY 1"
        } else {
            "SELECT id FROM files WHERE parent_id IS ?1 AND kind = 'file' AND trashed_at IS NULL ORDER BY id"
        };
        let mut st = c.prepare(sql)?;
        for id in st.query_map([root], |r| r.get::<_, i64>(0))? {
            out.push(id?);
        }
        Ok(())
    };
    match scope {
        Scope::All => {
            let mut st = c.prepare("SELECT id FROM files WHERE kind = 'file' AND trashed_at IS NULL ORDER BY id")?;
            out = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        }
        Scope::Folder { id, subfolders } => subtree(*id, *subfolders, &mut out)?,
        Scope::Files { ids } => {
            for id in ids {
                let kind: Option<(String, bool)> =
                    c.query_row("SELECT kind, trashed_at IS NOT NULL FROM files WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                match kind {
                    // A folder picked: its scans, as *Make searchable* on the folder.
                    Some((k, false)) if k == "folder" => {
                        let mut inside = Vec::new();
                        subtree(Some(*id), true, &mut inside)?;
                        out.extend(ocr_types(c, inside)?);
                    }
                    // Files as picked, whatever they are: the job says what became of them.
                    Some((_, false)) => out.push(*id),
                    _ => {}
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|id| seen.insert(*id));
    if !matches!(scope, Scope::Files { .. }) {
        out = ocr_types(c, out)?;
    }
    out.truncate(MAX_FILES);
    Ok(out)
}

/// The files of `ids` of types the OCR reads (a folder of documents does
/// not end as so many "not readable").
fn ocr_types(c: &Connection, ids: Vec<i64>) -> rusqlite::Result<Vec<i64>> {
    let mut st = c.prepare("SELECT name, mime FROM files WHERE id = ?1")?;
    let mut keep = Vec::with_capacity(ids.len());
    for id in ids {
        let (name, mime): (String, String) = st.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if crate::ocr::kind_of(&crate::search::mime::effective_type(&mime, Some(&name))).is_some() {
            keep.push(id);
        }
    }
    Ok(keep)
}

/// Start a job on `files` (`title`: what it was started on), or, while one
/// runs, add them to it. Returns its id.
pub fn start(c: &Connection, scope: Scope, title: &str, files: Vec<i64>) -> Result<String, String> {
    let tx = db::write_tx(c).map_err(|e| e.to_string())?;
    let id = match jobs::running_of_kind(&tx, KIND)? {
        Some(id) => {
            let row = jobs::get_job(&tx, &id)?.ok_or("The job is gone")?;
            let mut plan: Plan = serde_json::from_str(&row.plan).map_err(|e| format!("Unreadable job plan: {e}"))?;
            let known: std::collections::HashSet<i64> = plan.files.iter().copied().collect();
            let room = MAX_FILES.saturating_sub(plan.files.len());
            plan.files.extend(files.into_iter().filter(|f| !known.contains(f)).take(room));
            // Several things asked for: the title names none of them.
            if plan.scope != scope && !row.job.title.is_empty() {
                tx.execute("UPDATE tag_jobs SET title = '' WHERE id = ?1", [&id]).map_err(|e| e.to_string())?;
            }
            jobs::save_plan(&tx, &id, &serde_json::to_string(&plan).map_err(|e| e.to_string())?)?;
            // Asked to stop, and now given more: it goes on.
            go_on(&tx, &id)?;
            id
        }
        None => {
            let id = uuid::Uuid::new_v4().to_string();
            let total = files.len() as u32;
            let plan = Plan { scope, files, next: 0, counts: Counts::default(), failed: Vec::new() };
            jobs::insert_job(&tx, &id, KIND, title, &serde_json::to_string(&plan).map_err(|e| e.to_string())?, total)?;
            // What looks found of contents no longer here goes.
            searchable::forget_gone_looks(&tx).map_err(|e| e.to_string())?;
            id
        }
    };
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

/// Ready a job that has ended to go on (*Resume*): its failed files back in
/// line. False when there is nothing to do (done, none failed). The caller
/// sets it running.
pub fn ready_to_resume(c: &Connection, id: &str) -> Result<bool, String> {
    let Some(row) = jobs::get_job(c, id)? else { return Ok(false) };
    let mut plan: Plan = serde_json::from_str(&row.plan).map_err(|e| format!("Unreadable job plan: {e}"))?;
    let again = plan.retry_failed();
    if again > 0 {
        jobs::save_plan(c, id, &serde_json::to_string(&plan).map_err(|e| e.to_string())?)?;
    }
    Ok(row.job.state != state::DONE || again > 0)
}

/// A running job asked to stop goes on after all (*Resume*, or files
/// added, before it stopped).
pub fn go_on(c: &Connection, id: &str) -> Result<(), String> {
    c.execute("UPDATE tag_jobs SET cancel_requested = 0 WHERE id = ?1 AND state = 'running'", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Record a round: files `from..from + n` done, ending as `counts` say
/// (`failed`: those that failed). Nothing when the plan moved on meanwhile
/// (a round run twice).
fn save_round(c: &Connection, id: &str, from: usize, n: usize, counts: &Counts, current: Option<&str>, failed: &[i64]) -> Result<(), String> {
    let tx = db::write_tx(c).map_err(|e| e.to_string())?;
    let Some(row) = jobs::get_job(&tx, id)? else { return Ok(()) };
    let mut plan: Plan = serde_json::from_str(&row.plan).map_err(|e| format!("Unreadable job plan: {e}"))?;
    if plan.next != from {
        return Ok(());
    }
    plan.next = from + n;
    plan.counts.merge(counts);
    for f in failed {
        if !plan.failed.contains(f) {
            plan.failed.push(*f);
        }
    }
    jobs::save_plan(&tx, id, &serde_json::to_string(&plan).map_err(|e| e.to_string())?)?;
    jobs::add_progress(&tx, id, n as u32, 0, current, &[])?;
    tx.execute("UPDATE tag_jobs SET total = ?1 WHERE id = ?2", params![plan.files.len() as u32, id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Users with a job running in this process → its id.
static RUNNING: LazyLock<DashMap<String, String>> = LazyLock::new(DashMap::new);

struct Running(String);

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.remove(&self.0);
    }
}

/// Run the job in the background. False when one runs for the user already.
pub fn spawn(env: Env, user: &str, job_id: &str) -> bool {
    use dashmap::mapref::entry::Entry;
    match RUNNING.entry(user.to_string()) {
        Entry::Occupied(_) => return false,
        Entry::Vacant(e) => {
            e.insert(job_id.to_string());
        }
    }
    let (user, job) = (user.to_string(), job_id.to_string());
    tokio::spawn(async move {
        {
            let _guard = Running(user.clone());
            run(&env, &user, &job).await;
        }
        // Resumed, or files added, while this run was ending: go on.
        resume_pending(&env, &user).await;
    });
    true
}

/// Start the user's job a restart left `running`, unless one runs here.
pub async fn resume_pending(env: &Env, user: &str) {
    if RUNNING.contains_key(user) {
        return;
    }
    match db_call(env, user, |c| Ok(jobs::running_of_kind(c, KIND)?)).await {
        Ok(Some(id)) => {
            tracing::info!(job = %id, "Files: resuming Make searchable");
            spawn(env.clone(), user, &id);
        }
        Ok(None) => {}
        Err(e) => tracing::debug!(error = %e, "Files: could not look for Make searchable jobs to resume"),
    }
}

/// Run a job to its end and record how it ended.
pub async fn run(env: &Env, user: &str, job_id: &str) {
    let result = run_plan(env, user, job_id).await;
    let (new_state, error) = match result {
        Ok(true) => (state::DONE, None),
        Ok(false) => (state::CANCELLED, None),
        Err(e) => {
            tracing::warn!(job = %job_id, error = %e, "Files: Make searchable stopped");
            (state::FAILED, Some(e))
        }
    };
    let id = job_id.to_string();
    // One write (`BEGIN IMMEDIATE`), as *Resume* and *Make searchable* are:
    // a resume or files added either land before this reads the job (it
    // goes on) or after it has ended (they start it again), never between.
    let _ = db_call(env, user, move |c| {
        db::write_atomic(c, |c| {
            let row = jobs::get_job(c, &id)?;
            #[cfg(any(test, feature = "test-support"))]
            hold_end(&id);
            match row {
                Some(j) if j.job.state == state::RUNNING => {
                    // Files added after the last round was read: not done (it goes on).
                    let more = serde_json::from_str::<Plan>(&j.plan).is_ok_and(|p| p.next < p.files.len());
                    if new_state == state::DONE && more {
                        return Ok(());
                    }
                    // Stopped, then resumed (or given files) before it ended: it goes on.
                    if new_state == state::CANCELLED && !j.job.cancel_requested {
                        return Ok(());
                    }
                    jobs::set_state(c, &id, new_state, error.as_deref()).map_err(String::from)
                }
                _ => Ok(()),
            }
        })
    })
    .await;
}

/// Tests: jobs whose run, once it has read how the job stands at its end,
/// waits this long before deciding (taken out when it gets there).
#[cfg(any(test, feature = "test-support"))]
pub static HOLD_END: LazyLock<DashMap<String, Duration>> = LazyLock::new(DashMap::new);

#[cfg(any(test, feature = "test-support"))]
fn hold_end(id: &str) {
    if let Some((_, wait)) = HOLD_END.remove(id) {
        std::thread::sleep(wait);
    }
}

/// Files made at the same time, by all jobs together.
fn job_slots(env: &Env) -> &'static tokio::sync::Semaphore {
    static SLOTS: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    SLOTS.get_or_init(|| tokio::sync::Semaphore::new(parallel(env)))
}

/// One file fewer than the OCR's slots, at least one.
fn parallel(env: &Env) -> usize {
    env.ocr.concurrency.saturating_sub(1).max(1)
}

/// Rounds until the plan is done (`true`) or stopped (`false`).
async fn run_plan(env: &Env, user: &str, job_id: &str) -> Result<bool, String> {
    if super::check_placement(&env.maker.config, &env.maker.pools, user).await.is_err() {
        return Err("Files are not where FILES_DIR says (see the server's log)".into());
    }
    let store = Store::of(&env.maker.config, user).ok_or("No files for this user")?;
    loop {
        let id = job_id.to_string();
        let row = db_call(env, user, move |c| jobs::get_job(c, &id).map_err(String::from)).await?.ok_or("The job is gone")?;
        if row.job.cancel_requested || row.job.state != state::RUNNING {
            return Ok(false);
        }
        let plan: Plan = serde_json::from_str(&row.plan).map_err(|e| format!("Unreadable job plan: {e}"))?;
        if plan.next >= plan.files.len() {
            return Ok(true);
        }
        let round: Vec<i64> = plan.files[plan.next..].iter().copied().take(parallel(env)).collect();
        let ended = futures::future::join_all(round.iter().map(|&f| make_one(env, user, &store, f))).await;
        let mut counts = Counts::default();
        for (e, _) in &ended {
            counts.add(*e);
        }
        let current = ended.iter().rev().find_map(|(_, name)| name.clone());
        let failed: Vec<i64> = round.iter().zip(&ended).filter(|(_, (e, _))| *e == Ended::Failed).map(|(f, _)| *f).collect();
        let (id, from, n) = (job_id.to_string(), plan.next, round.len());
        db_call(env, user, move |c| save_round(c, &id, from, n, &counts, current.as_deref(), &failed)).await?;
        tokio::time::sleep(PAUSE).await;
    }
}

/// Make file `id` searchable, if it is one to make. Returns how it ended
/// and its name.
pub async fn make_one(env: &Env, user: &str, store: &Store, id: i64) -> (Ended, Option<String>) {
    let it = match db_call(env, user, move |c| item(c, id).map_err(|e| e.to_string())).await {
        Ok(Some(it)) => it,
        // Gone since the job started.
        Ok(None) => return (Ended::NotReadable, None),
        Err(e) => {
            tracing::info!(error = %e, "Files: Make searchable could not read a file's row");
            return (Ended::Failed, None);
        }
    };
    let name = Some(it.name.clone());
    let limits = match env.maker.limits(user).await {
        Ok(l) => l,
        Err(e) => {
            tracing::info!(error = %e, "Files: Make searchable could not read the quota");
            return (Ended::Failed, name);
        }
    };
    let sha = it.sha.clone().unwrap_or_default();
    let text = if it.is_file && !sha.is_empty() { indexed_text(env, user, it.id, &sha).await } else { None };
    match status_of(&it, &env.ocr, limits.max, text.as_deref()) {
        Status::Candidate | Status::Unknown => {}
        Status::Made | Status::HasText => return (Ended::AlreadyText, name),
        Status::NotReadable | Status::NotAScan => return (Ended::NotReadable, name),
        Status::TooLarge => return (Ended::TooLarge, name),
    }
    let data = match tokio::fs::read(store.blob_path(&sha)).await {
        Ok(d) => d,
        Err(e) => {
            tracing::info!(error = %e, "Files: Make searchable could not open a file");
            return (Ended::Failed, name);
        }
    };
    let ct = it.content_type();
    let made = {
        let _slot = job_slots(env).acquire().await;
        env.ocr.make_searchable(&data, &ct, searchable::max_pdf(data.len(), limits.max), None, text.as_deref()).await
    };
    let ended = match made {
        Ok(Ok(pdf)) => match env.maker.store_pdf(user, store, &sha, pdf, limits, Some(id)).await {
            searchable::Outcome::Made(_) => Ended::Made,
            searchable::Outcome::QuotaFull => Ended::QuotaFull,
            searchable::Outcome::Skipped(why) | searchable::Outcome::Failed(why) => {
                tracing::info!(why = %why, "Files: Make searchable could not keep the PDF");
                Ended::Failed
            }
        },
        Ok(Err(why)) => {
            let found = Look::of_skip(&why);
            env.maker.remember(user, &sha, found).await;
            match found {
                Look::Text => Ended::AlreadyText,
                Look::TooLarge => Ended::TooLarge,
                Look::NotReadable | Look::Scan => Ended::NotReadable,
            }
        }
        Err(OcrError::Unreadable(_)) => {
            env.maker.remember(user, &sha, Look::NotReadable).await;
            Ended::NotReadable
        }
        Err(e) => {
            tracing::info!(error = %e, "Files: Make searchable failed for a file; it can be tried again");
            Ended::Failed
        }
    };
    (ended, name)
}

#[cfg(test)]
#[path = "searchable_job_tests.rs"]
mod tests;
