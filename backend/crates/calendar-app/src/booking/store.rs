//! Rows of booking pages, bookings and share links in the owner's database
//! (V168), and the server database's map from public addresses to owners
//! and from signed-in bookers to their bookings (server V028).

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::questions::Answer;
use super::{Audience, Mode, Rules};
use crate::db::{DbError, DbResult};

// ---------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------

/// A booking page as stored.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Page {
    pub id: i64,
    pub slug: String,
    pub calendar_id: i64,
    pub mode: Mode,
    pub title: String,
    pub description: String,
    pub enabled: bool,
    pub audience: Audience,
    pub allowed: Vec<String>,
    pub rules: Rules,
    pub created_at: i64,
    pub updated_at: i64,
}

const PAGE_COLS: &str = "id, slug, calendar_id, mode, title, description, enabled, audience, allowed, rules, created_at, updated_at";

fn page_row(r: &rusqlite::Row) -> rusqlite::Result<Page> {
    let mode: String = r.get(3)?;
    let audience: String = r.get(7)?;
    let allowed: String = r.get(8)?;
    let rules: String = r.get(9)?;
    let mode = Mode::parse(&mode).unwrap_or(Mode::Free);
    Ok(Page {
        id: r.get(0)?,
        slug: r.get(1)?,
        calendar_id: r.get(2)?,
        mode,
        title: r.get(4)?,
        description: r.get(5)?,
        enabled: r.get::<_, i64>(6)? != 0,
        audience: Audience::parse(&audience).unwrap_or(Audience::Server),
        allowed: serde_json::from_str(&allowed).unwrap_or_default(),
        rules: serde_json::from_str(&rules).unwrap_or_else(|_| Rules::defaults(mode, "UTC")),
        created_at: r.get(10)?,
        updated_at: r.get(11)?,
    })
}

/// What a page is made or changed with (validated by the caller).
#[derive(Debug, Clone)]
pub struct PageFields {
    pub calendar_id: i64,
    pub mode: Mode,
    pub title: String,
    pub description: String,
    pub enabled: bool,
    pub audience: Audience,
    pub allowed: Vec<String>,
    pub rules: Rules,
}

pub fn pages(conn: &Connection) -> DbResult<Vec<Page>> {
    let mut st = conn.prepare(&format!("SELECT {PAGE_COLS} FROM booking_pages ORDER BY calendar_id, id"))?;
    let rows = st.query_map([], page_row)?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

pub fn page(conn: &Connection, id: i64) -> DbResult<Option<Page>> {
    conn.query_row(&format!("SELECT {PAGE_COLS} FROM booking_pages WHERE id = ?1"), [id], page_row).optional().map_err(DbError::from)
}

pub fn page_by_slug(conn: &Connection, slug: &str) -> DbResult<Option<Page>> {
    conn.query_row(&format!("SELECT {PAGE_COLS} FROM booking_pages WHERE slug = ?1"), [slug], page_row).optional().map_err(DbError::from)
}

pub fn count_pages(conn: &Connection) -> DbResult<i64> {
    conn.query_row("SELECT COUNT(*) FROM booking_pages", [], |r| r.get(0)).map_err(DbError::from)
}

pub fn insert_page(conn: &Connection, slug: &str, f: &PageFields, now: i64) -> DbResult<Page> {
    conn.execute(
        "INSERT INTO booking_pages (slug, calendar_id, mode, title, description, enabled, audience, allowed, rules, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
        params![
            slug,
            f.calendar_id,
            f.mode.as_str(),
            f.title,
            f.description,
            f.enabled as i64,
            f.audience.as_str(),
            serde_json::to_string(&f.allowed).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&f.rules)?,
            now
        ],
    )?;
    page(conn, conn.last_insert_rowid())?.ok_or_else(|| DbError::no_row("page not found after insert"))
}

pub fn update_page(conn: &Connection, id: i64, f: &PageFields, now: i64) -> DbResult<Option<Page>> {
    let n = conn
        .execute(
            "UPDATE booking_pages SET calendar_id = ?2, mode = ?3, title = ?4, description = ?5, enabled = ?6, audience = ?7,
                 allowed = ?8, rules = ?9, updated_at = ?10 WHERE id = ?1",
            params![
                id,
                f.calendar_id,
                f.mode.as_str(),
                f.title,
                f.description,
                f.enabled as i64,
                f.audience.as_str(),
                serde_json::to_string(&f.allowed).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(&f.rules)?,
                now
            ],
        )?;
    if n == 0 {
        return Ok(None);
    }
    page(conn, id)
}

pub fn delete_page(conn: &Connection, id: i64) -> DbResult<Option<String>> {
    let slug: Option<String> = conn.query_row("SELECT slug FROM booking_pages WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    conn.execute("DELETE FROM booking_pages WHERE id = ?1", [id])?;
    Ok(slug)
}

/// Whether `id` is one of the user's own calendars.
pub fn own_calendar(conn: &Connection, id: i64) -> DbResult<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM calendars WHERE id = ?1)", [id], |r| r.get(0)).map_err(DbError::from)
}

/// The name of one of the user's calendars ('' for the unnamed default).
pub fn calendar_name(conn: &Connection, id: i64) -> DbResult<Option<String>> {
    conn.query_row("SELECT name FROM calendars WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(DbError::from)
}

// ---------------------------------------------------------------------------
// Bookings
// ---------------------------------------------------------------------------

/// A booking's time: start and end.
pub type Span = (DateTime<Utc>, DateTime<Utc>);

/// The states that hold a place.
pub const HOLDING: &str = "('unverified', 'pending', 'confirmed')";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Booking {
    pub id: String,
    pub page_id: i64,
    pub start_at: i64,
    pub end_at: i64,
    pub status: String,
    pub name: String,
    pub email: String,
    #[serde(skip)]
    pub booker_hash: Option<String>,
    pub booker_login: Option<String>,
    pub time_zone: Option<String>,
    pub note: String,
    #[serde(skip)]
    pub event_id: Option<String>,
    #[serde(skip)]
    pub secret_hash: String,
    #[serde(skip)]
    pub verify_hash: Option<String>,
    #[serde(skip)]
    pub hold_until: Option<i64>,
    pub cancelled_by: Option<String>,
    pub created_at: i64,
    /// The answers to the page's questions (#330).
    pub answers: Vec<Answer>,
    /// The guests invited with the booker once the booking counts.
    pub guests: Vec<String>,
    /// When the booker accepted the page's policy, and its text and address then.
    pub consent_at: Option<i64>,
    pub consent_text: Option<String>,
    pub consent_url: Option<String>,
    /// The interface language the booker booked in (V186): their mails
    /// are in it (`crate::mail_text`); none, the owner's.
    #[serde(skip)]
    pub language: Option<String>,
}

impl Booking {
    pub fn start(&self) -> DateTime<Utc> {
        DateTime::from_timestamp(self.start_at, 0).unwrap_or_default()
    }

    pub fn end(&self) -> DateTime<Utc> {
        DateTime::from_timestamp(self.end_at, 0).unwrap_or_default()
    }

    /// Holds a place at `now`.
    pub fn holds(&self, now: i64) -> bool {
        match self.status.as_str() {
            "pending" | "confirmed" => true,
            "unverified" => self.hold_until.is_some_and(|h| h > now),
            _ => false,
        }
    }
}

const BOOKING_COLS: &str = "id, page_id, start_at, end_at, status, name, email, booker_hash, booker_login, time_zone, note, event_id, secret_hash, verify_hash, hold_until, cancelled_by, created_at, answers, guests, consent_at, consent_text, consent_url, language";

fn booking_row(r: &rusqlite::Row) -> rusqlite::Result<Booking> {
    Ok(Booking {
        id: r.get(0)?,
        page_id: r.get(1)?,
        start_at: r.get(2)?,
        end_at: r.get(3)?,
        status: r.get(4)?,
        name: r.get(5)?,
        email: r.get(6)?,
        booker_hash: r.get(7)?,
        booker_login: r.get(8)?,
        time_zone: r.get(9)?,
        note: r.get(10)?,
        event_id: r.get(11)?,
        secret_hash: r.get(12)?,
        verify_hash: r.get(13)?,
        hold_until: r.get(14)?,
        cancelled_by: r.get(15)?,
        created_at: r.get(16)?,
        answers: serde_json::from_str(&r.get::<_, String>(17)?).unwrap_or_default(),
        guests: serde_json::from_str(&r.get::<_, String>(18)?).unwrap_or_default(),
        consent_at: r.get(19)?,
        consent_text: r.get(20)?,
        consent_url: r.get(21)?,
        language: r.get(22)?,
    })
}

pub fn booking(conn: &Connection, id: &str) -> DbResult<Option<Booking>> {
    conn.query_row(&format!("SELECT {BOOKING_COLS} FROM bookings WHERE id = ?1"), [id], booking_row).optional().map_err(DbError::from)
}

/// A page's bookings starting from `since`, earliest first (at most `limit`).
pub fn bookings_of_page(conn: &Connection, page: i64, since: i64, limit: usize) -> DbResult<Vec<Booking>> {
    let mut st = conn
        .prepare(&format!("SELECT {BOOKING_COLS} FROM bookings WHERE page_id = ?1 AND end_at >= ?2 ORDER BY start_at LIMIT ?3"))?;
    let rows = st.query_map(params![page, since, limit as i64], booking_row)?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// Per page, its bookings not over yet at `now` that hold a place (approved
/// or waiting for approval), and how many of them wait for approval.
pub fn coming_counts(conn: &Connection, now: i64) -> DbResult<std::collections::HashMap<i64, (i64, i64)>> {
    let mut st = conn.prepare(
        "SELECT page_id, COUNT(*), SUM(status = 'pending') FROM bookings
         WHERE end_at > ?1 AND status IN ('pending', 'confirmed') GROUP BY page_id",
    )?;
    let rows = st.query_map([now], |r| Ok((r.get::<_, i64>(0)?, (r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// Places held on a page overlapping `[from, to)` at `now`.
pub fn held(conn: &Connection, page: i64, from: i64, to: i64, now: i64) -> DbResult<Vec<Span>> {
    let mut st = conn
        .prepare(&format!(
            "SELECT start_at, end_at FROM bookings WHERE page_id = ?1 AND start_at < ?3 AND end_at > ?2
               AND status IN {HOLDING} AND (status != 'unverified' OR hold_until > ?4)"
        ))?;
    let rows = st
        .query_map(params![page, from, to, now], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (s, e) = row?;
        if let (Some(s), Some(e)) = (DateTime::from_timestamp(s, 0), DateTime::from_timestamp(e, 0)) {
            out.push((s, e));
        }
    }
    Ok(out)
}

/// Who a booker is for the limits: a signed-in user by their data
/// directory, anyone else by their address.
#[derive(Debug, Clone)]
pub enum Who {
    User(String),
    Email(String),
}

/// The booker's bookings on a page that hold a place at `now`.
pub fn mine(conn: &Connection, page: i64, who: &Who, now: i64) -> DbResult<Vec<Span>> {
    let (cond, key) = match who {
        Who::User(h) => ("booker_hash = ?2", h.as_str()),
        Who::Email(e) => ("booker_hash IS NULL AND email = ?2", e.as_str()),
    };
    let mut st = conn
        .prepare(&format!(
            "SELECT start_at, end_at FROM bookings WHERE page_id = ?1 AND {cond}
               AND status IN {HOLDING} AND (status != 'unverified' OR hold_until > ?3)"
        ))?;
    let rows = st.query_map(params![page, key, now], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (s, e) = row?;
        out.push((DateTime::from_timestamp(s, 0).unwrap_or_default(), DateTime::from_timestamp(e, 0).unwrap_or_default()));
    }
    Ok(out)
}

/// The addresses of the page's unconfirmed bookings that still hold a place
/// (at most [`super::MAX_UNVERIFIED_PER_PAGE`] are let in, so few).
pub fn unverified_addresses(conn: &Connection, page: i64, now: i64) -> DbResult<Vec<String>> {
    let mut st = conn.prepare("SELECT email FROM bookings WHERE page_id = ?1 AND status = 'unverified' AND hold_until > ?2")?;
    let rows = st.query_map(params![page, now], |r| r.get(0))?;
    rows.collect::<Result<Vec<String>, _>>().map_err(DbError::from)
}

/// Bookings made on the page since `since` that counted: not those still
/// waiting for their address to be confirmed, nor those whose hold ran out
/// (they are limited apart, and must not use up the page's hour).
pub fn made_since(conn: &Connection, page: i64, since: i64) -> DbResult<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM bookings WHERE page_id = ?1 AND created_at >= ?2 AND status NOT IN ('unverified', 'expired')",
        params![page, since],
        |r| r.get(0),
    )
    .map_err(DbError::from)
}

/// How long an unconfirmed booking's answers and guests are kept after its
/// hold ran out (seconds): its link still books a free time until then.
pub const EXPIRED_KEPT_SECS: i64 = 7 * 86_400;

/// Unconfirmed bookings whose hold ran out are 'expired'. A week after
/// that, what their bookers wrote goes (#330): the answers, the guests and
/// the confirmation link, which would otherwise book without them.
pub fn expire(conn: &Connection, now: i64) -> DbResult<usize> {
    let n = conn.execute("UPDATE bookings SET status = 'expired', updated_at = ?1 WHERE status = 'unverified' AND hold_until <= ?1", [now])?;
    conn.execute(
        "UPDATE bookings SET answers = '[]', guests = '[]', verify_hash = NULL
         WHERE status = 'expired' AND verify_hash IS NOT NULL AND updated_at <= ?1",
        [now - EXPIRED_KEPT_SECS],
    )?;
    Ok(n)
}

/// Guests of the bookings made on the page since `since` that count or still
/// wait for their booker's confirmation (`MAX_GUESTS_PER_HOUR`).
pub fn guests_since(conn: &Connection, page: i64, since: i64, now: i64) -> DbResult<i64> {
    conn.query_row(
        "SELECT COALESCE(SUM(json_array_length(guests)), 0) FROM bookings WHERE page_id = ?1 AND created_at >= ?2
           AND (status NOT IN ('unverified', 'expired') OR (status = 'unverified' AND hold_until > ?3))",
        params![page, since, now],
        |r| r.get(0),
    )
    .map_err(DbError::from)
}

pub struct NewBooking<'a> {
    pub id: &'a str,
    pub page_id: i64,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub status: &'a str,
    pub name: &'a str,
    pub email: &'a str,
    pub booker: Option<(&'a str, &'a str)>,
    pub time_zone: Option<&'a str>,
    pub note: &'a str,
    pub secret_hash: &'a str,
    pub verify_hash: Option<&'a str>,
    pub hold_until: Option<i64>,
    pub answers: &'a [Answer],
    pub guests: &'a [String],
    /// The policy accepted: (text, address), accepted at `now`.
    pub consent: Option<(&'a str, &'a str)>,
    /// The booker's interface language (`crate::mail_text::given`).
    pub language: Option<&'a str>,
}

pub fn insert_booking(conn: &Connection, b: &NewBooking, now: i64) -> DbResult<()> {
    conn.execute(
        "INSERT INTO bookings (id, page_id, start_at, end_at, status, name, email, booker_hash, booker_login, time_zone, note,
                               secret_hash, verify_hash, hold_until, created_at, updated_at, answers, guests, consent_at, consent_text, consent_url, language)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
        params![
            b.id,
            b.page_id,
            b.start.timestamp(),
            b.end.timestamp(),
            b.status,
            b.name,
            b.email,
            b.booker.map(|x| x.0),
            b.booker.map(|x| x.1),
            b.time_zone,
            b.note,
            b.secret_hash,
            b.verify_hash,
            b.hold_until,
            now,
            serde_json::to_string(b.answers)?,
            serde_json::to_string(b.guests)?,
            b.consent.map(|_| now),
            b.consent.map(|c| c.0),
            b.consent.map(|c| c.1),
            b.language,
        ],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

/// A booking's new status. A cancelled or declined one keeps no answers
/// and no guests (#330): what its booker wrote goes with it.
pub fn set_status(conn: &Connection, id: &str, status: &str, cancelled_by: Option<&str>, now: i64) -> DbResult<()> {
    conn.execute(
        "UPDATE bookings SET status = ?2, cancelled_by = COALESCE(?3, cancelled_by), verify_hash = NULL, hold_until = NULL, updated_at = ?4,
             answers = CASE WHEN ?2 IN ('cancelled', 'declined') THEN '[]' ELSE answers END,
             guests = CASE WHEN ?2 IN ('cancelled', 'declined') THEN '[]' ELSE guests END
         WHERE id = ?1",
        params![id, status, cancelled_by, now],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

pub fn set_event(conn: &Connection, id: &str, event: Option<&str>) -> DbResult<()> {
    conn.execute("UPDATE bookings SET event_id = ?2 WHERE id = ?1", params![id, event]).map(|_| ()).map_err(DbError::from)
}

pub fn set_times(conn: &Connection, id: &str, start: DateTime<Utc>, end: DateTime<Utc>, now: i64) -> DbResult<()> {
    conn.execute(
        "UPDATE bookings SET start_at = ?2, end_at = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, start.timestamp(), end.timestamp(), now],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

/// The page's title when `event` is the event of a booking whose
/// invitations carry only that (`mail::object_of`): one with guests (#330),
/// or one booked with the link on a page that books at once (no verify
/// token was stored), whose address nobody confirmed.
pub fn page_only(conn: &Connection, event: &str) -> DbResult<Option<String>> {
    conn.query_row(
        "SELECT p.title FROM bookings b JOIN booking_pages p ON p.id = b.page_id
         WHERE b.event_id = ?1 AND (b.guests != '[]' OR (b.booker_hash IS NULL AND b.verify_hash IS NULL))",
        [event],
        |r| r.get(0),
    )
    .optional()
    .map_err(DbError::from)
}

/// Whether the event a booking made is still in the calendar.
pub fn event_exists(conn: &Connection, event: &str) -> DbResult<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM calendar_events WHERE id = ?1)", [event], |r| r.get(0)).map_err(DbError::from)
}

/// Bookings whose event the owner deleted in the calendar are cancelled
/// by the owner (the calendar already told the booker), their answers and
/// guests gone as with any cancellation.
pub fn settle_deleted_events(conn: &Connection, page: i64, now: i64) -> DbResult<usize> {
    conn.execute(
        "UPDATE bookings SET status = 'cancelled', cancelled_by = 'owner', updated_at = ?2, answers = '[]', guests = '[]'
         WHERE page_id = ?1 AND status IN ('pending', 'confirmed') AND event_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM calendar_events e WHERE e.id = bookings.event_id)",
        params![page, now],
    )
    .map_err(DbError::from)
}

// ---------------------------------------------------------------------------
// Share links
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CalendarLink {
    pub id: i64,
    pub token: String,
    pub calendar_id: i64,
    pub level: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

fn link_row(r: &rusqlite::Row) -> rusqlite::Result<CalendarLink> {
    Ok(CalendarLink { id: r.get(0)?, token: r.get(1)?, calendar_id: r.get(2)?, level: r.get(3)?, created_at: r.get(4)?, last_used_at: r.get(5)? })
}

const LINK_COLS: &str = "id, token, calendar_id, level, created_at, last_used_at";

pub fn links(conn: &Connection) -> DbResult<Vec<CalendarLink>> {
    let mut st = conn.prepare(&format!("SELECT {LINK_COLS} FROM calendar_links ORDER BY calendar_id, id"))?;
    let rows = st.query_map([], link_row)?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

pub fn link_by_token(conn: &Connection, token: &str) -> DbResult<Option<CalendarLink>> {
    conn.query_row(&format!("SELECT {LINK_COLS} FROM calendar_links WHERE token = ?1"), [token], link_row).optional().map_err(DbError::from)
}

pub fn count_links(conn: &Connection, calendar: i64) -> DbResult<i64> {
    conn.query_row("SELECT COUNT(*) FROM calendar_links WHERE calendar_id = ?1", [calendar], |r| r.get(0)).map_err(DbError::from)
}

pub fn insert_link(conn: &Connection, token: &str, calendar: i64, level: &str, now: i64) -> DbResult<CalendarLink> {
    conn.execute("INSERT INTO calendar_links (token, calendar_id, level, created_at) VALUES (?1, ?2, ?3, ?4)", params![token, calendar, level, now])?;
    let id = conn.last_insert_rowid();
    conn.query_row(&format!("SELECT {LINK_COLS} FROM calendar_links WHERE id = ?1"), [id], link_row).map_err(DbError::from)
}

pub fn delete_link(conn: &Connection, id: i64) -> DbResult<Option<String>> {
    let token: Option<String> = conn.query_row("SELECT token FROM calendar_links WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    conn.execute("DELETE FROM calendar_links WHERE id = ?1", [id])?;
    Ok(token)
}

/// Notes a link's use, at most hourly.
pub fn touch_link(conn: &Connection, id: i64, now: i64) -> DbResult<()> {
    conn.execute("UPDATE calendar_links SET last_used_at = ?2 WHERE id = ?1 AND (last_used_at IS NULL OR last_used_at < ?2 - 3600)", params![id, now])
        .map(|_| ())
        .map_err(DbError::from)
}

// ---------------------------------------------------------------------------
// The server database
// ---------------------------------------------------------------------------

/// The owner of a public address of `kind` ('page' or 'calendar'): (hash, login).
/// The users who have a booking page (for the sweep).
pub fn page_owners(conn: &Connection) -> DbResult<Vec<String>> {
    let mut st = conn.prepare("SELECT DISTINCT owner_hash FROM booking_links WHERE kind = 'page'")?;
    let rows = st.query_map([], |r| r.get(0))?;
    rows.collect::<Result<Vec<String>, _>>().map_err(DbError::from)
}

pub fn owner_of(conn: &Connection, token: &str, kind: &str) -> DbResult<Option<(String, String)>> {
    conn.query_row("SELECT owner_hash, owner_login FROM booking_links WHERE token = ?1 AND kind = ?2", params![token, kind], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(DbError::from)
}

pub fn add_address(conn: &Connection, token: &str, kind: &str, owner_hash: &str, owner_login: &str, now: i64) -> DbResult<()> {
    conn.execute(
        "INSERT INTO booking_links (token, kind, owner_hash, owner_login, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![token, kind, owner_hash, owner_login, now],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

pub fn remove_address(conn: &Connection, token: &str, owner_hash: &str) -> DbResult<()> {
    conn.execute("DELETE FROM booking_links WHERE token = ?1 AND owner_hash = ?2", params![token, owner_hash]).map(|_| ()).map_err(DbError::from)
}

pub fn index_booking(conn: &Connection, owner_hash: &str, booking: &str, booker_hash: &str, now: i64) -> DbResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO booking_index (owner_hash, booking_id, booker_hash, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![owner_hash, booking, booker_hash, now],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

/// A signed-in booker's bookings: (owner, booking), newest first.
pub fn indexed(conn: &Connection, booker_hash: &str, limit: usize) -> DbResult<Vec<(String, String)>> {
    let mut st = conn
        .prepare("SELECT owner_hash, booking_id FROM booking_index WHERE booker_hash = ?1 ORDER BY created_at DESC LIMIT ?2")?;
    let rows = st.query_map(params![booker_hash, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// The owner of a signed-in booker's booking.
pub fn indexed_owner(conn: &Connection, booker_hash: &str, booking: &str) -> DbResult<Option<String>> {
    conn.query_row("SELECT owner_hash FROM booking_index WHERE booker_hash = ?1 AND booking_id = ?2", params![booker_hash, booking], |r| r.get(0))
        .optional()
        .map_err(DbError::from)
}

/// The user's data was deleted: their public addresses go (their meeting
/// polls' too, #328), the index of bookings on their pages and of their own
/// bookings elsewhere, and the teams of their pages and their places on
/// others' (#331).
pub fn forget_user(conn: &Connection, user_hash: &str) -> DbResult<()> {
    conn.execute("DELETE FROM booking_links WHERE owner_hash = ?1", [user_hash])?;
    conn.execute("DELETE FROM poll_links WHERE owner_hash = ?1", [user_hash])?;
    conn.execute("DELETE FROM booking_index WHERE owner_hash = ?1 OR booker_hash = ?1", [user_hash])?;
    conn.execute("DELETE FROM booking_team_members WHERE owner_hash = ?1 OR member_hash = ?1", [user_hash])?;
    Ok(())
}

/// The data directory `from` became `to` (LOGIN_CASE): the rows follow.
pub fn move_user(conn: &Connection, from: &str, to: &str) -> DbResult<()> {
    for q in [
        "UPDATE booking_links SET owner_hash = ?2 WHERE owner_hash = ?1",
        "UPDATE booking_index SET owner_hash = ?2 WHERE owner_hash = ?1",
        "UPDATE booking_index SET booker_hash = ?2 WHERE booker_hash = ?1",
        "UPDATE booking_team_members SET owner_hash = ?2 WHERE owner_hash = ?1",
        "UPDATE booking_team_members SET member_hash = ?2 WHERE member_hash = ?1",
        "UPDATE poll_links SET owner_hash = ?2 WHERE owner_hash = ?1",
    ] {
        conn.execute(q, params![from, to])?;
    }
    Ok(())
}
