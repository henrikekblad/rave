//! The import jobs and their ledger in the user's database (V149):
//! `files_import_jobs` and `files_import_items`.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use rave_db::{DbContext, DbError};


pub mod kind {
    pub const DRIVE: &str = "drive";
    pub const TAKEOUT: &str = "takeout";
    pub const PAPERLESS: &str = "paperless";
}

pub mod state {
    pub const RUNNING: &str = "running";
    /// By the user; Resume goes on where it stood.
    pub const STOPPED: &str = "stopped";
    pub const DONE: &str = "done";
    /// Cannot go on by itself (`last_error_code` says why); Resume tries again.
    pub const ERROR: &str = "error";
}

pub mod phase {
    pub const LIST: &str = "list";
    pub const FILES: &str = "files";
}

/// What became of one item.
pub mod item {
    pub const PENDING: &str = "pending";
    pub const DONE: &str = "done";
    pub const SKIPPED: &str = "skipped";
    pub const FAILED: &str = "failed";
    /// Shared with me, not chosen.
    pub const LEFT_OUT: &str = "left_out";
}

pub const FOLDER: &str = "folder";
pub const FILE: &str = "file";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Job {
    pub id: i64,
    pub kind: String,
    pub source: String,
    pub google_account_id: Option<i64>,
    pub account_email: Option<String>,
    pub archive_name: Option<String>,
    pub archive_size: Option<u64>,
    pub shared: bool,
    pub state: String,
    pub phase: String,
    pub page_token: Option<String>,
    pub drive_root: Option<String>,
    pub run: i64,
    pub root_id: Option<i64>,
    pub shared_root_id: Option<i64>,
    pub root_name: Option<String>,
    pub shared_name: Option<String>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub updated_at: i64,
    pub wait_until: Option<i64>,
    pub wait_reason: Option<String>,
    pub last_error: Option<String>,
    pub last_error_code: Option<String>,
    pub shared_left_out: i64,
    /// paperless: the server's address.
    pub source_url: Option<String>,
    /// paperless: the choices (JSON).
    pub options: String,
    /// paperless: the sealed API token (never shown).
    pub token_enc: Option<Vec<u8>>,
    /// paperless: the report (JSON).
    pub report: Option<String>,
    pub dry_run: bool,
}

const JOB_COLS: &str = "id, kind, source, google_account_id, account_email, archive_name, archive_size, shared, state, phase,
    page_token, drive_root, run, root_id, shared_root_id, root_name, shared_name, created_at, started_at, finished_at, updated_at, wait_until,
    wait_reason, last_error, last_error_code, shared_left_out, source_url, options, token_enc, report, dry_run";

fn job_row(r: &rusqlite::Row) -> rusqlite::Result<Job> {
    Ok(Job {
        id: r.get(0)?,
        kind: r.get(1)?,
        source: r.get(2)?,
        google_account_id: r.get(3)?,
        account_email: r.get(4)?,
        archive_name: r.get(5)?,
        archive_size: r.get::<_, Option<i64>>(6)?.map(|s| s.max(0) as u64),
        shared: r.get::<_, i64>(7)? != 0,
        state: r.get(8)?,
        phase: r.get(9)?,
        page_token: r.get(10)?,
        drive_root: r.get(11)?,
        run: r.get(12)?,
        root_id: r.get(13)?,
        shared_root_id: r.get(14)?,
        root_name: r.get(15)?,
        shared_name: r.get(16)?,
        created_at: r.get(17)?,
        started_at: r.get(18)?,
        finished_at: r.get(19)?,
        updated_at: r.get(20)?,
        wait_until: r.get(21)?,
        wait_reason: r.get(22)?,
        last_error: r.get(23)?,
        last_error_code: r.get(24)?,
        shared_left_out: r.get(25)?,
        source_url: r.get(26)?,
        options: r.get(27)?,
        token_enc: r.get(28)?,
        report: r.get(29)?,
        dry_run: r.get::<_, i64>(30)? != 0,
    })
}

pub fn job(conn: &Connection, id: i64) -> Result<Option<Job>, DbError> {
    conn.query_row(&format!("SELECT {JOB_COLS} FROM files_import_jobs WHERE id = ?1"), [id], job_row).optional().context("Files import")
}

pub fn jobs(conn: &Connection) -> Result<Vec<Job>, DbError> {
    let mut st = conn.prepare(&format!("SELECT {JOB_COLS} FROM files_import_jobs ORDER BY id DESC")).context("Files import")?;
    st.query_map([], job_row).context("Files import")?.collect::<rusqlite::Result<_>>().context("Files import")
}

pub fn drive_job(conn: &Connection, source: &str) -> Result<Option<Job>, DbError> {
    conn.query_row(&format!("SELECT {JOB_COLS} FROM files_import_jobs WHERE kind = 'drive' AND source = ?1"), [source], job_row)
        .optional()
        .context("Files import")
}

/// The running job, if any (one at a time per user).
pub fn running(conn: &Connection) -> Result<Option<i64>, DbError> {
    conn.query_row("SELECT id FROM files_import_jobs WHERE state = 'running' LIMIT 1", [], |r| r.get(0)).optional().context("Files import")
}

/// The source key of a Google account's Drive.
pub fn drive_source(email: &str) -> String {
    format!("gdrive:{}", email.trim().to_lowercase())
}

/// Start (or run again) a Google account's Drive import; `None` when
/// another import is running. A finished one starts a new run: the Drive is
/// listed again from the top.
pub fn start_drive(conn: &Connection, account: i64, email: &str, shared: bool, names: (&str, &str), now: i64) -> Result<Option<Job>, DbError> {
    rave_db::write_atomic(conn, |c| {
        let source = drive_source(email);
        let existing = drive_job(c, &source)?;
        if running(c)?.is_some_and(|r| existing.as_ref().is_none_or(|j| j.id != r)) {
            return Ok(None);
        }
        let id = match existing {
            Some(j) => {
                // A finished run lists again; a stopped or failed one goes
                // on where it was (a page token Google no longer takes
                // starts the listing over, `drive::list_all`).
                let again = j.state == state::DONE;
                c.execute(
                    "UPDATE files_import_jobs SET state = 'running', google_account_id = ?2, shared = ?3,
                       phase = CASE WHEN ?4 THEN 'list' ELSE phase END,
                       page_token = CASE WHEN ?4 THEN NULL ELSE page_token END,
                       run = CASE WHEN ?4 THEN run + 1 ELSE run END,
                       shared_left_out = CASE WHEN ?4 THEN 0 ELSE shared_left_out END,
                       started_at = CASE WHEN ?4 THEN ?5 ELSE COALESCE(started_at, ?5) END,
                       finished_at = NULL, wait_until = NULL, wait_reason = NULL, last_error = NULL, last_error_code = NULL,
                       root_name = ?6, shared_name = ?7, updated_at = ?5
                     WHERE id = ?1",
                    params![j.id, account, shared, again, now, names.0, names.1],
                )
                .context("Files import")?;
                // Shared with me now chosen: what was left out is brought.
                if shared {
                    c.execute("UPDATE files_import_items SET state = 'pending' WHERE job_id = ?1 AND state = 'left_out'", [j.id]).context("Files import")?;
                }
                j.id
            }
            None => {
                c.execute(
                    "INSERT INTO files_import_jobs (kind, source, google_account_id, account_email, shared, state, phase, run, root_name, shared_name,
                       created_at, started_at, updated_at)
                     VALUES ('drive', ?1, ?2, ?3, ?4, 'running', 'list', 1, ?6, ?7, ?5, ?5, ?5)",
                    params![source, account, email, shared, now, names.0, names.1],
                )
                .context("Files import")?;
                c.last_insert_rowid()
            }
        };
        job(c, id)
    })
}

/// A new Takeout job for an archive being uploaded (`None`: another import runs).
pub fn create_takeout(conn: &Connection, name: &str, root_name: &str, now: i64) -> Result<Option<i64>, DbError> {
    rave_db::write_atomic(conn, |c| {
        if running(c)?.is_some() {
            return Ok(None);
        }
        c.execute(
            "INSERT INTO files_import_jobs (kind, source, archive_name, state, phase, run, root_name, created_at, started_at, updated_at)
             VALUES ('takeout', 'takeout', ?1, 'running', 'list', 1, ?3, ?2, ?2, ?2)",
            params![name, now, root_name],
        )
        .context("Files import")?;
        Ok(Some(c.last_insert_rowid()))
    })
}

/// A Paperless-ngx import as the browser starts it.
#[derive(Debug, Clone)]
pub struct PaperlessStart {
    /// `paperless:<address>`.
    pub source: String,
    pub url: String,
    pub token_enc: Vec<u8>,
    /// JSON of the choices.
    pub options: String,
    /// The folder the user chose (`None`: a new one named `root_name` at the top).
    pub root_id: Option<i64>,
    pub root_name: String,
    pub dry_run: bool,
    /// An import run again without a folder chosen: its folder stays the
    /// one of the earlier runs (`root_id`/`root_name` above are then not used).
    pub keep_root: bool,
}

/// The (not dry run) import of a Paperless server, if any.
pub fn paperless_job(conn: &Connection, source: &str) -> Result<Option<Job>, DbError> {
    conn.query_row(&format!("SELECT {JOB_COLS} FROM files_import_jobs WHERE kind = 'paperless' AND dry_run = 0 AND source = ?1"), [source], job_row)
        .optional()
        .context("Files import")
}

/// Start a Paperless import, or a dry run (`None` when another import
/// runs). An import of a server imported before is that job run again: it
/// lists the documents again and brings those it has not brought (its
/// ledger stays). Earlier dry runs of the server go.
pub fn start_paperless(conn: &Connection, p: &PaperlessStart, now: i64) -> Result<Option<Job>, DbError> {
    rave_db::write_atomic(conn, |c| {
        if running(c)?.is_some() {
            return Ok(None);
        }
        c.execute("DELETE FROM files_import_jobs WHERE kind = 'paperless' AND dry_run = 1 AND source = ?1", [&p.source]).context("Files import")?;
        let existing = if p.dry_run { None } else { paperless_job(c, &p.source)? };
        let id = match existing {
            Some(j) => {
                c.execute(
                    "UPDATE files_import_jobs SET state = 'running', phase = 'list', page_token = NULL, run = run + 1, source_url = ?2,
                       token_enc = ?3, options = ?4, root_id = CASE WHEN ?8 THEN root_id ELSE ?5 END,
                       root_name = CASE WHEN ?8 AND root_name IS NOT NULL THEN root_name ELSE ?6 END, report = NULL, started_at = ?7, finished_at = NULL,
                       wait_until = NULL, wait_reason = NULL, last_error = NULL, last_error_code = NULL, updated_at = ?7
                     WHERE id = ?1",
                    // What earlier runs made stays known (`super::Made`).
                    params![j.id, p.url, p.token_enc, super::with_made(&p.options, &super::made_of(&j.options)), p.root_id, p.root_name, now, p.keep_root],
                )
                .context("Files import")?;
                j.id
            }
            None => {
                c.execute(
                    "INSERT INTO files_import_jobs (kind, source, source_url, token_enc, options, root_id, root_name, dry_run, state, phase, run,
                       created_at, started_at, updated_at)
                     VALUES ('paperless', ?1, ?2, ?3, ?4, ?5, ?6, ?7, 'running', 'list', 1, ?8, ?8, ?8)",
                    params![p.source, p.url, p.token_enc, p.options, p.root_id, p.root_name, p.dry_run, now],
                )
                .context("Files import")?;
                c.last_insert_rowid()
            }
        };
        job(c, id)
    })
}

pub fn set_options(conn: &Connection, id: i64, options: &str) -> Result<(), DbError> {
    conn.execute("UPDATE files_import_jobs SET options = ?2 WHERE id = ?1", params![id, options]).context("Files import")?;
    Ok(())
}

pub fn set_report(conn: &Connection, id: i64, report: &str) -> Result<(), DbError> {
    conn.execute("UPDATE files_import_jobs SET report = ?2 WHERE id = ?1", params![id, report]).context("Files import")?;
    Ok(())
}

/// How long a stopped or failed import keeps its Paperless token (seconds).
pub const TOKEN_KEEP_SECS: i64 = 7 * 24 * 3600;

/// Forget the Paperless tokens of imports stopped or failed more than
/// [`TOKEN_KEEP_SECS`] ago: going on then needs the token again.
pub fn expire_tokens(conn: &Connection, now: i64) -> Result<usize, DbError> {
    conn.execute(
        "UPDATE files_import_jobs SET token_enc = NULL WHERE token_enc IS NOT NULL AND state IN ('stopped', 'error') AND updated_at < ?1",
        [now - TOKEN_KEEP_SECS],
    )
    .context("Files import")
}

/// Forget a job's Paperless token (the server refused it).
pub fn clear_token(conn: &Connection, id: i64) -> Result<(), DbError> {
    conn.execute("UPDATE files_import_jobs SET token_enc = NULL WHERE id = ?1", [id]).context("Files import")?;
    Ok(())
}

/// Resume a stopped (or failed) job; `false` when another one runs.
pub fn resume(conn: &Connection, id: i64, now: i64) -> Result<bool, DbError> {
    rave_db::write_atomic(conn, |c| {
        if running(c)?.is_some_and(|r| r != id) {
            return Ok(false);
        }
        c.execute(
            "UPDATE files_import_jobs SET state = 'running', finished_at = NULL, wait_until = NULL, wait_reason = NULL,
               last_error = NULL, last_error_code = NULL, updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )
        .context("Files import")?;
        Ok(true)
    })
}

pub fn set_state(conn: &Connection, id: i64, st: &str, now: i64) -> Result<(), DbError> {
    let finished = matches!(st, state::DONE | state::ERROR);
    // A Paperless token is not kept once the job is done.
    conn.execute(
        "UPDATE files_import_jobs SET state = ?2, updated_at = ?3, finished_at = CASE WHEN ?4 THEN ?3 ELSE finished_at END,
           wait_until = NULL, wait_reason = NULL, token_enc = CASE WHEN ?2 = 'done' THEN NULL ELSE token_enc END WHERE id = ?1",
        params![id, st, now, finished],
    )
    .context("Files import")?;
    Ok(())
}

/// Stop a running job (what was imported stays).
pub fn stop(conn: &Connection, id: i64, now: i64) -> Result<(), DbError> {
    conn.execute("UPDATE files_import_jobs SET state = 'stopped', wait_until = NULL, wait_reason = NULL, updated_at = ?2 WHERE id = ?1 AND state = 'running'", params![id, now])
        .context("Files import")?;
    Ok(())
}

pub fn set_error(conn: &Connection, id: i64, error: Option<(&str, &str)>, now: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE files_import_jobs SET last_error_code = ?2, last_error = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, error.map(|e| e.0), error.map(|e| e.1), now],
    )
    .context("Files import")?;
    Ok(())
}

pub fn set_wait(conn: &Connection, id: i64, until: Option<i64>, reason: Option<&str>, now: i64) -> Result<(), DbError> {
    conn.execute("UPDATE files_import_jobs SET wait_until = ?2, wait_reason = ?3, updated_at = ?4 WHERE id = ?1", params![id, until, reason, now])
        .context("Files import")?;
    Ok(())
}

pub fn set_listing(conn: &Connection, id: i64, page_token: Option<&str>, drive_root: Option<&str>, now: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE files_import_jobs SET page_token = ?2, drive_root = COALESCE(?3, drive_root), updated_at = ?4 WHERE id = ?1",
        params![id, page_token, drive_root, now],
    )
    .context("Files import")?;
    Ok(())
}

pub fn set_phase(conn: &Connection, id: i64, ph: &str, now: i64) -> Result<(), DbError> {
    conn.execute("UPDATE files_import_jobs SET phase = ?2, updated_at = ?3 WHERE id = ?1", params![id, ph, now]).context("Files import")?;
    Ok(())
}

pub fn set_archive_size(conn: &Connection, id: i64, size: u64) -> Result<(), DbError> {
    conn.execute("UPDATE files_import_jobs SET archive_size = ?2 WHERE id = ?1", params![id, size as i64]).context("Files import")?;
    Ok(())
}

pub fn set_shared_left_out(conn: &Connection, id: i64, n: i64) -> Result<(), DbError> {
    conn.execute("UPDATE files_import_jobs SET shared_left_out = ?2 WHERE id = ?1", params![id, n]).context("Files import")?;
    Ok(())
}

pub fn delete_job(conn: &Connection, id: i64) -> Result<bool, DbError> {
    Ok(conn.execute("DELETE FROM files_import_jobs WHERE id = ?1 AND state <> 'running'", [id]).context("Files import")? > 0)
}

// ---------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub item_id: String,
    pub kind: String,
    pub name: String,
    pub parent_item: Option<String>,
    pub mime: String,
    pub size: Option<u64>,
    pub md5: Option<String>,
    pub modified: Option<String>,
    pub modified_at: Option<i64>,
    pub shared: bool,
    pub state: String,
    pub reason: Option<String>,
    pub tries: i64,
    pub local_id: Option<i64>,
    pub local_version_id: Option<i64>,
    pub imported_modified: Option<String>,
    pub imported_md5: Option<String>,
}

const ITEM_COLS: &str = "item_id, kind, name, parent_item, mime, size, md5, modified, modified_at, shared, state, reason, tries,
    local_id, local_version_id, imported_modified, imported_md5";

fn item_row(r: &rusqlite::Row) -> rusqlite::Result<Item> {
    Ok(Item {
        item_id: r.get(0)?,
        kind: r.get(1)?,
        name: r.get(2)?,
        parent_item: r.get(3)?,
        mime: r.get(4)?,
        size: r.get::<_, Option<i64>>(5)?.map(|s| s.max(0) as u64),
        md5: r.get(6)?,
        modified: r.get(7)?,
        modified_at: r.get(8)?,
        shared: r.get::<_, i64>(9)? != 0,
        state: r.get(10)?,
        reason: r.get(11)?,
        tries: r.get(12)?,
        local_id: r.get(13)?,
        local_version_id: r.get(14)?,
        imported_modified: r.get(15)?,
        imported_md5: r.get(16)?,
    })
}

/// What a listing found of one item.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listed {
    pub item_id: String,
    pub kind: &'static str,
    pub name: String,
    pub parent_item: Option<String>,
    pub mime: String,
    pub size: Option<u64>,
    pub md5: Option<String>,
    pub modified: Option<String>,
    pub modified_at: Option<i64>,
}

/// Record what a listing page found. New items are pending; one seen
/// before is pending again when it changed at the source since it was last
/// listed, or when it failed; the rest keeps its result.
pub fn upsert_listed(conn: &Connection, job: i64, run: i64, items: &[Listed], now: i64) -> Result<(), DbError> {
    rave_db::write_atomic(conn, |c| {
        let mut get = c.prepare("SELECT modified, md5, state FROM files_import_items WHERE job_id = ?1 AND item_id = ?2").context("Files import")?;
        for it in items {
            let old: Option<(Option<String>, Option<String>, String)> =
                get.query_row(params![job, it.item_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().context("Files import")?;
            match old {
                None => {
                    c.execute(
                        "INSERT INTO files_import_items (job_id, item_id, kind, name, parent_item, mime, size, md5, modified, modified_at, seen_run, state, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'pending', ?12)",
                        params![job, it.item_id, it.kind, it.name, it.parent_item, it.mime, it.size.map(|s| s as i64), it.md5, it.modified, it.modified_at, run, now],
                    )
                    .context("Files import")?;
                }
                Some((modified, md5, st)) => {
                    let changed = modified != it.modified || md5 != it.md5;
                    // Folders follow their new name and place when they are made again.
                    let again = st == item::FAILED || (changed && it.kind == FILE && st != item::LEFT_OUT);
                    c.execute(
                        "UPDATE files_import_items SET kind = ?3, name = ?4, parent_item = ?5, mime = ?6, size = ?7, md5 = ?8, modified = ?9,
                           modified_at = ?10, seen_run = ?11, state = CASE WHEN ?12 THEN 'pending' ELSE state END,
                           tries = CASE WHEN ?12 THEN 0 ELSE tries END, updated_at = ?13
                         WHERE job_id = ?1 AND item_id = ?2",
                        params![job, it.item_id, it.kind, it.name, it.parent_item, it.mime, it.size.map(|s| s as i64), it.md5, it.modified, it.modified_at, run, again, now],
                    )
                    .context("Files import")?;
                }
            }
        }
        Ok(())
    })
}

/// Every item listed in this run, folders and files (for the tree).
pub fn listed(conn: &Connection, job: i64, run: i64) -> Result<Vec<Item>, DbError> {
    let mut st = conn.prepare(&format!("SELECT {ITEM_COLS} FROM files_import_items WHERE job_id = ?1 AND seen_run = ?2")).context("Files import")?;
    st.query_map(params![job, run], item_row).context("Files import")?.collect::<rusqlite::Result<_>>().context("Files import")
}

pub fn items_of_kind(conn: &Connection, job: i64, kind: &str) -> Result<Vec<Item>, DbError> {
    let mut st = conn.prepare(&format!("SELECT {ITEM_COLS} FROM files_import_items WHERE job_id = ?1 AND kind = ?2 ORDER BY rowid")).context("Files import")?;
    st.query_map(params![job, kind], item_row).context("Files import")?.collect::<rusqlite::Result<_>>().context("Files import")
}

/// The next pending files, in the order they were listed.
pub fn pending_files(conn: &Connection, job: i64, limit: u32) -> Result<Vec<Item>, DbError> {
    let mut st = conn
        .prepare(&format!("SELECT {ITEM_COLS} FROM files_import_items WHERE job_id = ?1 AND kind = 'file' AND state = 'pending' ORDER BY rowid LIMIT ?2"))
        .context("Files import")?;
    st.query_map(params![job, limit], item_row).context("Files import")?.collect::<rusqlite::Result<_>>().context("Files import")
}

#[cfg(any(test, feature = "test-support"))]
pub fn get_item(conn: &Connection, job: i64, item_id: &str) -> Result<Option<Item>, DbError> {
    conn.query_row(&format!("SELECT {ITEM_COLS} FROM files_import_items WHERE job_id = ?1 AND item_id = ?2"), params![job, item_id], item_row)
        .optional()
        .context("Files import")
}

/// Mark items shared (outside My Drive) or not, and leave out the shared
/// ones that were not chosen. Returns how many are left out.
pub fn mark_shared(conn: &Connection, job: i64, shared: &[String], keep_shared: bool) -> Result<i64, DbError> {
    rave_db::write_atomic(conn, |c| {
        c.execute("UPDATE files_import_items SET shared = 0 WHERE job_id = ?1", [job]).context("Files import")?;
        let mut st = c.prepare("UPDATE files_import_items SET shared = 1 WHERE job_id = ?1 AND item_id = ?2").context("Files import")?;
        for id in shared {
            st.execute(params![job, id]).context("Files import")?;
        }
        if !keep_shared {
            c.execute("UPDATE files_import_items SET state = 'left_out' WHERE job_id = ?1 AND shared = 1 AND state = 'pending'", [job]).context("Files import")?;
        }
        c.query_row("SELECT COUNT(*) FROM files_import_items WHERE job_id = ?1 AND state = 'left_out'", [job], |r| r.get(0)).context("Files import")
    })
}

/// The result of one item.
#[derive(Debug, Clone, Default)]
pub struct Settle {
    pub state: &'static str,
    pub reason: Option<String>,
    pub local_id: Option<i64>,
    pub local_version_id: Option<i64>,
    /// Imported: what of the source this is (`modified`, `md5`).
    pub imported: Option<(Option<String>, Option<String>)>,
    pub bytes: u64,
}

pub fn settle(conn: &Connection, job: i64, item_id: &str, s: &Settle, now: i64) -> Result<(), DbError> {
    let (im, imd5) = s.imported.clone().unzip();
    conn.execute(
        "UPDATE files_import_items SET state = ?3, reason = ?4, local_id = COALESCE(?5, local_id),
           local_version_id = COALESCE(?6, local_version_id),
           imported_modified = CASE WHEN ?7 THEN ?8 ELSE imported_modified END,
           imported_md5 = CASE WHEN ?7 THEN ?9 ELSE imported_md5 END,
           bytes = bytes + ?10, updated_at = ?11
         WHERE job_id = ?1 AND item_id = ?2",
        params![job, item_id, s.state, s.reason, s.local_id, s.local_version_id, s.imported.is_some(), im.flatten(), imd5.flatten(), s.bytes as i64, now],
    )
    .context("Files import")?;
    Ok(())
}

/// One more failed try of an item; returns the tries so far.
pub fn add_try(conn: &Connection, job: i64, item_id: &str) -> Result<i64, DbError> {
    conn.execute("UPDATE files_import_items SET tries = tries + 1 WHERE job_id = ?1 AND item_id = ?2", params![job, item_id]).context("Files import")?;
    conn.query_row("SELECT tries FROM files_import_items WHERE job_id = ?1 AND item_id = ?2", params![job, item_id], |r| r.get(0)).context("Files import")
}

/// A file with this name and fingerprint brought by another Takeout
/// archive, still in Files: its id.
pub fn takeout_twin(conn: &Connection, job: i64, item_id: &str, fingerprint: &str) -> Result<Option<i64>, DbError> {
    conn.query_row(
        "SELECT i.local_id FROM files_import_items i JOIN files_import_jobs j ON j.id = i.job_id
           JOIN files f ON f.id = i.local_id AND f.trashed_at IS NULL
         WHERE j.kind = 'takeout' AND i.job_id <> ?1 AND i.item_id = ?2 AND i.md5 = ?3 AND i.state = 'done' LIMIT 1",
        params![job, item_id, fingerprint],
        |r| r.get(0),
    )
    .optional()
    .context("Files import")
}

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct ImportCounts {
    /// Files found (folders not counted), left-out ones not counted.
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub files: i64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub folders: i64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub done: i64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub pending: i64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub skipped: i64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub failed: i64,
    /// Bytes written into Files.
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub bytes: i64,
    /// Bytes still to bring, as far as the source said (Google Docs have no size).
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub bytes_pending: i64,
}

pub fn counts(conn: &Connection, job: i64) -> Result<ImportCounts, DbError> {
    conn.query_row(
        "SELECT
           COALESCE(SUM(kind = 'file' AND state <> 'left_out'), 0),
           COALESCE(SUM(kind = 'folder' AND state <> 'left_out'), 0),
           COALESCE(SUM(kind = 'file' AND state = 'done'), 0),
           COALESCE(SUM(kind = 'file' AND state = 'pending'), 0),
           COALESCE(SUM(kind = 'file' AND state = 'skipped'), 0),
           COALESCE(SUM(kind = 'file' AND state = 'failed'), 0),
           COALESCE(SUM(bytes), 0),
           COALESCE(SUM(CASE WHEN kind = 'file' AND state = 'pending' THEN COALESCE(size, 0) END), 0)
         FROM files_import_items WHERE job_id = ?1",
        [job],
        |r| {
            Ok(ImportCounts {
                files: r.get(0)?,
                folders: r.get(1)?,
                done: r.get(2)?,
                pending: r.get(3)?,
                skipped: r.get(4)?,
                failed: r.get(5)?,
                bytes: r.get(6)?,
                bytes_pending: r.get(7)?,
            })
        },
    )
    .context("Files import")
}

/// Skipped and failed items by reason (failed ones under `failed`).
pub fn reasons(conn: &Connection, job: i64) -> Result<HashMap<String, i64>, DbError> {
    let mut st = conn
        .prepare(
            "SELECT CASE WHEN state = 'failed' THEN 'failed' ELSE COALESCE(reason, 'unsupported') END, COUNT(*)
             FROM files_import_items WHERE job_id = ?1 AND kind = 'file' AND state IN ('skipped', 'failed') GROUP BY 1",
        )
        .context("Files import")?;
    st.query_map([job], |r| Ok((r.get(0)?, r.get(1)?))).context("Files import")?.collect::<rusqlite::Result<_>>().context("Files import")
}

/// The latest skipped or failed files: name, state, reason.
pub fn not_imported(conn: &Connection, job: i64, limit: u32) -> Result<Vec<(String, String, String)>, DbError> {
    let mut st = conn
        .prepare(
            "SELECT name, state, COALESCE(reason, '') FROM files_import_items
             WHERE job_id = ?1 AND kind = 'file' AND state IN ('skipped', 'failed') ORDER BY updated_at DESC, rowid DESC LIMIT ?2",
        )
        .context("Files import")?;
    st.query_map(params![job, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).context("Files import")?.collect::<rusqlite::Result<_>>().context("Files import")
}
