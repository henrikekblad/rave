//! Background tag jobs' table (`tag_jobs`, V078): rave-db's
//! (`rave_db::tag_jobs`), at its old path, with the reads of whole rows
//! taking what a bulk job's plan offers to undo from `bulk_jobs::plan_undo`.

pub use rave_db::tag_jobs::*;

use rave_db::DbResult;
use rusqlite::Connection;

/// A job with its plan (`rave_db::tag_jobs::get_job` with the bulk jobs' undo).
pub fn get_job(conn: &Connection, id: &str) -> DbResult<Option<JobRow>> {
    rave_db::tag_jobs::get_job(conn, id, crate::bulk_jobs::plan_undo)
}

/// Every job of `kind` with its plan, newest first.
pub fn rows_of_kind(conn: &Connection, kind: &str) -> DbResult<Vec<JobRow>> {
    rave_db::tag_jobs::rows_of_kind(conn, kind, crate::bulk_jobs::plan_undo)
}

/// The jobs of `kind` (as [`rows_of_kind`], at most 50).
pub fn list_of_kind(conn: &Connection, kind: &str) -> DbResult<Vec<JobRow>> {
    rave_db::tag_jobs::list_of_kind(conn, kind, crate::bulk_jobs::plan_undo)
}

/// Running jobs and those that ended in the last week, newest first.
pub fn list_jobs(conn: &Connection) -> DbResult<Vec<TagJob>> {
    rave_db::tag_jobs::list_jobs(conn, crate::bulk_jobs::plan_undo)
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
