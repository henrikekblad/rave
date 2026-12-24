//! Files (issue #79): each user's own files and folders ("My files"), with
//! versions, a trash, tags shared with mail and a quota. Off unless
//! `FILES_ENABLED`; the API is `crate::routes::files`.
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
//! - [`filter_save`]: the filter action *Save attachments to Files*.
//! - [`thumbs`]: small pictures of pictures for the grid view, cached per blob;
//!   [`mail_thumbs`]: where those of mail attachments are kept.
//! - [`text`]: the text inside files for search (`crate::search::files`).
//! - [`sharing`]: public links and shares with other users (server database).
//! - [`ops`]: a signed-in user's files as the web, WebDAV and AI agents change
//!   and find them (`crate::routes::files` is the API).
//! - [`docs`]: document fields (date, correspondent, type, ASN, custom
//!   fields, notes) and the rules that set them (migration V158).

pub mod blank;
pub mod db;
pub mod docs;
pub mod external;
pub mod external_digest;
pub mod filter_save;
pub use rave_decode::files::image_edit;
pub mod ingest;
pub mod kinds;
pub mod mail_thumbs;
pub mod marker;
pub mod password_checks;
pub mod names;
pub mod ops;
pub mod pages;
pub mod query;
pub mod relocate;
pub mod retention;
pub mod retention_lock;
pub mod scan_folders;
pub mod searchable;
pub mod searchable_job;
pub mod share_views;
pub mod sharing;
pub mod store;
pub mod text;
pub mod thumbs;

use std::sync::Arc;
use std::time::Duration;

use rusqlite::Connection;

use crate::config::AppConfig;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

const MB: u64 = 1024 * 1024;

/// The user's quota in bytes: the administrator's for them (`quota_mb`
/// from the server database), else `FILES_QUOTA_MB`. `None`: no limit (0).
pub fn quota_bytes(config: &AppConfig, quota_mb: Option<u64>) -> Option<u64> {
    let mb = quota_mb.unwrap_or(config.files_quota_mb);
    (mb > 0).then(|| mb.saturating_mul(MB))
}

/// The largest single file, bytes.
pub fn max_upload_bytes(config: &AppConfig) -> u64 {
    config.files_max_upload_mb.max(1).saturating_mul(MB)
}

/// What one maintenance run did.
#[derive(Debug, Default, PartialEq)]
pub struct Maintained {
    pub versions: usize,
    pub trashed: usize,
    pub blobs: usize,
    pub orphans: usize,
}

/// Prune old versions, delete what has been in the trash for
/// [`retention::TRASH_DAYS`], and remove blobs no row uses. Call under the
/// user's [`store::lock`]. What a retention lock holds keeps every version
/// and stays in the trash ([`retention_lock`]).
pub fn maintain(conn: &Connection, store: &store::Store, now: i64) -> db::R<Maintained> {
    let mut stmt = conn.prepare(
        "SELECT f.id, f.current_version_id FROM files f WHERE f.kind = 'file'
         AND (SELECT COUNT(*) FROM file_versions v WHERE v.file_id = f.id) > 1",
    )?;
    let files: Vec<(i64, Option<i64>)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut holds = retention_lock::Holds::load(conn)?;
    let mut drop = Vec::new();
    for (id, current) in files {
        if !holds.is_empty() && holds.held_until(conn, &db::get(conn, id)?, now)?.is_some() {
            continue;
        }
        drop.extend(retention::prune_plan(&db::versions(conn, id)?, current, now));
    }
    let mut gone = db::delete_versions(conn, &drop)?;
    let mut old = db::trash_older_than(conn, now - retention::TRASH_DAYS * retention::DAY)?;
    if !holds.is_empty() {
        old.retain(|id| retention_lock::check_removable(conn, *id, retention_lock::Part::Group, now).is_ok());
    }
    gone.extend(db::purge(conn, &old)?);
    store::remove_blobs(store, &gone);
    let known = db::blob_shas(conn)?;
    let orphans = if orphan_sweep_is_safe(store, &known) { store::sweep_orphans(store, &known, store::ORPHAN_MAX_AGE) } else { 0 };
    Ok(Maintained { versions: drop.len(), trashed: old.len(), blobs: gone.len(), orphans })
}

/// At most this many unreferenced blobs are removed in one sweep: a crash
/// between placing a blob and recording it leaves a few (one per upload
/// under way); many more mean the rows are not the ones for these blobs
/// (an older database restored), and deleting them would lose files.
pub const MAX_ORPHANS: usize = 20;

/// Whether the orphan sweep may run: not when the rows list no blob at all
/// while the store holds some, nor when more than [`MAX_ORPHANS`] would
/// go. Either way the blobs stay and an error is logged: an administrator
/// looks, nothing is lost.
fn orphan_sweep_is_safe(store: &store::Store, known: &std::collections::HashSet<String>) -> bool {
    let on_disk = store::blob_files(store);
    let unknown = on_disk.iter().filter(|s| !known.contains(*s)).count();
    if known.is_empty() && !on_disk.is_empty() {
        tracing::error!(
            blobs = on_disk.len(),
            store = %store.root().display(),
            "Files: the database lists no file, but the store holds blobs: not removed (is this the right DATA_DIR for this FILES_DIR, or an older backup?)"
        );
        return false;
    }
    if unknown > MAX_ORPHANS {
        tracing::error!(
            unknown,
            store = %store.root().display(),
            "Files: many blobs in the store are not in the database: not removed (an older DATA_DIR restored?); remove them by hand if they are leftovers"
        );
        return false;
    }
    true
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

/// The files part of a user export: every file and folder with its path,
/// tags and versions, each version naming its blob in the exported data
/// directory (`files/blobs/..`). Read from the user's database opened
/// read-only; `None` when it has no Files tables or no files.
pub fn export_manifest(db_path: &std::path::Path) -> Option<serde_json::Value> {
    let conn = Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    let _ = conn.busy_timeout(Duration::from_secs(10));
    let rows = db::all(&conn).ok()?;
    if rows.is_empty() {
        return None;
    }
    let by_id: std::collections::HashMap<i64, &db::FileRow> = rows.iter().map(|f| (f.id, f)).collect();
    let path = |f: &db::FileRow| {
        let mut parts = vec![f.name.clone()];
        let mut up = f.parent_id;
        while let Some(p) = up.and_then(|id| by_id.get(&id)) {
            if parts.len() > 4096 {
                break;
            }
            parts.push(p.name.clone());
            up = p.parent_id;
        }
        parts.reverse();
        parts.join("/")
    };
    let tags = db::tags_of(&conn, &rows.iter().map(|f| f.id).collect::<Vec<_>>()).ok()?;
    // Document fields (V158; none in an older database).
    let mut document_fields = docs::export(&conn);
    let mut documents = document_fields.as_mut().and_then(|d| d.as_object_mut()).and_then(|d| d.remove("files"));
    let entries: Vec<serde_json::Value> = rows
        .iter()
        .map(|f| {
            let versions: Vec<serde_json::Value> = db::versions(&conn, f.id)
                .unwrap_or_default()
                .into_iter()
                .map(|v| {
                    serde_json::json!({
                        "id": v.id, "sha256": v.sha256, "blob": store::Store::blob_rel(&v.sha256), "size": v.size,
                        "createdAt": v.created_at, "createdBy": v.created_by, "note": v.note,
                        "pinned": v.pinned, "conflict": v.conflict,
                    })
                })
                .collect();
            let mut entry = serde_json::json!({
                "id": f.id, "path": path(f), "kind": f.kind, "mime": f.mime, "size": f.size,
                "createdAt": f.created_at, "modifiedAt": f.modified_at, "trashedAt": f.trashed_at,
                "source": f.source, "currentVersion": f.current_version_id,
                "tags": tags.get(&f.id).map(|t| t.iter().map(|t| t.name.clone()).collect::<Vec<_>>()).unwrap_or_default(),
                "versions": versions,
            });
            if let Some(d) = documents.as_mut().and_then(|d| d.as_object_mut()).and_then(|d| d.remove(&f.id.to_string())) {
                entry["document"] = d;
            }
            entry
        })
        .collect();
    let mut manifest = serde_json::json!({
        "format": "Rave Files: every file and folder with its path below My files; each version's bytes are the blob it names, below this data directory. A file's document fields (date, correspondent, type, ASN, custom fields, notes) are in its `document`; the lists they come from and the document rules in `documentFields`",
        "entries": entries,
    });
    if let Some(d) = document_fields {
        manifest["documentFields"] = d;
    }
    Some(manifest)
}

/// Whether an `If-None-Match` (`weak`: `W/` tags count, `*` matches) or an
/// `If-Range` (strong only) header names `etag`: for the web's file
/// downloads (`routes::files`) and WebDAV.
pub(crate) fn etag_listed(header: &str, etag: &str, weak: bool) -> bool {
    header.split(',').map(str::trim).any(|t| {
        if weak && t == "*" {
            return true;
        }
        let t = match t.strip_prefix("W/") {
            Some(rest) if weak => rest,
            Some(_) => return false,
            None => t,
        };
        t.strip_prefix('"').and_then(|t| t.strip_suffix('"')) == Some(etag)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use db::{NewContent, OnExisting};

    #[test]
    fn maintenance_prunes_versions_and_the_trash_and_their_blobs() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("ab")).unwrap();
        let store = store::Store::for_user(dir.path().to_str().unwrap(), None, "ab").unwrap();
        let conn = crate::db::pool::open_test_db();
        let blob = |sha: &str| {
            let p = store.blob_path(sha);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, sha).unwrap();
            NewContent { sha256: sha.into(), size: 1, mime: "text/plain".into(), created_by: "web".into(), note: None, source: "upload".into() }
        };
        let (s1, s2, s3, s4) = ("11".repeat(32), "22".repeat(32), "33".repeat(32), "44".repeat(32));
        let day = retention::DAY;
        let t0 = 1_800_000_000 - 1_800_000_000 % day;
        let (f, _) = db::add_file(&conn, None, "a", &blob(&s1), OnExisting::Rename, None, t0).unwrap();
        db::add_version(&conn, f.id, &blob(&s2), None, false, None, t0 + 10).unwrap();
        db::add_version(&conn, f.id, &blob(&s3), None, false, None, t0 + 20).unwrap();
        let (g, _) = db::add_file(&conn, None, "b", &blob(&s4), OnExisting::Rename, None, t0).unwrap();
        db::trash(&conn, g.id, t0).unwrap();

        // The same day: nothing goes.
        assert_eq!(maintain(&conn, &store, t0 + 100).unwrap(), Maintained::default());
        // Two days on: one a day (the current one), the older two go.
        let m = maintain(&conn, &store, t0 + 2 * day).unwrap();
        assert_eq!((m.versions, m.blobs, m.trashed), (2, 2, 0));
        assert!(!store.blob_path(&s1).exists() && !store.blob_path(&s2).exists() && store.blob_path(&s3).exists());
        // After the trash's 30 days.
        let m = maintain(&conn, &store, t0 + 31 * day).unwrap();
        assert_eq!((m.trashed, m.blobs), (1, 1));
        assert!(!store.blob_path(&s4).exists());
        assert_eq!(db::all(&conn).unwrap().len(), 1);
    }

    /// Rows that do not go with the store (a new or older DATA_DIR): the
    /// blobs are not taken for leftovers and deleted.
    #[test]
    fn the_orphan_sweep_never_empties_a_store_the_rows_do_not_know() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("ab")).unwrap();
        let store = store::Store::for_user(dir.path().to_str().unwrap(), None, "ab").unwrap();
        let put = |sha: &str| {
            let p = store.blob_path(sha);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, sha).unwrap();
        };
        let shas: Vec<String> = (0..MAX_ORPHANS + 2).map(|i| format!("{i:064x}")).collect();
        for s in &shas {
            put(s);
        }
        let none = std::collections::HashSet::new();
        assert!(!orphan_sweep_is_safe(&store, &none), "no rows, blobs there");
        let one: std::collections::HashSet<String> = [shas[0].clone()].into_iter().collect();
        assert!(!orphan_sweep_is_safe(&store, &one), "more unknown blobs than a crash leaves");
        let most: std::collections::HashSet<String> = shas[3..].iter().cloned().collect();
        assert!(orphan_sweep_is_safe(&store, &most), "a few leftovers go");
        // maintain() with an empty database keeps them all.
        let conn = crate::db::pool::open_test_db();
        assert_eq!(maintain(&conn, &store, now()).unwrap().orphans, 0);
        assert_eq!(store::blob_files(&store).len(), shas.len());
        // An empty store and no rows: nothing to guard.
        let empty = store::Store::for_user(dir.path().to_str().unwrap(), None, "cd").unwrap();
        assert!(orphan_sweep_is_safe(&empty, &none));
    }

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

    #[test]
    fn export_manifest_lists_paths_versions_and_blobs() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("db.sqlite");
        {
            let mut conn = Connection::open(&path).unwrap();
            crate::auth::user_data::run_user_migrations(&mut conn).unwrap();
            let d = db::create_folder(&conn, None, "Projects", 1).unwrap();
            let c = NewContent { sha256: "ab".repeat(32), size: 3, mime: "text/plain".into(), created_by: "web".into(), note: None, source: "upload".into() };
            db::add_file(&conn, Some(d.id), "a.txt", &c, OnExisting::Rename, None, 1).unwrap();
        }
        let m = export_manifest(&path).unwrap();
        let entries = m["entries"].as_array().unwrap();
        assert_eq!(entries[1]["path"], "Projects/a.txt");
        assert_eq!(entries[1]["versions"][0]["blob"], format!("files/blobs/ab/{}", "ab".repeat(32)));
        assert!(entries[1].get("document").is_none() && m.get("documentFields").is_none());
    }

    #[test]
    fn export_manifest_has_the_document_fields() {
        use docs::store::{self as ds, DocChange, DocFieldChange, List};
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("db.sqlite");
        let (t, amount) = {
            let mut conn = Connection::open(&path).unwrap();
            crate::auth::user_data::run_user_migrations(&mut conn).unwrap();
            let c = NewContent { sha256: "ab".repeat(32), size: 3, mime: "application/pdf".into(), created_by: "web".into(), note: None, source: "upload".into() };
            let (f, _) = db::add_file(&conn, None, "invoice.pdf", &c, OnExisting::Rename, None, 1).unwrap();
            let t = ds::add_named(&conn, List::Types, "Invoice", 1).unwrap();
            let amount = ds::add_field(&conn, "Amount", "monetary", &[], "SEK", 1).unwrap();
            let change = DocChange {
                date: Some(Some("2026-11-28".into())),
                correspondent: Some(Some("Example Energy".into())),
                type_id: Some(Some(t)),
                asn: Some(Some(7)),
                fields: Some(vec![DocFieldChange { field_id: amount, value: Some("1 250,50".into()), currency: None }]),
                ..Default::default()
            };
            ds::apply(&conn, f.id, &change, 2).unwrap();
            ds::add_note(&conn, f.id, "Paid by card", "alice@example.com", 3).unwrap();
            (t, amount)
        };
        let m = export_manifest(&path).unwrap();
        let d = &m["entries"][0]["document"];
        assert_eq!((d["date"].as_str(), d["correspondent"].as_str(), d["documentType"].as_str(), d["asn"].as_i64()), (Some("2026-11-28"), Some("Example Energy"), Some("Invoice"), Some(7)));
        assert_eq!(d["fields"][0]["value"], "1250.50");
        assert_eq!(d["fields"][0]["currency"], "SEK");
        assert_eq!(d["notes"][0]["body"], "Paid by card");
        assert_eq!(m["documentFields"]["types"][0]["name"], "Invoice");
        assert_eq!(m["documentFields"]["fields"][0]["kind"], "monetary");
        // A rule names its type and field by id: the lists carry them.
        let rule = docs::rules::DocRuleBody {
            name: "Invoices".into(),
            enabled: true,
            match_all: true,
            stop: false,
            conditions: vec![docs::rules::DocRuleCondition { kind: "text".into(), value: "faktura".into(), folder_id: None }],
            actions: vec![
                docs::rules::DocRuleAction { kind: "type".into(), id: Some(t), tag_id: None, value: None },
                docs::rules::DocRuleAction { kind: "field".into(), id: Some(amount), tag_id: None, value: Some("10".into()) },
            ],
        };
        {
            let conn = Connection::open(&path).unwrap();
            docs::rules::create(&conn, &rule, 4).unwrap();
        }
        let m = export_manifest(&path).unwrap();
        let d = &m["documentFields"];
        assert_eq!(d["rules"][0]["actions"][0]["id"], d["types"][0]["id"]);
        assert_eq!(d["rules"][0]["actions"][1]["id"], d["fields"][0]["id"]);
        assert_eq!(d["correspondents"][0]["name"], "Example Energy");
    }
}
