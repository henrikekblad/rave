//! Background tag jobs (`tag_jobs`, V078): merging tags, archiving a folder
//! as tags, restoring a tag as a folder. The runner is `crate::tag_jobs`;
//! this is where a job and its progress are kept, so it survives a restart
//! and the client can poll it.

use rusqlite::{params, Connection, OptionalExtension};
use rave_db::{DbContext, DbResult};
use serde::{Deserialize, Serialize};

/// Messages listed as left in place, at most (the count goes on).
pub const MAX_LISTED_FAILURES: usize = 50;

pub mod state {
    pub const RUNNING: &str = "running";
    pub const DONE: &str = "done";
    pub const FAILED: &str = "failed";
    pub const CANCELLED: &str = "cancelled";
}

/// A message (or folder, without `uid`) a job had to leave as it was.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct JobFailure {
    pub folder: String,
    pub uid: Option<u32>,
    pub error: String,
}

/// A job as the client sees it.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct TagJob {
    pub id: String,
    /// `archive_folder` | `merge` | `restore` | `bulk:<action>` (see `crate::bulk_jobs`)
    pub kind: String,
    /// `running` | `done` | `failed` | `cancelled`
    pub state: String,
    /// The folder or tag the job is about.
    pub title: String,
    /// Messages to do (an estimate until each folder is reached).
    pub total: u32,
    pub done: u32,
    /// Messages left in place.
    pub failed: u32,
    /// The folder being worked on.
    pub current: Option<String>,
    /// Why the job stopped (`failed`); it can be resumed.
    pub error: Option<String>,
    pub failures: Vec<JobFailure>,
    pub cancel_requested: bool,
    pub created_at: String,
    pub finished_at: Option<String>,
    /// A bulk move that has ended and can be moved back (`POST /api/tag-jobs/{id}/undo`).
    pub undoable: bool,
    /// A bulk move: messages its undo would move back, of `moved`. Fewer
    /// when the server did not say where some of them went (no COPYUID).
    pub undo_count: u32,
    /// A bulk move: messages it moved.
    pub moved: u32,
}

/// A job with its plan (JSON, see `crate::tag_jobs::JobPlan`).
pub struct JobRow {
    pub job: TagJob,
    pub plan: String,
}

const COLUMNS: &str = "id, kind, state, title, total, done, failed, current, error, failures, cancel_requested, created_at, finished_at, plan";

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<JobRow> {
    let failures: String = row.get(9)?;
    let (kind, job_state, plan): (String, String, String) = (row.get(1)?, row.get(2)?, row.get(13)?);
    // A failed job can still resume: no undo before it has ended for good.
    let undo = crate::bulk_jobs::plan_undo(&kind, &plan);
    let undoable = (job_state == state::DONE || job_state == state::CANCELLED) && undo.undoable;
    Ok(JobRow {
        job: TagJob {
            id: row.get(0)?,
            kind: row.get(1)?,
            state: row.get(2)?,
            title: row.get(3)?,
            total: row.get(4)?,
            done: row.get(5)?,
            failed: row.get(6)?,
            current: row.get(7)?,
            error: row.get(8)?,
            failures: serde_json::from_str(&failures).unwrap_or_default(),
            cancel_requested: row.get::<_, i64>(10)? != 0,
            created_at: row.get(11)?,
            finished_at: row.get(12)?,
            undoable,
            undo_count: undo.count,
            moved: undo.moved,
        },
        plan: row.get(13)?,
    })
}

pub fn insert_job(conn: &Connection, id: &str, kind: &str, title: &str, plan: &str, total: u32) -> DbResult<()> {
    conn.execute(
        "INSERT INTO tag_jobs (id, kind, title, plan, total) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, kind, title, plan, total],
    )
    .context("Failed to create tag job")?;
    Ok(())
}

pub fn get_job(conn: &Connection, id: &str) -> DbResult<Option<JobRow>> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM tag_jobs WHERE id = ?1"), params![id], read_row)
        .optional()
        .context("Failed to read tag job")
}

/// Kinds of job kept here that run on their own, apart from the tag and bulk
/// jobs (a mail import, `crate::fetch::mail_import`, takes hours; *Make
/// searchable* in Files, `crate::files::searchable_job`): left out
/// of [`running_job`] and [`list_jobs`].
pub const SEPARATE_KINDS: &[&str] = &["mail_import", crate::files::searchable_job::KIND];

/// The tag or bulk job still running (or cut short by a restart), if any.
pub fn running_job(conn: &Connection) -> DbResult<Option<String>> {
    conn.query_row(
        "SELECT id FROM tag_jobs WHERE state = 'running' AND kind NOT IN (SELECT value FROM json_each(?1)) ORDER BY created_at LIMIT 1",
        [separate_kinds()],
        |row| row.get(0),
    )
    .optional()
    .context("Failed to read tag jobs")
}

fn separate_kinds() -> String {
    serde_json::to_string(SEPARATE_KINDS).unwrap_or_default()
}

/// The job of `kind` still running (or cut short by a restart), if any.
pub fn running_of_kind(conn: &Connection, kind: &str) -> DbResult<Option<String>> {
    conn.query_row("SELECT id FROM tag_jobs WHERE state = 'running' AND kind = ?1 ORDER BY created_at LIMIT 1", [kind], |row| row.get(0))
        .optional()
        .context("Failed to read tag jobs")
}

/// Every job of `kind` with its plan, newest first.
pub fn rows_of_kind(conn: &Connection, kind: &str) -> DbResult<Vec<JobRow>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM tag_jobs WHERE kind = ?1 ORDER BY created_at DESC, rowid DESC"))?;
    let rows = stmt.query_map([kind], read_row)?;
    rows.collect::<Result<_, _>>().context("Failed to read tag jobs")
}

/// The jobs of `kind` (as [`rows_of_kind`], at most 50).
pub fn list_of_kind(conn: &Connection, kind: &str) -> DbResult<Vec<JobRow>> {
    Ok(rows_of_kind(conn, kind)?.into_iter().take(50).collect())
}

/// Running jobs and those that ended in the last week, newest first.
pub fn list_jobs(conn: &Connection) -> DbResult<Vec<TagJob>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM tag_jobs
             WHERE (state = 'running' OR finished_at IS NULL OR finished_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-7 days'))
               AND kind NOT IN (SELECT value FROM json_each(?1))
             ORDER BY created_at DESC LIMIT 20"
    ))?;
    let rows = stmt.query_map([separate_kinds()], read_row)?;
    rows.map(|r| r.map(|r| r.job)).collect::<Result<_, _>>().context("Failed to read tag jobs")
}

pub fn save_plan(conn: &Connection, id: &str, plan: &str) -> DbResult<()> {
    conn.execute(
        "UPDATE tag_jobs SET plan = ?1, updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?2",
        params![plan, id],
    )
    .context("Failed to save tag job")?;
    Ok(())
}

/// Count progress: `done` and `failed` more messages, `total` changed by
/// `total_delta`, the folder worked on, and failures to list.
pub fn add_progress(
    conn: &Connection,
    id: &str,
    done: u32,
    total_delta: i64,
    current: Option<&str>,
    failures: &[JobFailure],
) -> DbResult<()> {
    let listed: String = conn
        .query_row("SELECT failures FROM tag_jobs WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .context("Failed to read tag job")?
        .unwrap_or_else(|| "[]".into());
    let mut list: Vec<JobFailure> = serde_json::from_str(&listed).unwrap_or_default();
    let room = MAX_LISTED_FAILURES.saturating_sub(list.len());
    list.extend(failures.iter().take(room).cloned());
    let list = serde_json::to_string(&list)?;
    conn.execute(
        "UPDATE tag_jobs SET done = done + ?1, failed = failed + ?2, total = MAX(0, total + ?3),
             current = COALESCE(?4, current), failures = ?5, updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?6",
        params![done, failures.len() as u32, total_delta, current, list, id],
    )
    .context("Failed to save tag job progress")?;
    // The total is an estimate: never below what was counted.
    conn.execute("UPDATE tag_jobs SET total = done + failed WHERE id = ?1 AND total < done + failed", params![id])
        .context("Failed to save tag job progress")?;
    Ok(())
}

/// End a job (`done`, `failed` with the reason, `cancelled`), or put a failed
/// one back to `running` (resume).
pub fn set_state(conn: &Connection, id: &str, new_state: &str, error: Option<&str>) -> DbResult<()> {
    let finished = new_state != state::RUNNING;
    conn.execute(
        "UPDATE tag_jobs SET state = ?1, error = ?2, cancel_requested = CASE WHEN ?1 = 'running' THEN 0 ELSE cancel_requested END,
             current = CASE WHEN ?3 THEN NULL ELSE current END,
             finished_at = CASE WHEN ?3 THEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now') ELSE NULL END,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?4",
        params![new_state, error, finished, id],
    )
    .context("Failed to update tag job")?;
    Ok(())
}

/// Ask a running job to stop after the batch it is on. A failed job is
/// cancelled at once. False when there is no such job still going.
pub fn request_cancel(conn: &Connection, id: &str) -> DbResult<bool> {
    let n = conn
        .execute("UPDATE tag_jobs SET cancel_requested = 1 WHERE id = ?1 AND state = 'running'", params![id])
        .context("Failed to cancel tag job")?;
    if n > 0 {
        return Ok(true);
    }
    let n = conn
        .execute(
            "UPDATE tag_jobs SET state = 'cancelled', finished_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1 AND state = 'failed'",
            params![id],
        )
        .context("Failed to cancel tag job")?;
    Ok(n > 0)
}

pub fn cancel_requested(conn: &Connection, id: &str) -> DbResult<bool> {
    conn.query_row("SELECT cancel_requested FROM tag_jobs WHERE id = ?1", params![id], |r| r.get::<_, i64>(0))
        .optional()
        .map(|v| v.unwrap_or(1) != 0)
        .context("Failed to read tag job")
}

/// Forget a job that has ended. False when it is still running or unknown.
pub fn delete_job(conn: &Connection, id: &str) -> DbResult<bool> {
    let n = conn
        .execute("DELETE FROM tag_jobs WHERE id = ?1 AND state <> 'running'", params![id])
        .context("Failed to delete tag job")?;
    Ok(n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::pool::open_test_db;

    #[test]
    fn progress_failures_and_states() {
        let conn = open_test_db();
        insert_job(&conn, "j1", "merge", "Work", "{}", 10).unwrap();
        assert_eq!(running_job(&conn).unwrap().as_deref(), Some("j1"));
        let fail = |uid| JobFailure { folder: "A".into(), uid: Some(uid), error: "no".into() };
        add_progress(&conn, "j1", 4, 0, Some("A"), &[fail(1), fail(2)]).unwrap();
        let many: Vec<JobFailure> = (0..60).map(fail).collect();
        add_progress(&conn, "j1", 0, 0, None, &many).unwrap();
        let job = get_job(&conn, "j1").unwrap().unwrap().job;
        assert_eq!((job.done, job.failed, job.total), (4, 62, 66));
        assert_eq!(job.failures.len(), MAX_LISTED_FAILURES);
        assert_eq!(job.current.as_deref(), Some("A"));

        assert!(!cancel_requested(&conn, "j1").unwrap());
        assert!(request_cancel(&conn, "j1").unwrap());
        assert!(cancel_requested(&conn, "j1").unwrap());
        assert!(!delete_job(&conn, "j1").unwrap(), "a running job stays");
        set_state(&conn, "j1", state::CANCELLED, None).unwrap();
        assert_eq!(running_job(&conn).unwrap(), None);
        let job = get_job(&conn, "j1").unwrap().unwrap().job;
        assert!(job.finished_at.is_some());
        assert_eq!(list_jobs(&conn).unwrap().len(), 1);
        assert!(delete_job(&conn, "j1").unwrap());
        assert!(list_jobs(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_failed_job_resumes_or_cancels() {
        let conn = open_test_db();
        insert_job(&conn, "j2", "restore", "Car", "{}", 3).unwrap();
        set_state(&conn, "j2", state::FAILED, Some("connection lost")).unwrap();
        assert_eq!(running_job(&conn).unwrap(), None);
        set_state(&conn, "j2", state::RUNNING, None).unwrap();
        let job = get_job(&conn, "j2").unwrap().unwrap().job;
        assert_eq!((job.state.as_str(), job.error, job.finished_at), ("running", None, None));
        set_state(&conn, "j2", state::FAILED, Some("again")).unwrap();
        assert!(request_cancel(&conn, "j2").unwrap());
        assert_eq!(get_job(&conn, "j2").unwrap().unwrap().job.state, "cancelled");
    }
}
