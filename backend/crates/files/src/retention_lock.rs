//! Retention lock (bookkeeping): a folder setting *Keep files for N years*.
//! While a file is held, it cannot be deleted (trash, delete for good,
//! emptying the trash, the trash's 30 days), moved out of the locked folder
//! (or into a place that keeps it for a shorter time), nor can any of its
//! versions be deleted (the version pruning keeps them all, as if pinned).
//! Renaming, tags, moves within the locked folder and new versions stay
//! allowed: a new version keeps the old ones.
//!
//! - **How long**: until the end of the calendar year the file was added
//!   (its `created_at`, UTC) plus N years: a receipt added in March 2026
//!   with 7 years is held until 1 January 2034, as Swedish bookkeeping
//!   asks (seven years after the end of the year). A document date comes
//!   with document fields later.
//! - **Where**: the folder's own setting holds everything below it,
//!   subfolders and what is in the trash from there included; nested locks
//!   count with the longest.
//! - **Stored** in `user_meta` under `files.retention.<folder id>` (no
//!   migration): `{"years": N, "set_at": <unix>}`. A folder deleted for good
//!   takes its setting with it.
//! - **Enforced in `super::db`**, below every way in: the web, WebDAV, AI
//!   agents (MCP), shares with write access, the hourly maintenance.
//!   Scratch files desktop clients write over WebDAV (`.DS_Store`, `._x`,
//!   `~$x`; `crate::webdav::scratch`) are not documents and never held.
//! - **Changing it**: a new or longer lock is free; a shorter one or turning
//!   it off needs the password again (`routes::files`), and every change is
//!   in the user's Activity log. A server administrator can lift a lock
//!   (`routes::admin`).

use std::collections::HashMap;

use chrono::{Datelike, TimeZone, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::db::{FileRow, FilesError, R};

/// `user_meta` keys: this and the folder's id.
pub const META_PREFIX: &str = "files.retention.";
/// The first key after every [`META_PREFIX`] key (`.` + 1 is `/`), for an
/// index range instead of `LIKE`.
const META_END: &str = "files.retention/";

/// The longest lock a folder takes, in years.
pub const MAX_YEARS: u32 = 30;

/// A folder's own lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderLock {
    pub years: u32,
    /// When it was set (or last changed).
    pub set_at: i64,
}

fn key(folder: i64) -> String {
    format!("{META_PREFIX}{folder}")
}

/// Every folder's own lock.
pub fn locks(conn: &Connection) -> R<HashMap<i64, FolderLock>> {
    let mut stmt = conn.prepare("SELECT key, value FROM user_meta WHERE key > ?1 AND key < ?2")?;
    let rows = stmt.query_map(params![META_PREFIX, META_END], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = HashMap::new();
    for row in rows {
        let (k, v) = row?;
        let Some(id) = k.strip_prefix(META_PREFIX).and_then(|id| id.parse::<i64>().ok()) else { continue };
        match serde_json::from_str::<FolderLock>(&v) {
            Ok(lock) if lock.years > 0 => {
                out.insert(id, lock);
            }
            // Never loosen by accident: a value that cannot be read holds
            // for the longest time.
            _ => {
                out.insert(id, FolderLock { years: MAX_YEARS, set_at: 0 });
            }
        }
    }
    Ok(out)
}

/// A folder's own lock.
pub fn lock_of(conn: &Connection, folder: i64) -> R<Option<FolderLock>> {
    Ok(locks(conn)?.remove(&folder))
}

/// Set (`Some`) or remove (`None`) a live folder's lock, as is: the caller
/// checks a shorter one ([`shortens`]). Returns the lock before.
pub fn set(conn: &Connection, folder: i64, years: Option<u32>, now: i64) -> R<Option<FolderLock>> {
    let f = super::db::get_live(conn, folder)?;
    if !f.is_folder() {
        return Err(FilesError::NotAFolder);
    }
    let before = lock_of(conn, folder)?;
    match years {
        Some(y) if (1..=MAX_YEARS).contains(&y) => {
            let value = serde_json::to_string(&FolderLock { years: y, set_at: now }).map_err(|e| FilesError::Db(e.into()))?;
            conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)", params![key(folder), value])?;
        }
        Some(_) => return Err(FilesError::Db(rave_db::DbError::invalid(format!("years must be 1 to {MAX_YEARS}")))),
        None => {
            conn.execute("DELETE FROM user_meta WHERE key = ?1", [key(folder)])?;
        }
    }
    Ok(before)
}

/// Whether going from `before` to `years` keeps files for a shorter time
/// (or not at all): needs the password again.
pub fn shortens(before: Option<FolderLock>, years: Option<u32>) -> bool {
    match (before, years) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(b), Some(y)) => y < b.years,
    }
}

/// Forget the settings of folders: deleted for good (`ids` gone from
/// `files`), or a lock an administrator lifts.
pub fn forget(conn: &Connection, ids: &[i64]) -> R<()> {
    for id in ids {
        conn.execute("DELETE FROM user_meta WHERE key = ?1", [key(*id)])?;
    }
    Ok(())
}

/// Until when a file added at `created_at` is held by a lock of `years`:
/// the first second of the year after its year, `years` years on (UTC).
pub fn until(created_at: i64, years: u32) -> i64 {
    let year = Utc.timestamp_opt(created_at, 0).single().map_or(1970, |t| t.year());
    Utc.with_ymd_and_hms(year + 1 + years as i32, 1, 1, 0, 0, 0).single().map_or(i64::MAX, |t| t.timestamp())
}

/// `until` as a day, `YYYY-MM-DD` (UTC), for messages.
pub fn day(until: i64) -> String {
    Utc.timestamp_opt(until, 0).single().map_or_else(|| until.to_string(), |t| t.format("%Y-%m-%d").to_string())
}

/// Whether a file is never held whatever its folder: the scratch files
/// desktop clients write over WebDAV.
fn exempt(name: &str) -> bool {
    crate::webdav::scratch::kind(name) == crate::webdav::scratch::Scratch::Metadata
}

/// The locks of a user, to ask about many items (loaded once).
pub struct Holds {
    locks: HashMap<i64, FolderLock>,
    /// Folder id → the longest lock on it or above it (memo).
    years: HashMap<Option<i64>, u32>,
}

impl Holds {
    pub fn load(conn: &Connection) -> R<Self> {
        Ok(Holds { locks: locks(conn)?, years: HashMap::new() })
    }

    /// No folder has a lock (nothing to check).
    pub fn is_empty(&self) -> bool {
        self.locks.is_empty()
    }

    /// A folder's own lock.
    pub fn own(&self, folder: i64) -> Option<FolderLock> {
        self.locks.get(&folder).copied()
    }

    /// The longest lock on `folder` or a folder above it (0: none).
    pub fn years_at(&mut self, conn: &Connection, folder: Option<i64>) -> R<u32> {
        if self.locks.is_empty() {
            return Ok(0);
        }
        let mut chain = Vec::new();
        let mut at = folder;
        let mut found = 0;
        loop {
            if let Some(y) = self.years.get(&at) {
                found = *y;
                break;
            }
            let Some(id) = at else { break };
            if chain.len() > 4096 {
                return Err(FilesError::Db(rave_db::DbError::corrupt("folder loop")));
            }
            chain.push(at);
            at = conn.query_row("SELECT parent_id FROM files WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten();
        }
        // Down from the top: each folder's years are its own or those above.
        for at in chain.into_iter().rev() {
            let own = at.and_then(|id| self.locks.get(&id)).map_or(0, |l| l.years);
            found = found.max(own);
            self.years.insert(at, found);
        }
        Ok(found)
    }

    /// Until when a file (not a folder) is held, if it still is at `now`.
    pub fn held_until(&mut self, conn: &Connection, f: &FileRow, now: i64) -> R<Option<i64>> {
        if f.is_folder() {
            return Ok(None);
        }
        self.file_held_until(conn, f.parent_id, &f.name, f.created_at, now)
    }

    /// [`Self::held_until`] for a file in `parent` named `name`, added at `created_at`.
    pub fn file_held_until(&mut self, conn: &Connection, parent: Option<i64>, name: &str, created_at: i64, now: i64) -> R<Option<i64>> {
        if self.locks.is_empty() || exempt(name) {
            return Ok(None);
        }
        let years = self.years_at(conn, parent)?;
        Ok(held(created_at, years, now))
    }
}

fn held(created_at: i64, years: u32, now: i64) -> Option<i64> {
    (years > 0).then(|| until(created_at, years)).filter(|u| *u > now)
}

/// Which part of an item's tree a change touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The item and what is live in it (a move, putting it in the trash).
    Live,
    /// The item and what went to the trash with it (deleting it for good;
    /// `super::db::purge`'s group).
    Group,
}

/// One row below an item: (id, parent, file?, name, created_at).
type Node = (i64, Option<i64>, bool, String, i64);

fn subtree(conn: &Connection, id: i64, part: Part) -> R<Vec<Node>> {
    let filter = match part {
        Part::Live => "WHERE f.trashed_at IS NULL",
        Part::Group => "WHERE f.trashed_by IS (SELECT trashed_by FROM files WHERE id = ?1)",
    };
    let sql = format!(
        "WITH RECURSIVE sub(id) AS (SELECT ?1 UNION ALL SELECT f.id FROM files f JOIN sub ON f.parent_id = sub.id {filter})
         SELECT f.id, f.parent_id, f.kind = 'file', f.name, f.created_at FROM files f WHERE f.id IN sub"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The latest `until` among the files below `id` (itself included) that
/// would be held at `now` if `id` were in `parent` (its own parent, for
/// where it is): their lock is the longest of those above `parent` and the
/// ones inside `id`'s tree on their way down.
fn longest_hold(conn: &Connection, holds: &mut Holds, id: i64, parent: Option<i64>, part: Part, now: i64) -> R<Option<i64>> {
    let rows = subtree(conn, id, part)?;
    let above = holds.years_at(conn, parent)?;
    let parents: HashMap<i64, Option<i64>> = rows.iter().map(|r| (r.0, r.1)).collect();
    let mut years: HashMap<i64, u32> = HashMap::new();
    let mut latest: Option<i64> = None;
    for (fid, _, file, name, created_at) in &rows {
        if !file || exempt(name) {
            continue;
        }
        // The longest lock from the file's folder up to `id`, then above.
        let mut at = parents.get(fid).copied().flatten();
        let mut y = above;
        let mut seen = 0;
        while let Some(folder) = at.filter(|_| parents.contains_key(&at.unwrap_or_default())) {
            if let Some(known) = years.get(&folder) {
                y = y.max(*known);
                break;
            }
            y = y.max(holds.own(folder).map_or(0, |l| l.years));
            at = parents.get(&folder).copied().flatten();
            seen += 1;
            if seen > 4096 {
                return Err(FilesError::Db(rave_db::DbError::corrupt("folder loop")));
            }
        }
        if let Some(folder) = parents.get(fid).copied().flatten() {
            years.entry(folder).or_insert(y);
        }
        if let Some(u) = held(*created_at, y, now) {
            latest = Some(latest.map_or(u, |l: i64| l.max(u)));
        }
    }
    Ok(latest)
}

/// `Err(Retained)` when deleting `id` (`part` of its tree) would delete a
/// held file: putting it in the trash, or deleting it for good.
pub fn check_removable(conn: &Connection, id: i64, part: Part, now: i64) -> R<()> {
    let mut holds = Holds::load(conn)?;
    if holds.is_empty() {
        return Ok(());
    }
    let parent = super::db::get(conn, id)?.parent_id;
    match longest_hold(conn, &mut holds, id, parent, part, now)? {
        Some(until) => Err(FilesError::Retained(until)),
        None => Ok(()),
    }
}

/// `Err(Retained)` when moving live `id` into `target` would keep a held
/// file below it for a shorter time than where it is (out of the locked
/// folder, or into a shorter lock).
pub fn check_move(conn: &Connection, id: i64, target: Option<i64>, now: i64) -> R<()> {
    let mut holds = Holds::load(conn)?;
    if holds.is_empty() {
        return Ok(());
    }
    let parent = super::db::get(conn, id)?.parent_id;
    let Some(here) = longest_hold(conn, &mut holds, id, parent, Part::Live, now)? else { return Ok(()) };
    // Every held file must stay held at least as long; the longest is enough
    // to compare when the locks above differ only (inside, they move along).
    let there = longest_hold(conn, &mut holds, id, target, Part::Live, now)?.unwrap_or(0);
    if there < here || holds.years_at(conn, target)? < holds.years_at(conn, parent)? {
        return Err(FilesError::Retained(here));
    }
    Ok(())
}

/// Until when a file is held, if it is (its versions stay).
pub fn file_held(conn: &Connection, file_id: i64, now: i64) -> R<Option<i64>> {
    let mut holds = Holds::load(conn)?;
    if holds.is_empty() {
        return Ok(None);
    }
    let f = super::db::get(conn, file_id)?;
    holds.held_until(conn, &f, now)
}

/// Who changed a lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangedBy {
    Owner,
    /// A server administrator lifted it (Settings → Server → Users).
    Admin,
}

/// A locked folder, as Settings lists them.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct LockedFolder {
    pub folder_id: i64,
    /// Below My files (`Bookkeeping/2026`).
    pub path: String,
    pub years: u32,
    pub set_at: i64,
    /// In the trash (with what is in it).
    pub trashed: bool,
}

/// Every folder with its own lock.
pub fn list(conn: &Connection) -> R<Vec<LockedFolder>> {
    let mut out = Vec::new();
    for (id, lock) in locks(conn)? {
        let Ok(f) = super::db::get(conn, id) else { continue };
        out.push(LockedFolder { folder_id: id, path: super::db::display_path(conn, id)?, years: lock.years, set_at: lock.set_at, trashed: f.trashed_at.is_some() });
    }
    out.sort_by_key(|a| a.path.to_lowercase());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rave_db::pool::open_test_db;
    use crate::db::{self as fdb, NewContent, OnExisting};

    fn content(sha: &str) -> NewContent {
        NewContent { sha256: sha.repeat(64 / sha.len()), size: 10, mime: "application/pdf".into(), created_by: "web".into(), note: None, source: "upload".into() }
    }

    fn at(y: i32, m: u32, d: u32) -> i64 {
        Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap().timestamp()
    }

    #[test]
    fn a_file_is_held_until_the_end_of_its_year_plus_the_years() {
        assert_eq!(day(until(at(2026, 3, 14), 7)), "2034-01-01");
        assert_eq!(day(until(at(2026, 12, 31), 1)), "2028-01-01");
        assert_eq!(held(at(2026, 3, 14), 7, at(2033, 12, 31)), Some(until(at(2026, 3, 14), 7)));
        assert_eq!(held(at(2026, 3, 14), 7, until(at(2026, 3, 14), 7)), None, "free on the day");
        assert_eq!(held(at(2026, 3, 14), 0, at(2026, 3, 15)), None);
        assert!(shortens(Some(FolderLock { years: 7, set_at: 0 }), Some(5)));
        assert!(shortens(Some(FolderLock { years: 7, set_at: 0 }), None));
        assert!(!shortens(Some(FolderLock { years: 7, set_at: 0 }), Some(10)));
        assert!(!shortens(None, Some(1)));
    }

    #[test]
    fn held_files_are_not_deleted_moved_out_or_pruned() {
        let conn = open_test_db();
        let now = crate::now();
        let books = fdb::create_folder(&conn, None, "Bookkeeping", now).unwrap();
        let year = fdb::create_folder(&conn, Some(books.id), "2026", now).unwrap();
        let other = fdb::create_folder(&conn, None, "Other", now).unwrap();
        let (f, _) = fdb::add_file(&conn, Some(year.id), "receipt.pdf", &content("ab"), OnExisting::Rename, None, now).unwrap();
        assert!(set(&conn, books.id, Some(7), now).unwrap().is_none());
        assert!(matches!(set(&conn, f.id, Some(7), now), Err(FilesError::NotAFolder)));
        let held = until(now, 7);

        // Not in the trash, the file nor any folder above it.
        for id in [f.id, year.id, books.id] {
            assert!(matches!(fdb::trash(&conn, id, now), Err(FilesError::Retained(u)) if u == held), "{id}");
        }
        // Not out of the folder; renaming and moving inside it are fine.
        assert!(matches!(fdb::rename_move(&conn, f.id, None, Some(Some(other.id)), now), Err(FilesError::Retained(_))));
        assert!(matches!(fdb::rename_move(&conn, f.id, None, Some(None), now), Err(FilesError::Retained(_))));
        assert!(matches!(fdb::rename_move(&conn, year.id, None, Some(None), now), Err(FilesError::Retained(_))));
        fdb::rename_move(&conn, f.id, Some("receipt-march.pdf"), None, now).unwrap();
        fdb::rename_move(&conn, f.id, None, Some(Some(books.id)), now).unwrap();
        fdb::rename_move(&conn, f.id, None, Some(Some(year.id)), now).unwrap();
        // Into a longer lock is fine, a shorter one is not.
        set(&conn, other.id, Some(10), now).unwrap();
        fdb::rename_move(&conn, year.id, None, Some(Some(other.id)), now).unwrap();
        set(&conn, other.id, Some(3), now).unwrap();
        assert!(matches!(check_move(&conn, year.id, Some(books.id), now), Ok(())));
        fdb::rename_move(&conn, year.id, None, Some(Some(books.id)), now).unwrap();
        assert!(matches!(fdb::rename_move(&conn, year.id, None, Some(Some(other.id)), now), Err(FilesError::Retained(_))));

        // New versions are added and the old ones stay, deleting them is skipped.
        let (_, v2) = fdb::add_version(&conn, f.id, &content("cd"), fdb::get(&conn, f.id).unwrap().current_version_id, false, None, now).unwrap();
        let old = f.current_version_id.unwrap();
        assert!(fdb::delete_versions(&conn, &[old]).unwrap().is_empty());
        assert_eq!(fdb::versions(&conn, f.id).unwrap().len(), 2);
        assert!(fdb::replace_all_versions(&conn, f.id, &content("ef"), "web", None, now).unwrap().is_none());
        assert_eq!(fdb::get(&conn, f.id).unwrap().current_version_id, Some(v2));
        assert_eq!(file_held(&conn, f.id, now).unwrap(), Some(held));
        // Scratch files desktop clients write are never held.
        let (ds, _) = fdb::add_file(&conn, Some(year.id), ".DS_Store", &content("01"), OnExisting::Rename, None, now).unwrap();
        fdb::trash(&conn, ds.id, now).unwrap();
        fdb::purge(&conn, &[ds.id]).unwrap();

        // A lock turned off frees them; it comes back with the files trashed.
        set(&conn, books.id, None, now).unwrap();
        fdb::trash(&conn, year.id, now).unwrap();
        set(&conn, books.id, Some(7), now).unwrap();
        assert!(matches!(fdb::purge(&conn, &[year.id]), Err(FilesError::Retained(_))));
        assert!(matches!(fdb::empty_trash(&conn, Some(&[year.id])), Err(FilesError::Retained(_))));
        // Emptying everything leaves what is held and empties the rest.
        let (loose, _) = fdb::add_file(&conn, None, "loose.txt", &content("23"), OnExisting::Rename, None, now).unwrap();
        fdb::trash(&conn, loose.id, now).unwrap();
        fdb::empty_trash(&conn, None).unwrap();
        let left: Vec<i64> = fdb::list_trash(&conn).unwrap().into_iter().map(|f| f.id).collect();
        assert_eq!(left, [year.id]);
        // Files added long ago are free again.
        conn.execute("UPDATE files SET created_at = ?1", [at(2000, 6, 1)]).unwrap();
        fdb::purge(&conn, &[year.id]).unwrap();
        // A folder deleted for good takes its setting along.
        fdb::trash(&conn, books.id, now).unwrap();
        fdb::purge(&conn, &[books.id]).unwrap();
        assert!(lock_of(&conn, books.id).unwrap().is_none());
    }

    #[test]
    fn the_hourly_maintenance_keeps_what_is_held() {
        let conn = open_test_db();
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("ab")).unwrap();
        let store = crate::store::Store::for_user(dir.path().to_str().unwrap(), None, "ab").unwrap();
        let now = crate::now();
        let books = fdb::create_folder(&conn, None, "Bookkeeping", now).unwrap();
        let (f, _) = fdb::add_file(&conn, Some(books.id), "a.pdf", &content("ab"), OnExisting::Rename, None, now).unwrap();
        let (g, _) = fdb::add_file(&conn, Some(books.id), "b.pdf", &content("cd"), OnExisting::Rename, None, now).unwrap();
        // Saves of one day ten days ago (the pruning keeps one) and a trashed file.
        let mut base = f.current_version_id;
        for sha in ["01", "23", "45", "67", "89"] {
            let (r, _) = fdb::add_version(&conn, f.id, &content(sha), base, false, None, now).unwrap();
            base = r.current_version_id;
        }
        fdb::trash(&conn, g.id, now - 60 * 86_400).unwrap();
        conn.execute("UPDATE file_versions SET created_at = ?1", [now - 10 * 86_400]).unwrap();
        set(&conn, books.id, Some(7), now).unwrap();
        let before = fdb::versions(&conn, f.id).unwrap().len();
        crate::maintain(&conn, &store, now).unwrap();
        assert_eq!(fdb::versions(&conn, f.id).unwrap().len(), before);
        assert!(fdb::get(&conn, g.id).is_ok(), "still in the trash");
        // Without the lock both go.
        set(&conn, books.id, None, now).unwrap();
        crate::maintain(&conn, &store, now).unwrap();
        assert!(fdb::versions(&conn, f.id).unwrap().len() < before);
        assert!(fdb::get(&conn, g.id).is_err());
    }

    #[test]
    fn locks_are_listed_and_unreadable_ones_hold_longest() {
        let conn = open_test_db();
        let now = crate::now();
        let a = fdb::create_folder(&conn, None, "Taxes", now).unwrap();
        let b = fdb::create_folder(&conn, Some(a.id), "2026", now).unwrap();
        set(&conn, b.id, Some(10), now).unwrap();
        conn.execute("INSERT INTO user_meta (key, value) VALUES (?1, 'garbled')", [format!("{META_PREFIX}{}", a.id)]).unwrap();
        let list = list(&conn).unwrap();
        assert_eq!(list.iter().map(|l| (l.path.as_str(), l.years)).collect::<Vec<_>>(), [("Taxes", MAX_YEARS), ("Taxes/2026", 10)]);
        // Other user_meta keys are not locks.
        conn.execute("INSERT INTO user_meta (key, value) VALUES ('files.retentionx', '1'), ('files.rest', '1')", []).unwrap();
        assert_eq!(locks(&conn).unwrap().len(), 2);
        let mut holds = Holds::load(&conn).unwrap();
        assert_eq!(holds.years_at(&conn, Some(b.id)).unwrap(), MAX_YEARS);
        assert_eq!(holds.years_at(&conn, None).unwrap(), 0);
    }
}
