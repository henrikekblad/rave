//! Chat messages others deleted, kept on the user's request (V113; Settings
//! → Chat → "Keep messages others delete"). See `crate::matrix::index`.
//!
//! The homeserver prunes a deleted event's content, so what is kept is
//! Rave's own copy: the text and names from the chat search index when the
//! deletion arrives, and for files the content noted when the message
//! arrived (`media`, rows with `kind` NULL).

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

/// `user_meta` key: `1` keeps messages others delete (off unless set).
const META_KEEP: &str = "chat.keep_deleted";
/// A file message's noted content is dropped after this long if nobody
/// deleted it (disappearing timers go up to a year on some networks).
pub const PENDING_DAYS: i64 = 400;
/// Longest content noted for a file message.
pub const MAX_MEDIA_JSON: usize = 16 * 1024;

pub const KIND_DELETED: &str = "deleted";
pub const KIND_DISAPPEARED: &str = "disappeared";

fn err(what: &str) -> impl Fn(rusqlite::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// Whether the user keeps messages others delete.
pub fn enabled(conn: &Connection) -> Result<bool, String> {
    let v: Option<String> = conn
        .query_row("SELECT value FROM user_meta WHERE key = ?1", [META_KEEP], |r| r.get(0))
        .optional()
        .map_err(err("Failed to read the keep setting"))?;
    Ok(v.as_deref() == Some("1"))
}

/// Turn keeping on or off. Off also drops the file contents noted for it
/// (messages already kept stay until [`purge`]).
pub fn set_enabled(conn: &Connection, on: bool) -> Result<(), String> {
    if on {
        conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, '1')", [META_KEEP])
            .map_err(err("Failed to save the keep setting"))?;
    } else {
        conn.execute("DELETE FROM user_meta WHERE key = ?1", [META_KEEP]).map_err(err("Failed to save the keep setting"))?;
        conn.execute("DELETE FROM chat_kept WHERE kind IS NULL", []).map_err(err("Failed to drop noted files"))?;
    }
    Ok(())
}

/// Note a file message's content when it arrives, so that its file can
/// still be shown if it is deleted.
pub fn note_media(conn: &Connection, account: &str, room: &str, event_id: &str, ts: i64, media: &str, now: i64) -> Result<(), String> {
    if media.len() > MAX_MEDIA_JSON {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO chat_kept (account, event_id, room_id, ts, media, noted_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (account, event_id) DO UPDATE SET media = COALESCE(chat_kept.media, excluded.media)",
        params![account, event_id, room, ts, media, now],
    )
    .map_err(err("Failed to note a chat file"))?;
    Ok(())
}

/// A message to keep: the index's copy, and how it went.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub account: String,
    pub event_id: String,
    pub room_id: String,
    pub room_name: String,
    pub network: String,
    pub sender: String,
    pub sender_name: String,
    pub ts: i64,
    pub msgtype: String,
    pub body: String,
    pub filename: String,
    /// The noted file content (JSON), when there is one.
    pub media: Option<String>,
    pub kind: String,
    pub deleted_by: String,
    /// Seconds.
    pub deleted_at: i64,
}

/// Keep a deleted message (a noted file's content stays with it).
pub fn keep(conn: &Connection, k: &Kept) -> Result<(), String> {
    conn.execute(
        "INSERT INTO chat_kept (account, event_id, room_id, room_name, network, sender, sender_name, ts, msgtype, body, filename,
                                kind, deleted_by, deleted_at, noted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)
         ON CONFLICT (account, event_id) DO UPDATE SET
            room_id = excluded.room_id, room_name = excluded.room_name, network = excluded.network,
            sender = excluded.sender, sender_name = excluded.sender_name, ts = excluded.ts,
            msgtype = excluded.msgtype, body = excluded.body, filename = excluded.filename,
            kind = excluded.kind, deleted_by = excluded.deleted_by, deleted_at = excluded.deleted_at",
        params![
            k.account,
            k.event_id,
            k.room_id,
            k.room_name,
            k.network,
            k.sender,
            k.sender_name,
            k.ts,
            k.msgtype,
            k.body,
            k.filename,
            k.kind,
            k.deleted_by,
            k.deleted_at
        ],
    )
    .map_err(err("Failed to keep a chat message"))?;
    Ok(())
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Kept> {
    Ok(Kept {
        account: r.get(0)?,
        event_id: r.get(1)?,
        room_id: r.get(2)?,
        room_name: r.get(3)?,
        network: r.get(4)?,
        sender: r.get(5)?,
        sender_name: r.get(6)?,
        ts: r.get(7)?,
        msgtype: r.get(8)?,
        body: r.get(9)?,
        filename: r.get(10)?,
        media: r.get(11)?,
        kind: r.get(12)?,
        deleted_by: r.get(13)?,
        deleted_at: r.get(14)?,
    })
}

const COLUMNS: &str =
    "account, event_id, room_id, room_name, network, sender, sender_name, ts, msgtype, body, filename, media, kind, deleted_by, deleted_at";

/// The kept (deleted) messages among `event_ids` of one account, by ID.
pub fn for_events(conn: &Connection, account: &str, event_ids: &[String]) -> Result<HashMap<String, Kept>, String> {
    let mut out = HashMap::new();
    if event_ids.is_empty() {
        return Ok(out);
    }
    let mut stmt = conn
        .prepare(&format!("SELECT {COLUMNS} FROM chat_kept WHERE account = ?1 AND event_id = ?2 AND kind IS NOT NULL"))
        .map_err(err("Failed to read kept chat messages"))?;
    for id in event_ids {
        if let Some(k) = stmt.query_row(params![account, id], row).optional().map_err(err("Failed to read kept chat messages"))? {
            out.insert(id.clone(), k);
        }
    }
    Ok(out)
}

/// A file message's noted content (deleted or not).
pub fn media(conn: &Connection, account: &str, event_id: &str) -> Result<Option<String>, String> {
    conn.query_row("SELECT media FROM chat_kept WHERE account = ?1 AND event_id = ?2", params![account, event_id], |r| r.get(0))
        .optional()
        .map(Option::flatten)
        .map_err(err("Failed to read a kept chat file"))
}

/// Every kept message of an account (to put back into a new index).
pub fn all(conn: &Connection, account: &str) -> Result<Vec<Kept>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {COLUMNS} FROM chat_kept WHERE account = ?1 AND kind IS NOT NULL"))
        .map_err(err("Failed to read kept chat messages"))?;
    let rows = stmt.query_map([account], row).map_err(err("Failed to read kept chat messages"))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err("Failed to read kept chat messages"))
}

/// How many messages are kept.
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq)]
pub struct Counts {
    pub kept: i64,
}

pub fn counts(conn: &Connection) -> Result<Counts, String> {
    let kept = conn
        .query_row("SELECT COUNT(*) FROM chat_kept WHERE kind IS NOT NULL", [], |r| r.get(0))
        .map_err(err("Failed to count kept chat messages"))?;
    Ok(Counts { kept })
}

/// Delete every kept message and noted file; returns the kept ones'
/// `(account, room, event_id)` so they can leave the search index too.
pub fn purge(conn: &Connection) -> Result<Vec<(String, String, String)>, String> {
    let mut stmt = conn
        .prepare("SELECT account, room_id, event_id FROM chat_kept WHERE kind IS NOT NULL")
        .map_err(err("Failed to read kept chat messages"))?;
    let gone = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(err("Failed to read kept chat messages"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err("Failed to read kept chat messages"))?;
    conn.execute("DELETE FROM chat_kept", []).map_err(err("Failed to delete kept chat messages"))?;
    Ok(gone)
}

/// Forget noted file contents older than [`PENDING_DAYS`] that nobody
/// deleted.
pub fn prune_pending(conn: &Connection, now: i64) -> Result<usize, String> {
    conn.execute("DELETE FROM chat_kept WHERE kind IS NULL AND noted_at < ?1", [now - PENDING_DAYS * 86_400])
        .map_err(err("Failed to prune noted chat files"))
}

/// A deleted message whose own record is gone (the user deleted their own
/// copy, or the message was deleted twice): forget a noted file.
pub fn forget(conn: &Connection, account: &str, event_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM chat_kept WHERE account = ?1 AND event_id = ?2 AND kind IS NULL", params![account, event_id])
        .map_err(err("Failed to forget a noted chat file"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        crate::pool::open_test_db()
    }

    fn kept(id: &str) -> Kept {
        Kept {
            account: "main".into(),
            event_id: id.into(),
            room_id: "!r:example.org".into(),
            sender: "@whatsapp_1:example.org".into(),
            sender_name: "Sam Lee".into(),
            ts: 1000,
            msgtype: "m.text".into(),
            body: "see you".into(),
            kind: KIND_DELETED.into(),
            deleted_by: "@whatsapp_1:example.org".into(),
            deleted_at: 2,
            ..Default::default()
        }
    }

    #[test]
    fn off_unless_turned_on() {
        let c = db();
        assert!(!enabled(&c).unwrap());
        set_enabled(&c, true).unwrap();
        assert!(enabled(&c).unwrap());
        set_enabled(&c, false).unwrap();
        assert!(!enabled(&c).unwrap());
    }

    #[test]
    fn a_noted_file_stays_with_the_kept_message() {
        let c = db();
        note_media(&c, "main", "!r:example.org", "$1", 1000, r#"{"msgtype":"m.image","url":"mxc://example.org/a"}"#, 5).unwrap();
        assert!(for_events(&c, "main", &["$1".into()]).unwrap().is_empty(), "noted, not deleted");
        keep(&c, &kept("$1")).unwrap();
        let k = for_events(&c, "main", &["$1".into()]).unwrap().remove("$1").unwrap();
        assert_eq!(k.body, "see you");
        assert_eq!(k.media.as_deref(), Some(r#"{"msgtype":"m.image","url":"mxc://example.org/a"}"#));
        assert_eq!(media(&c, "main", "$1").unwrap().as_deref(), Some(r#"{"msgtype":"m.image","url":"mxc://example.org/a"}"#));
        assert!(for_events(&c, "external", &["$1".into()]).unwrap().is_empty(), "per account");
    }

    #[test]
    fn turning_off_drops_noted_files_and_purge_drops_the_rest() {
        let c = db();
        set_enabled(&c, true).unwrap();
        note_media(&c, "main", "!r:example.org", "$1", 1000, "{}", 5).unwrap();
        keep(&c, &kept("$2")).unwrap();
        set_enabled(&c, false).unwrap();
        assert_eq!(media(&c, "main", "$1").unwrap(), None);
        assert_eq!(counts(&c).unwrap().kept, 1, "kept messages stay until purged");
        let gone = purge(&c).unwrap();
        assert_eq!(gone, vec![("main".into(), "!r:example.org".into(), "$2".into())]);
        assert_eq!(counts(&c).unwrap().kept, 0);
    }

    #[test]
    fn old_noted_files_are_pruned() {
        let c = db();
        note_media(&c, "main", "!r:example.org", "$1", 1000, "{}", 0).unwrap();
        keep(&c, &kept("$2")).unwrap();
        assert_eq!(prune_pending(&c, PENDING_DAYS * 86_400 + 1).unwrap(), 1);
        assert_eq!(counts(&c).unwrap().kept, 1);
    }

    #[test]
    fn leaving_a_room_drops_its_kept_messages() {
        let c = db();
        keep(&c, &kept("$1")).unwrap();
        crate::chat_index::clear_room(&c, "main", "!r:example.org").unwrap();
        assert_eq!(counts(&c).unwrap().kept, 0);
        keep(&c, &kept("$1")).unwrap();
        crate::chat_index::clear_account(&c, "main").unwrap();
        assert!(all(&c, "main").unwrap().is_empty());
    }
}
