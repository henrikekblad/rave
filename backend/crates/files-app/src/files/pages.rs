//! How many pages a file's content has, for the Files grid ("12 pages"
//! instead of the size, as Paperless-ngx's cards): `file_blobs.pages`
//! (V160), per content.
//!
//! - A PDF: its page tree, read in the readers' worker process
//!   (`ocr-worker --kind pdf-pages`; no page is run, no OCR), in one of the
//!   readers' slots.
//! - A Word, PowerPoint or OpenDocument text or presentation file: the count
//!   its program saved in its metadata (`docProps/app.xml`, `meta.xml`), read
//!   in the server (only that part is inflated). Spreadsheets have none.
//! - Anything else: 0 (nothing to count), without opening it.
//!
//! The text reader (`super::text`) counts each new content as it reads it;
//! [`backfill`] counts the contents from before, once, in the background:
//! one file at a time with a pause between, resumable (what is not counted
//! is NULL and is found again after a restart).

use std::time::{Duration, Instant};

use crate::db::pool::DbPoolManager;
use crate::search::builtin::{BuiltinError, Kind, kind_of, office_pages};
use crate::search::extract::Extractor;

/// Pause between two files of the background count.
#[cfg(not(any(test, feature = "test-support")))]
const PAUSE: Duration = Duration::from_millis(250);
#[cfg(any(test, feature = "test-support"))]
const PAUSE: Duration = Duration::ZERO;
/// After every reader slot was taken.
const BACK_OFF: Duration = Duration::from_secs(60);
/// Contents looked at per query of the background count.
const BATCH: u32 = 50;
/// Larger contents are not opened by the background count.
const MAX_BYTES: i64 = 256 << 20;

/// What counting gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    /// Its pages (0: none to count, or unreadable).
    Pages(i64),
    /// Every reader slot taken: later.
    Busy,
}

/// Whether contents of this (effective) type have pages to count.
pub fn countable(content_type: &str) -> bool {
    matches!(kind_of(content_type), Some(Kind::Pdf | Kind::Docx | Kind::Pptx | Kind::Odf))
}

/// The pages of `data`, of the effective type `content_type`.
pub async fn count(x: &Extractor, data: &[u8], content_type: &str) -> Counted {
    match kind_of(content_type) {
        Some(Kind::Pdf) => {
            let Some(b) = x.builtin() else { return Counted::Pages(0) };
            match b.pdf_pages(data, Instant::now() + Duration::from_secs(30)).await {
                Ok(n) => Counted::Pages(n.map_or(0, i64::from)),
                Err(BuiltinError::Busy) => Counted::Busy,
                Err(_) => Counted::Pages(0),
            }
        }
        Some(Kind::Docx | Kind::Pptx | Kind::Odf) => {
            let (owned, ct) = (data.to_vec(), content_type.to_string());
            let n = tokio::task::spawn_blocking(move || std::panic::catch_unwind(|| office_pages(&owned, &ct)).ok().flatten()).await.ok().flatten();
            Counted::Pages(n.map_or(0, i64::from))
        }
        _ => Counted::Pages(0),
    }
}

/// Record the pages of the content `sha` of `user`; false when the database refused.
pub async fn record(pools: &DbPoolManager, user: &str, sha: &str, pages: i64) -> bool {
    let sha = sha.to_string();
    match crate::db::pool::with_user_db(pools, user, move |c| super::db::set_pages(c, &sha, pages).map_err(|e| format!("{e:?}"))).await {
        Ok(()) => true,
        Err(e) => {
            tracing::debug!(error = %e, "Files: could not record a page count");
            false
        }
    }
}

/// Count the pages of every content of `user` not counted yet. Returns how
/// many were counted; stops early (to go on later) when the readers stay busy.
pub async fn backfill_user(pools: &DbPoolManager, data_dir: &str, files_dir: Option<&str>, user: &str, x: &Extractor) -> usize {
    let Some(store) = super::store::Store::for_user(data_dir, files_dir, user) else { return 0 };
    // Files not where the rows expect them (FILES_DIR): not counted, or each
    // would be recorded as having none.
    if super::check_placement_in(data_dir, files_dir, pools, user).await.is_err() {
        return 0;
    }
    let mut done = 0usize;
    let mut busy_rounds = 0;
    loop {
        if pools.gate().is_deleted(user) {
            return done;
        }
        let batch: Vec<(String, String, String, i64)> = match crate::db::pool::with_user_db(pools, user, |c| super::db::uncounted(c, BATCH).map_err(|e| format!("{e:?}"))).await {
            Ok(b) if !b.is_empty() => b,
            Ok(_) => return done,
            Err(e) => {
                tracing::debug!(error = %e, "Files: could not list contents to count pages of");
                return done;
            }
        };
        let before = done;
        for (sha, mime, name, size) in batch {
            let ct = crate::search::mime::effective_type(&mime, Some(&name));
            let pages = if !countable(&ct) || size <= 0 || size > MAX_BYTES {
                0
            } else {
                match tokio::fs::read(store.blob_path(&sha)).await {
                    Err(_) => 0,
                    Ok(data) => match count(x, &data, &ct).await {
                        Counted::Pages(n) => n,
                        Counted::Busy => {
                            busy_rounds += 1;
                            if busy_rounds > 10 {
                                return done;
                            }
                            tokio::time::sleep(BACK_OFF).await;
                            continue;
                        }
                    },
                }
            };
            if record(pools, user, &sha, pages).await {
                done += 1;
            }
            if countable(&ct) {
                tokio::time::sleep(PAUSE).await;
            }
        }
        // Nothing recorded (the database refused): not round again.
        if done == before {
            return done;
        }
    }
}

/// Once at start (after the text reader's own start): the contents from
/// before page counts, every user in turn.
pub async fn backfill(pools: std::sync::Arc<DbPoolManager>, data_dir: String, files_dir: Option<String>) {
    let Some(x) = crate::search::extract::global().cloned() else { return };
    let mut total = 0usize;
    for user in super::users_with_files(&data_dir, files_dir.as_deref()) {
        total += backfill_user(&pools, &data_dir, files_dir.as_deref(), &user, &x).await;
    }
    if total > 0 {
        tracing::info!(contents = total, "Files: page counts of earlier files done");
    }
}
