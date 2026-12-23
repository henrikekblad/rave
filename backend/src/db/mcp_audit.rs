//! The AI agents' audit log (table `mcp_audit`, V088): one row per MCP tool
//! call, shown in Settings → Apps & access; and the suspension of agents after
//! the mail server rejected the kept login (`mcp_suspension`, V090). See
//! `crate::mcp`.

use rusqlite::{Connection, params};
use serde::Serialize;

/// Rows are kept this long (seconds).
pub const KEEP_SECS: i64 = 30 * 24 * 3600;
/// And at most this many, newest kept: far more than the rate limits let a
/// token write in [`KEEP_SECS`] (rate-limited calls write one row a minute),
/// so a flood of calls cannot push older rows out early.
pub const MAX_ROWS: i64 = 50_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuditEntry {
    pub id: i64,
    /// Unix seconds.
    pub at: i64,
    pub token_id: String,
    pub token_name: String,
    pub tool: String,
    pub args_summary: String,
    /// "ok", "error" or "limited" (calls refused by the rate limit: one
    /// row per token and minute, however many there were).
    pub outcome: String,
    pub result_count: Option<i64>,
    pub error: Option<String>,
    pub duration_ms: i64,
    /// What a send or an invitation answer went to (JSON; never a body).
    pub detail: Option<String>,
}

/// What a tool call adds (the id is the database's).
pub struct NewEntry<'a> {
    pub at: i64,
    pub token_id: &'a str,
    pub token_name: &'a str,
    pub tool: &'a str,
    pub args_summary: &'a str,
    pub outcome: &'a str,
    pub result_count: Option<i64>,
    pub error: Option<&'a str>,
    pub duration_ms: i64,
    pub detail: Option<&'a str>,
}

fn sql(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Record a call, and drop rows past [`KEEP_SECS`] or [`MAX_ROWS`].
pub fn record(conn: &Connection, e: &NewEntry) -> Result<(), String> {
    conn.execute(
        "INSERT INTO mcp_audit (at, token_id, token_name, tool, args_summary, outcome, result_count, error, duration_ms, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            e.at,
            e.token_id,
            e.token_name,
            e.tool,
            e.args_summary,
            e.outcome,
            e.result_count,
            e.error,
            e.duration_ms,
            e.detail
        ],
    )
    .map_err(sql)?;
    conn.execute("DELETE FROM mcp_audit WHERE at < ?1", [e.at - KEEP_SECS]).map_err(sql)?;
    conn.execute(
        "DELETE FROM mcp_audit WHERE id <= (SELECT id FROM mcp_audit ORDER BY id DESC LIMIT 1 OFFSET ?1)",
        [MAX_ROWS],
    )
    .map_err(sql)?;
    Ok(())
}

/// The newest `limit` calls, newest first.
pub fn recent(conn: &Connection, limit: u32) -> Result<Vec<AuditEntry>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, at, token_id, token_name, tool, args_summary, outcome, result_count, error, duration_ms, detail
             FROM mcp_audit ORDER BY id DESC LIMIT ?1",
        )
        .map_err(sql)?;
    let rows = stmt
        .query_map([limit], |r| {
            Ok(AuditEntry {
                id: r.get(0)?,
                at: r.get(1)?,
                token_id: r.get(2)?,
                token_name: r.get(3)?,
                tool: r.get(4)?,
                args_summary: r.get(5)?,
                outcome: r.get(6)?,
                result_count: r.get(7)?,
                error: r.get(8)?,
                duration_ms: r.get(9)?,
                detail: r.get(10)?,
            })
        })
        .map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// Agents are suspended for the user from `now` (the mail server rejected
/// the kept login), until [`clear_suspension`].
pub fn suspend(conn: &Connection, now: i64) -> Result<(), String> {
    conn.execute("INSERT OR IGNORE INTO mcp_suspension (id, since) VALUES (1, ?1)", [now]).map(|_| ()).map_err(sql)
}

/// The user signed in to Rave again: agents work again.
pub fn clear_suspension(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM mcp_suspension", []).map(|_| ()).map_err(sql)
}

/// Since when agents are suspended, if they are.
pub fn suspended_since(conn: &Connection) -> Result<Option<i64>, String> {
    use rusqlite::OptionalExtension;
    conn.query_row("SELECT since FROM mcp_suspension WHERE id = 1", [], |r| r.get(0)).optional().map_err(sql)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::auth::user_data::run_user_migrations(&mut conn).unwrap();
        conn
    }

    fn entry(at: i64, tool: &str) -> NewEntry<'_> {
        NewEntry {
            at,
            token_id: "ab",
            token_name: "Laptop",
            tool,
            args_summary: "{}",
            outcome: "ok",
            result_count: Some(3),
            error: None,
            duration_ms: 12,
            detail: None,
        }
    }

    #[test]
    fn records_newest_first_and_forgets_after_thirty_days() {
        let conn = db();
        let now = 2_000_000_000;
        record(&conn, &entry(now - KEEP_SECS - 10, "old")).unwrap();
        record(&conn, &entry(now - 60, "search_mail")).unwrap();
        record(&conn, &NewEntry { outcome: "error", error: Some("boom"), result_count: None, ..entry(now, "get_message") }).unwrap();
        let rows = recent(&conn, 10).unwrap();
        assert_eq!(rows.iter().map(|r| r.tool.as_str()).collect::<Vec<_>>(), ["get_message", "search_mail"]);
        assert_eq!(rows[0].outcome, "error");
        assert_eq!(rows[0].error.as_deref(), Some("boom"));
        assert_eq!(rows[1].result_count, Some(3));
        assert_eq!(recent(&conn, 1).unwrap().len(), 1);
    }

    #[test]
    fn the_row_cap_keeps_the_newest() {
        let conn = db();
        let now = 2_000_000_000;
        // A full table in one statement, then calls past it: recording every
        // row walks the table once per row and made this one of the suite's
        // slowest tests.
        conn.execute(
            "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i + 1 < ?1)
             INSERT INTO mcp_audit (at, token_id, token_name, tool, args_summary, outcome, result_count, error, duration_ms, detail)
             SELECT ?2 - 1000 + i % 1000, 'ab', 'Laptop', 'list_folders', '{}', 'ok', 3, NULL, 12, NULL FROM n",
            [MAX_ROWS, now],
        )
        .unwrap();
        for i in MAX_ROWS..MAX_ROWS + 5 {
            record(&conn, &entry(now - 1000 + (i % 1000), "list_folders")).unwrap();
        }
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM mcp_audit", [], |r| r.get(0)).unwrap();
        assert_eq!(n, MAX_ROWS);
        let min: i64 = conn.query_row("SELECT MIN(id) FROM mcp_audit", [], |r| r.get(0)).unwrap();
        assert_eq!(min, 6, "the oldest rows went");
    }

    #[test]
    fn suspension_until_cleared() {
        let conn = db();
        assert_eq!(suspended_since(&conn).unwrap(), None);
        suspend(&conn, 100).unwrap();
        suspend(&conn, 200).unwrap();
        assert_eq!(suspended_since(&conn).unwrap(), Some(100), "the first rejection counts");
        clear_suspension(&conn).unwrap();
        assert_eq!(suspended_since(&conn).unwrap(), None);
    }
}
