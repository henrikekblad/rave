//! Chats muted for a while (`chat_snooze`, V111): the room is muted in Matrix
//! and goes back to the mode it had when the time is up (`crate::matrix::mute`).

use rusqlite::{params, Connection};

/// One snoozed room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snooze {
    /// `main` or `external`.
    pub account: String,
    pub room_id: String,
    /// Unix ms.
    pub until_ms: i64,
    /// The mode to go back to: `all`, `mentions` or `default` (no rule of
    /// the user's own for the room).
    pub previous: String,
}

/// Snooze a room until `until_ms`. Snoozing a room that already is changes
/// only the time: the mode to go back to stays the one from before the first.
pub fn set(conn: &Connection, account: &str, room_id: &str, until_ms: i64, previous: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO chat_snooze (account, room_id, until_ms, previous) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (account, room_id) DO UPDATE SET until_ms = excluded.until_ms",
        params![account, room_id, until_ms, previous],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to snooze the chat: {e}"))
}

/// The room's snooze, if any.
#[cfg(any(test, feature = "test-support"))]
pub fn get(conn: &Connection, account: &str, room_id: &str) -> Result<Option<Snooze>, String> {
    Ok(list(conn, account)?.into_iter().find(|s| s.room_id == room_id))
}

/// Every snoozed room of one account.
pub fn list(conn: &Connection, account: &str) -> Result<Vec<Snooze>, String> {
    let mut stmt = conn
        .prepare("SELECT account, room_id, until_ms, previous FROM chat_snooze WHERE account = ?1 ORDER BY until_ms")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([account], |r| Ok(Snooze { account: r.get(0)?, room_id: r.get(1)?, until_ms: r.get(2)?, previous: r.get(3)? }))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// Forget a room's snooze (it ran out, or the user chose a mode).
pub fn delete(conn: &Connection, account: &str, room_id: &str) -> Result<bool, String> {
    conn.execute("DELETE FROM chat_snooze WHERE account = ?1 AND room_id = ?2", params![account, room_id])
        .map(|n| n > 0)
        .map_err(|e| format!("Failed to update the chat snooze: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::open_test_db;

    #[test]
    fn snooze_again_keeps_the_mode_to_go_back_to() {
        let conn = open_test_db();
        set(&conn, "main", "!a:example.com", 2000, "mentions").unwrap();
        set(&conn, "main", "!b:example.com", 1000, "default").unwrap();
        set(&conn, "external", "!a:example.com", 500, "all").unwrap();
        // Snoozed again while snoozed: the room is muted now, but it goes
        // back to what it was before.
        set(&conn, "main", "!a:example.com", 3000, "default").unwrap();
        let main = list(&conn, "main").unwrap();
        assert_eq!(main.iter().map(|s| s.room_id.as_str()).collect::<Vec<_>>(), ["!b:example.com", "!a:example.com"]);
        let a = get(&conn, "main", "!a:example.com").unwrap().unwrap();
        assert_eq!((a.until_ms, a.previous.as_str()), (3000, "mentions"));
        assert!(delete(&conn, "main", "!a:example.com").unwrap());
        assert!(!delete(&conn, "main", "!a:example.com").unwrap());
        assert_eq!(get(&conn, "main", "!a:example.com").unwrap(), None);
        assert_eq!(list(&conn, "external").unwrap().len(), 1);
    }
}
