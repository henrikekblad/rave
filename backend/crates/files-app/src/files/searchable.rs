//! *Make scans searchable* (Settings → Files, off by default): when the
//! Files search has read the text of a scan or a photo of a document (an
//! image, or a PDF of scanned pages without a text layer) with the built-in
//! OCR, the file gets a new version: a PDF that shows the pages as they
//! were with the text on top, invisible (`crate::ocr::searchable`), so it
//! can be searched and copied from in any PDF reader, and the bookkeeper
//! downloads one PDF.
//!
//! - **The original stays** as the version before, pinned (kept whatever
//!   its age, as a pinned version is). A picture becomes a PDF:
//!   `receipt.jpg` is renamed `receipt.pdf` (`receipt (2).pdf` when that
//!   name is taken); its earlier name is the new version's note. Making
//!   that version current again (restore) brings the old type and
//!   extension back with it ([`name_for_version`]); so does downloading it.
//! - **Once per file**: the version is marked `created_by`
//!   [`CREATED_BY`]; a file with such a version is never made searchable
//!   again (a restored original stays as the user chose), and the PDF has
//!   text, so the OCR has nothing more to make of it anyway. A failure
//!   (busy, out of time, no text, a signed or encrypted PDF, a PDF with
//!   text) leaves the file as it is; it is not tried again.
//! - **What is made**: the files whose text is read after the switch is on
//!   (new files and new versions); files read before are not converted.
//!   Only text of [`MIN_LETTERS`] letters or more counts as a document (a
//!   holiday photo with a sign in it stays a photo).
//! - **Quota**: the PDF counts against the quota like any version; when it
//!   does not fit, nothing is made and the original stays.
//! - **Existing files** (read before the switch was on, or any time):
//!   *Make searchable* on a file, a selection or a folder runs the same
//!   steps as a background job (`super::searchable_job`), switch or not.
//! - **What a look found** ([`Look`]): when the worker says a content is
//!   not one to make (a PDF with text, signed or encrypted, no text found),
//!   or its quick look (`--probe`) says it is a scan, that is kept per
//!   content, so *Make searchable* is offered only where it does something.
//! - No table or column of its own (no migration): the switch and the looks
//!   are `user_meta` keys, the marks are the versions' `created_by` and
//!   `note`.

use std::sync::{Arc, OnceLock};

use super::db::FilesError;
use super::ingest::{Ingest, IngestError};
use super::store::{StageError, Store};
use crate::config::AppConfig;
use crate::db;
use crate::realtime::events::{EventBus, MailEvent};

// The switch, the looks and the versions' marks (rows only) are in the
// rave-files crate (`rave_files::searchable`); making the PDF is here.
pub use rave_files::searchable::*;

/// Letters the OCR must have read for a picture to count as a document.
pub const MIN_LETTERS: usize = crate::ocr::order::MIN_RESULT_LETTERS;

/// A user's room for a searchable PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The Files quota in bytes (`None`: none).
    pub quota: Option<u64>,
    /// The largest file (`FILES_MAX_UPLOAD_MB`).
    pub max: u64,
}

/// The largest searchable PDF made of an original of `len` bytes: never
/// much larger than it (a picture's own JPEG goes in as it is; a fax TIFF
/// grows some as 1-bit Flate), and no larger than a file may be (`max`).
pub fn max_pdf(len: usize, max: u64) -> usize {
    len.saturating_mul(3).saturating_add(2 << 20).min(usize::try_from(max).unwrap_or(usize::MAX))
}

/// How long a searchable PDF waits for one of the user's upload slots
/// (`store::MAX_UPLOADS`), and how often it asks.
#[cfg(not(any(test, feature = "test-support")))]
const SLOT_WAIT: std::time::Duration = std::time::Duration::from_secs(60);
#[cfg(any(test, feature = "test-support"))]
const SLOT_WAIT: std::time::Duration = std::time::Duration::from_secs(1);
const SLOT_POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// What one try did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Files given the PDF as their new version.
    Made(usize),
    /// Not for this file (the switch off, not a picture or PDF, too little
    /// text, no file to give it, nothing to make).
    Skipped(String),
    /// The PDF did not fit the quota: the original stays.
    QuotaFull,
    Failed(String),
}

/// Makes searchable PDFs for the Files search's reader: the services a
/// version needs.
pub struct Maker {
    pub config: Arc<AppConfig>,
    pub pools: Arc<db::pool::DbPoolManager>,
    pub server_db: Arc<db::server::ServerDb>,
    pub events: Arc<EventBus>,
}

static GLOBAL: OnceLock<Arc<Maker>> = OnceLock::new();

/// Set up the maker (with Files on).
pub fn init(maker: Maker) {
    if maker.config.files_enabled {
        let _ = GLOBAL.set(Arc::new(maker));
    }
}

pub fn global() -> Option<&'static Arc<Maker>> {
    GLOBAL.get()
}

/// A file the text reader has just read.
pub struct Read<'a> {
    pub user: &'a str,
    /// Its bytes' SHA-256.
    pub sha: &'a str,
    pub content_type: &'a str,
    pub data: &'a [u8],
    /// The text read from it.
    pub text: &'a str,
}

impl Maker {
    /// The text of `data` (the bytes `sha` of the user's files, of type
    /// `content_type`) was read as `text`: make the searchable PDF, when the
    /// user wants it and the file is a scan or photo of a document.
    pub async fn after_read(&self, store: &Store, read: Read<'_>, ocr: &crate::ocr::Ocr) -> Outcome {
        let Read { user, sha, content_type, data, text } = read;
        if crate::ocr::kind_of(content_type).is_none() {
            return Outcome::Skipped("not a picture or PDF".into());
        }
        if crate::ocr::order::letters(text) < MIN_LETTERS {
            return Outcome::Skipped("too little text".into());
        }
        let sha_q = sha.to_string();
        let todo = db::pool::with_user_db(&self.pools, user, move |c| {
            if !enabled(c).map_err(|e| e.to_string())? {
                return Ok(Vec::new());
            }
            candidates(c, &sha_q).map_err(|e| e.to_string())
        })
        .await;
        match todo {
            Ok(t) if t.is_empty() => return Outcome::Skipped("off, or no file to make searchable".into()),
            Ok(_) => {}
            Err(e) => return Outcome::Failed(e),
        }

        let limits = match self.limits(user).await {
            Ok(l) => l,
            Err(e) => return Outcome::Failed(e),
        };
        let deadline = std::time::Instant::now() + ocr.timeout;
        let pdf = match ocr.make_searchable(data, content_type, max_pdf(data.len(), limits.max), Some(deadline), Some(text)).await {
            Ok(Ok(pdf)) => pdf,
            Ok(Err(why)) => {
                // Not offered again (*Make searchable* on the file).
                self.remember(user, sha, Look::of_skip(&why)).await;
                return Outcome::Skipped(why);
            }
            Err(e) => return Outcome::Failed(e.to_string()),
        };
        self.store_pdf(user, store, sha, pdf, limits, None).await
    }

    /// The user's quota and the largest file.
    pub async fn limits(&self, user: &str) -> Result<Limits, String> {
        let hash = user.to_string();
        let quota_mb = db::server::with_server_db(&self.server_db, move |c| db::server::files_quota_for_hash(c, &hash))
            .await
            .map_err(|e| format!("the quota: {e}"))?;
        Ok(Limits { quota: super::quota_bytes(&self.config, quota_mb), max: super::max_upload_bytes(&self.config) })
    }

    /// Keep what a look at the user's content `sha` found (a failure to is
    /// only logged: it is looked at again).
    pub async fn remember(&self, user: &str, sha: &str, found: Look) {
        let sha = sha.to_string();
        if let Err(e) = db::pool::with_user_db(&self.pools, user, move |c| set_look(c, &sha, found).map_err(|e| e.to_string())).await {
            tracing::debug!(error = %e, "Files: could not keep what a look at a file found");
        }
    }

    /// Put `pdf` in the store and record it on the files with bytes `sha`
    /// (only on file `only`, when given).
    pub async fn store_pdf(&self, user: &str, store: &Store, sha: &str, pdf: Vec<u8>, limits: Limits, only: Option<i64>) -> Outcome {
        let Limits { quota, max } = limits;
        // The user's upload slots all taken (a big upload): wait a while for
        // one rather than throw the OCR's work away.
        let until = std::time::Instant::now() + SLOT_WAIT;
        let mut ingest = loop {
            if let Some(ingest) = Ingest::begin(Arc::clone(&self.pools), user, store.clone(), quota, max) {
                break ingest;
            }
            if std::time::Instant::now() >= until {
                return Outcome::Failed("the user's uploads are busy".into());
            }
            tokio::time::sleep(SLOT_POLL).await;
        };
        let new_sha = crate::files::sha256_hex(&pdf);
        let staged = match ingest.stage_bytes::<FilesError>(pdf).await {
            Ok(s) => s,
            Err(IngestError::Stage(StageError::OverQuota)) => return Outcome::QuotaFull,
            Err(e) => return Outcome::Failed(format!("{e:?}")),
        };
        let size = staged.size;
        let (sha, now) = (sha.to_string(), super::now());
        let written = ingest
            .commit(staged, move |c| {
                let mut made = Vec::new();
                for cand in candidates(c, &sha)?.into_iter().filter(|cand| only.is_none_or(|id| cand.id == id)) {
                    if let Some(f) = record(c, &cand, &new_sha, size, quota, now)? {
                        made.push(f);
                    }
                }
                Ok::<_, FilesError>(made)
            })
            .await;
        match written {
            Ok(made) if made.is_empty() => Outcome::Skipped("the file changed meanwhile".into()),
            Ok(made) => {
                let mut folders: Vec<i64> = made.iter().map(|f| f.parent_id.unwrap_or(0)).collect();
                folders.sort_unstable();
                folders.dedup();
                let ids = made.iter().map(|f| f.id).collect();
                self.events.publish(user, MailEvent::FilesChanged { folders, ids }).await;
                super::text::changed(user);
                Outcome::Made(made.len())
            }
            Err(IngestError::Refused(FilesError::OverQuota)) => Outcome::QuotaFull,
            Err(e) => Outcome::Failed(format!("{e:?}")),
        }
    }
}

#[cfg(test)]
#[path = "searchable_tests.rs"]
mod tests;
