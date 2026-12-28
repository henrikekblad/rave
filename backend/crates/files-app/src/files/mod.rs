//! Files (issue #79): each user's own files and folders ("My files"), with
//! versions, a trash, tags shared with mail and a quota. Off unless
//! `FILES_ENABLED`; the API is the server's `routes::files`.
//!
//! The rows, the store, names, kinds, retention, document fields' rows and
//! rules, ingest, scan folders and external people are the rave-files crate
//! (`backend/crates/files`), re-exported here at the same paths; the
//! placement checks, the sweep, sharing, thumbnails, the text for search
//! and the OCR jobs are here. The server re-exports this module as
//! `crate::files`, with its filter action *Save attachments to Files*
//! (`files::filter_save`).
//!
//! - [`names`]: what a name or an uploaded relative path may be.
//! - [`store`]: the content-addressed blobs under `DATA_DIR/<user>/files`,
//!   or `FILES_DIR/<user>` ([`check_placement`] refuses Files for a user
//!   whose files are not there).
//! - [`db`]: the rows (migration V148), one transaction per change.
//! - [`retention`]: which old versions go; [`maintain`] runs it with the
//!   trash's 30 days and the stray-file sweeps.
//! - [`retention_lock`]: a folder's *Keep files for N years* (bookkeeping),
//!   enforced in [`db`].
//! - [`marker`]: which `FILES_DIR` belongs to which `DATA_DIR` (Files is
//!   refused while they do not match).
//! - [`relocate`]: `rav-email-server files-move`, the stores to `FILES_DIR`.
//! - [`query`]: the search syntax; [`kinds`]: file kinds and mail machinery.
//! - [`blank`]: the empty documents of *New*.
//! - [`image_edit`]: quick edits of pictures (rotate, flip, resize, crop).
//! - [`ingest`]: how bytes come into the store (slot, stage, place, rows).
//! - [`thumbs`]: small pictures of pictures for the grid view, cached per blob;
//!   [`mail_thumbs`]: where those of mail attachments are kept.
//! - [`text`]: the text inside files for search (`crate::search::files`).
//! - [`sharing`]: public links and shares with other users (server database).
//! - [`ops`]: a signed-in user's files as the web, WebDAV and AI agents change
//!   and find them (the server's `routes::files` is the API).
//! - [`docs`]: document fields (date, correspondent, type, ASN, custom
//!   fields, notes) and the rules that set them (migration V158).

// The rows, the blob store, names, kinds, retention, document fields and
// the like are in the rave-files crate (crates/files), at their old paths.
pub use rave_files::{blank, db, external, ingest, kinds, marker, names, retention, scan_folders, store};
pub use rave_files::{Maintained, etag_listed, export_manifest, maintain, now};
pub mod docs;
pub mod external_digest;
pub use rave_decode::files::image_edit;
pub mod mail_thumbs;
pub mod password_checks;
pub mod ops;
pub mod pages;
pub mod query;
pub mod relocate;
pub mod retention_lock;
pub mod searchable;
pub mod searchable_job;
pub mod share_views;
pub mod sharing;
pub mod text;
pub mod thumbs;

use std::sync::Arc;
use std::time::Duration;

use rusqlite::Connection;

use crate::config::AppConfig;

const MB: u64 = 1024 * 1024;

/// The user's quota in bytes: the administrator's for them (`quota_mb`
/// from the server database), else `FILES_QUOTA_MB`. `None`: no limit (0).
pub fn quota_bytes(config: &AppConfig, quota_mb: Option<u64>) -> Option<u64> {
    let mb = quota_mb.unwrap_or(config.files_quota_mb);
    (mb > 0).then(|| mb.saturating_mul(MB))
}

/// The lowercase hex SHA-256 of `data`, as the blob store names content.
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// The largest single file, bytes.
pub fn max_upload_bytes(config: &AppConfig) -> u64 {
    config.files_max_upload_mb.max(1).saturating_mul(MB)
}

/// Users with a Files directory (in `files_dir`, `FILES_DIR`, when set).
fn users_with_files(data_dir: &str, files_dir: Option<&str>) -> Vec<String> {
    crate::db::pool::users_with_db(data_dir)
        .into_iter()
        .filter(|u| store::Store::for_user(data_dir, files_dir, u).is_some_and(|s| s.root().is_dir()))
        .collect()
}

/// Whether the user's database lists any version or notebook attachment
/// (whose blob must exist).
fn has_versions(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM file_versions) OR EXISTS(SELECT 1 FROM note_attachments)", [], |r| r.get(0))
}

/// How long a placement check's answer is kept (Files asks on every
/// request, a grid of thumbnails is many).
const PLACEMENT_TTL: Duration = Duration::from_secs(60);

/// Placement answers by store directory (so another FILES_DIR is another
/// answer), with when they were found.
type Placements = std::collections::HashMap<std::path::PathBuf, (std::time::Instant, Option<store::Misplaced>)>;

fn placements() -> std::sync::MutexGuard<'static, Placements> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<Placements>> = std::sync::OnceLock::new();
    MAP.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// `Err` when the user's files are not where the rows expect them, logged
/// as an error with what to do: `FILES_DIR` (or, unset, `DATA_DIR`'s
/// record of one) does not match this `DATA_DIR` ([`marker::status`]), or
/// the files are not in it ([`store::misplaced`]). Files is then refused
/// for the user (requests, imports, maintenance, the search's reader), so
/// nothing looks lost and nothing is written to the wrong place. Answers
/// are kept for [`PLACEMENT_TTL`]. A `FILES_DIR` used for the first time
/// is made this `DATA_DIR`'s here ([`marker::adopt`]).
pub async fn check_placement(config: &AppConfig, pools: &crate::db::pool::DbPoolManager, user: &str) -> Result<(), store::Misplaced> {
    check_placement_in(&config.data_dir, config.files_dir(), pools, user).await
}

/// [`check_placement`] with `DATA_DIR` and `FILES_DIR` given.
pub async fn check_placement_in(data_dir: &str, files_dir: Option<&str>, pools: &crate::db::pool::DbPoolManager, user: &str) -> Result<(), store::Misplaced> {
    let Some(st) = store::Store::for_user(data_dir, files_dir, user) else { return Ok(()) };
    let key = st.root();
    if let Some((at, answer)) = placements().get(&key).cloned()
        && at.elapsed() < PLACEMENT_TTL
    {
        return answer.map_or(Ok(()), Err);
    }
    let (d, f) = (std::path::PathBuf::from(data_dir), files_dir.map(std::path::PathBuf::from));
    let marked = tokio::task::spawn_blocking(move || match f {
        Some(f) => marker::adopt(&d, &f).map(|_| true),
        None => marker::status(&d, None).map(|_| false),
    })
    .await
    .unwrap_or(Ok(false));
    let answer = match marked {
        Err(p) => Some(store::Misplaced::Unavailable(p)),
        Ok(false) => None,
        Ok(true) => {
            // No database, or one that cannot be read: nothing known to be
            // listed (Files fails on its own then; a new user is never refused).
            let has = if pools.gate().is_deleted(user) {
                false
            } else {
                crate::db::pool::with_user_db(pools, user, |c| has_versions(c).map_err(|e| e.to_string())).await.unwrap_or(false)
            };
            tokio::task::spawn_blocking(move || store::misplaced(&st, has)).await.ok().flatten()
        }
    };
    if let Some(m) = &answer {
        tracing::error!(user = %user, "{}", m.log_message());
    }
    let mut map = placements();
    if map.len() > 10_000 {
        map.clear();
    }
    map.insert(key, (std::time::Instant::now(), answer.clone()));
    answer.map_or(Ok(()), Err)
}

/// At start, with `FILES_DIR` set (or once used): every user whose files
/// are not there is logged (as each one's first Files request would).
async fn check_all_placements(config: &AppConfig, pools: &crate::db::pool::DbPoolManager) {
    let mut refused = 0;
    for user in crate::db::pool::users_with_db(&config.data_dir) {
        if check_placement(config, pools, &user).await.is_err() {
            refused += 1;
        }
    }
    if refused > 0 {
        tracing::error!(
            users = refused,
            files_dir = config.files_dir().unwrap_or_default(),
            "Files: some users' files are not in FILES_DIR (see the errors above); Files is refused for them until that is fixed"
        );
    }
}

/// At start, remove uploads a crash left in `tmp/` (not one that began a
/// moment ago); then every hour run
/// [`maintain`] for every user with files. Only with `FILES_ENABLED`. With
/// `FILES_DIR`, users whose files are not there are logged and skipped.
pub fn spawn_sweep(config: Arc<AppConfig>, pools: Arc<crate::db::pool::DbPoolManager>) {
    if !config.files_enabled {
        return;
    }
    tracing::info!("Files: placements are checked and stray uploads swept");
    tokio::spawn(async move {
        if config.files_dir().is_some() || marker::data_dir_marked(std::path::Path::new(&config.data_dir)) {
            check_all_placements(&config, &pools).await;
        }
        let users = users_with_files(&config.data_dir, config.files_dir());
        let cfg = config.clone();
        let swept = tokio::task::spawn_blocking(move || {
            users
                .iter()
                .filter_map(|u| store::Store::of(&cfg, u))
                .map(|s| store::sweep_tmp(&s, store::TMP_STARTUP_AGE))
                .sum::<usize>()
        })
        .await
        .unwrap_or(0);
        if swept > 0 {
            tracing::info!(files = swept, "Files: removed unfinished uploads left from before the restart");
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            for user in users_with_files(&config.data_dir, config.files_dir()) {
                if pools.gate().is_deleted(&user) || check_placement(&config, &pools, &user).await.is_err() {
                    continue;
                }
                let Some(store) = store::Store::of(&config, &user) else { continue };
                let lock = store::lock(&user);
                let _held = lock.lock().await;
                let s = store.clone();
                let swept_tmp = tokio::task::spawn_blocking(move || store::sweep_tmp(&s, store::TMP_MAX_AGE)).await.unwrap_or(0);
                let result = crate::db::pool::with_user_db(&pools, &user, move |c| maintain(c, &store, now()).map_err(|e| format!("{e:?}"))).await;
                match result {
                    Ok(m) if m != Maintained::default() || swept_tmp > 0 => {
                        // Trash emptied, versions pruned: the index lets go of them.
                        text::changed(&user);
                        tracing::info!(versions = m.versions, trashed = m.trashed, blobs = m.blobs, orphans = m.orphans, tmp = swept_tmp, "Files: maintenance");
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "Files: maintenance failed"),
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotas() {
        let mut config = crate::config::AppConfig::test_defaults();
        config.files_quota_mb = 5;
        assert_eq!(quota_bytes(&config, None), Some(5 * MB));
        assert_eq!(quota_bytes(&config, Some(7)), Some(7 * MB));
        assert_eq!(quota_bytes(&config, Some(0)), None);
        config.files_quota_mb = 0;
        assert_eq!(quota_bytes(&config, None), None);
    }
}
