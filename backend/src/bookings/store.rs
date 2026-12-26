//! Bookings found in mail, in the user's database (V165): per message
//! (`mail_bookings`, by Message-ID), which messages were read
//! (`mail_booking_scans`), and per booking what the user did with it
//! (`mail_booking_links`: its calendar event, dismissed).

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::Booking;

/// The id a booking has across mails ([`Booking::identity`], hashed).
pub fn item_key(b: &Booking) -> String {
    let digest = Sha256::digest(b.identity().as_bytes());
    digest.iter().take(12).map(|x| format!("{x:02x}")).collect()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The Message-ID of the cached message (`None`: unknown or it has none).
pub fn message_id_of(conn: &Connection, folder: &str, uid: u32) -> Result<Option<String>, String> {
    conn.query_row("SELECT message_id FROM messages WHERE folder = ?1 AND uid = ?2", params![folder, uid], |r| r.get::<_, Option<String>>(0))
        .optional()
        .map(Option::flatten)
        .map_err(|e| e.to_string())
}

/// The Message-ID of the cached message, its sender, subject and day, and
/// when it was sent (`None`: unknown, or it has no Message-ID).
pub fn facts_of(conn: &Connection, folder: &str, uid: u32) -> Result<Option<(String, super::itinerary::MailFacts, i64)>, String> {
    let row: Option<(Option<String>, String, String, i64)> = conn
        .query_row(
            "SELECT message_id, from_address, subject, COALESCE(date_epoch, 0) FROM messages WHERE folder = ?1 AND uid = ?2",
            params![folder, uid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((Some(message_id), from, subject, date_epoch)) = row else { return Ok(None) };
    let date = super::itinerary::mail_day(date_epoch);
    Ok(Some((message_id, super::itinerary::MailFacts { from, subject, date }, date_epoch)))
}

/// The bookings kept for a message, in mail order.
pub fn bookings_of(conn: &Connection, message_id: &str) -> Result<Vec<Booking>, String> {
    let rows: Vec<String> = conn
        .prepare("SELECT data FROM mail_bookings WHERE message_id = ?1 ORDER BY idx")
        .and_then(|mut st| st.query_map([message_id], |r| r.get(0))?.collect())
        .map_err(|e| e.to_string())?;
    Ok(rows.iter().filter_map(|d| serde_json::from_str(d).ok()).collect())
}

/// What [`add`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Added {
    /// How many bookings the message has now.
    pub total: usize,
    /// What is kept for the message changed (a booking more, or one filled in).
    pub changed: bool,
}

/// Adds `more` (from the message's attachments) to what message `uid` in
/// `folder` has, the same booking once.
pub fn add(conn: &Connection, folder: &str, uid: u32, more: Vec<rave_itinerary::Booking>, version: i64) -> Result<Added, String> {
    let Some(message_id) = message_id_of(conn, folder, uid)? else { return Ok(Added::default()) };
    let before = bookings_of(conn, &message_id)?;
    let merged = super::itinerary::merge(before.clone(), more);
    save(conn, &message_id, &merged, version)?;
    // Only the bookings with a time are kept (`save`).
    let changed = !merged.iter().filter(|b| b.span().is_some()).eq(before.iter());
    Ok(Added { total: merged.len(), changed })
}

/// How many bookings the message was found to have, when it was read by
/// reader `version` or a later one.
pub fn scanned(conn: &Connection, message_id: &str, version: i64) -> Result<Option<usize>, String> {
    conn.query_row(
        "SELECT found FROM mail_booking_scans WHERE message_id = ?1 AND version >= ?2",
        params![message_id, version],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .map(|n| n.map(|n| usize::try_from(n).unwrap_or(0)))
    .map_err(|e| e.to_string())
}

/// Keeps what was found in the message (replacing an earlier reading). A
/// booking read again by a newer reader can get another key (its identity
/// read differently): what the user did with it (its calendar event,
/// dismissed) carries over when the same place in the same message is the
/// same kind of booking at the same start.
pub fn save(conn: &Connection, message_id: &str, found: &[Booking], version: i64) -> Result<(), String> {
    let tx = crate::db::write_tx(conn).map_err(|e| e.to_string())?;
    let earlier: Vec<(i64, String, String, i64)> = tx
        .prepare("SELECT idx, item_key, kind, starts_at FROM mail_bookings WHERE message_id = ?1")
        .and_then(|mut st| st.query_map([message_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect())
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM mail_bookings WHERE message_id = ?1", [message_id]).map_err(|e| e.to_string())?;
    for (idx, b) in found.iter().enumerate() {
        let Some((starts, ends)) = b.span() else { continue };
        let data = serde_json::to_string(b).map_err(|e| e.to_string())?;
        let key = item_key(b);
        tx.execute(
            "INSERT INTO mail_bookings (message_id, idx, item_key, kind, data, starts_at, ends_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![message_id, idx as i64, key, b.kind.as_str(), data, starts, ends],
        )
        .map_err(|e| e.to_string())?;
        let same = earlier.iter().find(|(i, k, kind, s)| *i == idx as i64 && *k != key && kind == b.kind.as_str() && *s == starts);
        if let Some((_, old, _, _)) = same {
            tx.execute(
                "INSERT OR IGNORE INTO mail_booking_links (item_key, event_id, dismissed, updated_at)
                 SELECT ?2, event_id, dismissed, ?3 FROM mail_booking_links WHERE item_key = ?1",
                params![old, key, now()],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    tx.execute(
        "INSERT INTO mail_booking_scans (message_id, found, version, scanned_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(message_id) DO UPDATE SET found = excluded.found, version = excluded.version, scanned_at = excluded.scanned_at",
        params![message_id, found.len() as i64, version, now()],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// A booking of a message, with what the user did with it.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FoundBooking {
    /// Its place in the message (the add and remove routes' `{idx}`).
    pub idx: u32,
    /// The booking across mails (`POST /api/bookings/{key}/dismiss`).
    pub key: String,
    pub booking: Booking,
    /// The calendar event made from it, while that event is there.
    pub event_id: Option<String>,
    pub dismissed: bool,
}

/// The event linked to `key`, when it still is in Rave's calendars.
fn linked_event(conn: &Connection, key: &str) -> Result<(Option<String>, bool), String> {
    let row: Option<(Option<String>, bool)> = conn
        .query_row("SELECT event_id, dismissed FROM mail_booking_links WHERE item_key = ?1", [key], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)))
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((event, dismissed)) = row else { return Ok((None, false)) };
    let event = match event {
        Some(id) => {
            let there: bool = conn
                .query_row("SELECT EXISTS(SELECT 1 FROM calendar_events WHERE id = ?1)", [&id], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            there.then_some(id)
        }
        None => None,
    };
    Ok((event, dismissed))
}

/// The bookings of the message `uid` in `folder`, in mail order.
pub fn for_message(conn: &Connection, folder: &str, uid: u32) -> Result<Vec<FoundBooking>, String> {
    let Some(message_id) = message_id_of(conn, folder, uid)? else { return Ok(Vec::new()) };
    let rows: Vec<(i64, String, String)> = conn
        .prepare("SELECT idx, item_key, data FROM mail_bookings WHERE message_id = ?1 ORDER BY idx")
        .and_then(|mut st| st.query_map([&message_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect())
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(rows.len());
    for (idx, key, data) in rows {
        let Ok(booking) = serde_json::from_str::<Booking>(&data) else { continue };
        let (event_id, dismissed) = linked_event(conn, &key)?;
        out.push(FoundBooking { idx: u32::try_from(idx).unwrap_or(0), key, booking, event_id, dismissed });
    }
    Ok(out)
}

/// One booking of a message, with its key and linked event.
pub fn one(conn: &Connection, folder: &str, uid: u32, idx: u32) -> Result<Option<FoundBooking>, String> {
    Ok(for_message(conn, folder, uid)?.into_iter().find(|b| b.idx == idx))
}

/// A coming booking for "Happening soon", with the mail it is in.
#[derive(Debug, Clone)]
pub struct Coming {
    pub found: FoundBooking,
    pub folder: String,
    pub uid: u32,
    pub subject: String,
}

/// Bookings not over by `from` and starting before `until`, not dismissed,
/// in mail outside junk and trash; of a booking mailed more than once the
/// newest mail's. Soonest first.
pub fn coming(conn: &Connection, from: i64, until: i64) -> Result<Vec<Coming>, String> {
    let sql = format!(
        "SELECT b.idx, b.item_key, b.data, m.folder, m.uid, m.subject FROM mail_bookings b
         JOIN messages m ON m.message_id = b.message_id
         WHERE b.ends_at >= ?1 AND b.starts_at < ?2 AND {}
           AND NOT EXISTS (SELECT 1 FROM mail_booking_links l WHERE l.item_key = b.item_key AND l.dismissed = 1)
         ORDER BY m.date_epoch DESC, b.idx",
        crate::folder_kind::sql_not_excluded(conn, "m.folder")
    );
    let rows: Vec<(i64, String, String, String, u32, String)> = conn
        .prepare(&sql)
        .and_then(|mut st| st.query_map(params![from, until], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect())
        .map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<(i64, Coming)> = Vec::new();
    for (idx, key, data, folder, uid, subject) in rows {
        if !seen.insert(key.clone()) {
            continue;
        }
        let Ok(booking) = serde_json::from_str::<Booking>(&data) else { continue };
        // The newest mail may have moved it out of the window.
        let Some((starts, ends)) = booking.span() else { continue };
        if ends < from || starts >= until {
            continue;
        }
        let (event_id, dismissed) = linked_event(conn, &key)?;
        let found = FoundBooking { idx: u32::try_from(idx).unwrap_or(0), key, booking, event_id, dismissed };
        out.push((starts, Coming { found, folder, uid, subject }));
    }
    out.sort_by_key(|(s, _)| *s);
    Ok(out.into_iter().map(|(_, c)| c).collect())
}

/// Remember the calendar event made from booking `key` (`None`: none now).
pub fn link(conn: &Connection, key: &str, event_id: Option<&str>) -> Result<(), String> {
    conn.execute(
        "INSERT INTO mail_booking_links (item_key, event_id, dismissed, updated_at) VALUES (?1, ?2, 0, ?3)
         ON CONFLICT(item_key) DO UPDATE SET event_id = excluded.event_id, updated_at = excluded.updated_at",
        params![key, event_id, now()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Take booking `key` out of "Happening soon", or put it back.
pub fn dismiss(conn: &Connection, key: &str, dismissed: bool) -> Result<(), String> {
    conn.execute(
        "INSERT INTO mail_booking_links (item_key, event_id, dismissed, updated_at) VALUES (?1, NULL, ?2, ?3)
         ON CONFLICT(item_key) DO UPDATE SET dismissed = excluded.dismissed, updated_at = excluded.updated_at",
        params![key, i64::from(dismissed), now()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Bookings of mail no longer cached and long over go (best effort).
pub fn prune(conn: &Connection, before: i64) {
    let _ = conn.execute(
        "DELETE FROM mail_bookings WHERE ends_at < ?1 AND message_id NOT IN (SELECT message_id FROM messages WHERE message_id IS NOT NULL)",
        [before],
    );
}
