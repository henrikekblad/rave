//! Rows of meeting polls in the organiser's database (V183), and the server
//! database's map from a poll's slug to its organiser (server V031).

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::{Answer, Audience};
use crate::db::{DbError, DbResult};

// ---------------------------------------------------------------------------
// Polls
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Poll {
    pub id: i64,
    pub slug: String,
    pub calendar_id: i64,
    pub title: String,
    pub description: String,
    pub location: String,
    pub time_zone: String,
    pub audience: Audience,
    pub show_votes: bool,
    pub deadline: Option<i64>,
    pub auto_pick: bool,
    /// `open`, `closed` or `decided`.
    pub status: String,
    pub chosen_option: Option<i64>,
    #[serde(skip)]
    pub event_id: Option<String>,
    #[serde(skip)]
    pub reminded_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Poll {
    /// Voting is possible at `now`: open, and its deadline (if any) ahead.
    pub fn voting(&self, now: i64) -> bool {
        self.status == "open" && self.deadline.is_none_or(|d| d > now)
    }
}

const POLL_COLS: &str =
    "id, slug, calendar_id, title, description, location, time_zone, audience, show_votes, deadline, auto_pick, status, chosen_option, event_id, reminded_at, created_at, updated_at";

fn poll_row(r: &rusqlite::Row) -> rusqlite::Result<Poll> {
    let audience: String = r.get(7)?;
    Ok(Poll {
        id: r.get(0)?,
        slug: r.get(1)?,
        calendar_id: r.get(2)?,
        title: r.get(3)?,
        description: r.get(4)?,
        location: r.get(5)?,
        time_zone: r.get(6)?,
        audience: Audience::parse(&audience).unwrap_or(Audience::Invited),
        show_votes: r.get::<_, i64>(8)? != 0,
        deadline: r.get(9)?,
        auto_pick: r.get::<_, i64>(10)? != 0,
        status: r.get(11)?,
        chosen_option: r.get(12)?,
        event_id: r.get(13)?,
        reminded_at: r.get(14)?,
        created_at: r.get(15)?,
        updated_at: r.get(16)?,
    })
}

/// What a poll is made or changed with (validated by the caller).
#[derive(Debug, Clone)]
pub struct PollFields {
    pub calendar_id: i64,
    pub title: String,
    pub description: String,
    pub location: String,
    pub time_zone: String,
    pub audience: Audience,
    pub show_votes: bool,
    pub deadline: Option<i64>,
    pub auto_pick: bool,
}

pub fn polls(conn: &Connection) -> DbResult<Vec<Poll>> {
    let mut st = conn.prepare(&format!("SELECT {POLL_COLS} FROM polls ORDER BY created_at DESC, id DESC"))?;
    let rows = st.query_map([], poll_row)?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

pub fn poll(conn: &Connection, id: i64) -> DbResult<Option<Poll>> {
    conn.query_row(&format!("SELECT {POLL_COLS} FROM polls WHERE id = ?1"), [id], poll_row).optional().map_err(DbError::from)
}

pub fn poll_by_slug(conn: &Connection, slug: &str) -> DbResult<Option<Poll>> {
    conn.query_row(&format!("SELECT {POLL_COLS} FROM polls WHERE slug = ?1"), [slug], poll_row).optional().map_err(DbError::from)
}

pub fn count_polls(conn: &Connection) -> DbResult<i64> {
    conn.query_row("SELECT COUNT(*) FROM polls", [], |r| r.get(0)).map_err(DbError::from)
}

pub fn insert_poll(conn: &Connection, slug: &str, f: &PollFields, now: i64) -> DbResult<Poll> {
    conn.execute(
        "INSERT INTO polls (slug, calendar_id, title, description, location, time_zone, audience, show_votes, deadline, auto_pick, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
        params![slug, f.calendar_id, f.title, f.description, f.location, f.time_zone, f.audience.as_str(), f.show_votes as i64, f.deadline, f.auto_pick as i64, now],
    )?;
    poll(conn, conn.last_insert_rowid())?.ok_or_else(|| DbError::no_row("poll not found after insert"))
}

/// Change a poll's fields; a deadline moved lets the reminder go again.
pub fn update_poll(conn: &Connection, id: i64, f: &PollFields, now: i64) -> DbResult<Option<Poll>> {
    let n = conn.execute(
        "UPDATE polls SET calendar_id = ?2, title = ?3, description = ?4, location = ?5, time_zone = ?6, audience = ?7, show_votes = ?8,
             reminded_at = CASE WHEN deadline IS ?9 THEN reminded_at ELSE NULL END, deadline = ?9, auto_pick = ?10, updated_at = ?11
         WHERE id = ?1",
        params![id, f.calendar_id, f.title, f.description, f.location, f.time_zone, f.audience.as_str(), f.show_votes as i64, f.deadline, f.auto_pick as i64, now],
    )?;
    if n == 0 {
        return Ok(None);
    }
    poll(conn, id)
}

pub fn delete_poll(conn: &Connection, id: i64) -> DbResult<Option<String>> {
    let slug: Option<String> = conn.query_row("SELECT slug FROM polls WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    conn.execute("DELETE FROM polls WHERE id = ?1", [id])?;
    Ok(slug)
}

pub fn set_status(conn: &Connection, id: i64, status: &str, chosen: Option<i64>, event: Option<&str>, now: i64) -> DbResult<()> {
    conn.execute("UPDATE polls SET status = ?2, chosen_option = ?3, event_id = ?4, updated_at = ?5 WHERE id = ?1", params![id, status, chosen, event, now])?;
    Ok(())
}

pub fn set_reminded(conn: &Connection, id: i64, now: i64) -> DbResult<()> {
    conn.execute("UPDATE polls SET reminded_at = ?2 WHERE id = ?1", params![id, now])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollOption {
    pub id: i64,
    pub start_at: i64,
    pub end_at: i64,
}

pub fn options(conn: &Connection, poll: i64) -> DbResult<Vec<PollOption>> {
    let mut st = conn.prepare("SELECT id, start_at, end_at FROM poll_options WHERE poll_id = ?1 ORDER BY start_at, id")?;
    let rows = st.query_map([poll], |r| Ok(PollOption { id: r.get(0)?, start_at: r.get(1)?, end_at: r.get(2)? }))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// The poll's options become `wanted` ((start, end), in any order): those
/// already there stay with their answers, the others go (with theirs), the
/// new ones are added. Returns the ids that went.
pub fn set_options(conn: &Connection, poll: i64, wanted: &[(i64, i64)]) -> DbResult<Vec<i64>> {
    let have = options(conn, poll)?;
    let mut gone = Vec::new();
    for o in &have {
        if !wanted.contains(&(o.start_at, o.end_at)) {
            conn.execute("DELETE FROM poll_options WHERE id = ?1", [o.id])?;
            gone.push(o.id);
        }
    }
    for (s, e) in wanted {
        if !have.iter().any(|o| (o.start_at, o.end_at) == (*s, *e)) {
            conn.execute("INSERT INTO poll_options (poll_id, start_at, end_at) VALUES (?1, ?2, ?3)", params![poll, s, e])?;
        }
    }
    Ok(gone)
}

// ---------------------------------------------------------------------------
// Participants and their answers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Participant {
    pub id: i64,
    pub poll_id: i64,
    pub name: String,
    pub email: Option<String>,
    pub email_pending: Option<String>,
    pub verify_hash: Option<String>,
    pub invited: bool,
    pub required: bool,
    pub token_hash: Option<String>,
    pub user_hash: Option<String>,
    pub user_login: Option<String>,
    pub hold: bool,
    pub answered_at: Option<i64>,
    pub reminded_at: Option<i64>,
    pub created_at: i64,
    /// The interface language they last answered in (V186): their mails
    /// are in it (`crate::mail_text`); none, the organiser's.
    pub language: Option<String>,
}

const PARTICIPANT_COLS: &str =
    "id, poll_id, name, email, email_pending, verify_hash, invited, required, token_hash, user_hash, user_login, hold, answered_at, reminded_at, created_at, language";

fn participant_row(r: &rusqlite::Row) -> rusqlite::Result<Participant> {
    Ok(Participant {
        id: r.get(0)?,
        poll_id: r.get(1)?,
        name: r.get(2)?,
        email: r.get(3)?,
        email_pending: r.get(4)?,
        verify_hash: r.get(5)?,
        invited: r.get::<_, i64>(6)? != 0,
        required: r.get::<_, i64>(7)? != 0,
        token_hash: r.get(8)?,
        user_hash: r.get(9)?,
        user_login: r.get(10)?,
        hold: r.get::<_, i64>(11)? != 0,
        answered_at: r.get(12)?,
        reminded_at: r.get(13)?,
        created_at: r.get(14)?,
        language: r.get(15)?,
    })
}

pub fn participants(conn: &Connection, poll: i64) -> DbResult<Vec<Participant>> {
    let mut st = conn.prepare(&format!("SELECT {PARTICIPANT_COLS} FROM poll_participants WHERE poll_id = ?1 ORDER BY id"))?;
    let rows = st.query_map([poll], participant_row)?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// A participant of `poll` (none of another poll's).
pub fn participant(conn: &Connection, poll: i64, id: i64) -> DbResult<Option<Participant>> {
    conn.query_row(&format!("SELECT {PARTICIPANT_COLS} FROM poll_participants WHERE id = ?1 AND poll_id = ?2"), params![id, poll], participant_row)
        .optional()
        .map_err(DbError::from)
}

pub fn participant_of_user(conn: &Connection, poll: i64, user_hash: &str) -> DbResult<Option<Participant>> {
    conn.query_row(&format!("SELECT {PARTICIPANT_COLS} FROM poll_participants WHERE poll_id = ?1 AND user_hash = ?2"), params![poll, user_hash], participant_row)
        .optional()
        .map_err(DbError::from)
}

pub fn count_participants(conn: &Connection, poll: i64) -> DbResult<i64> {
    conn.query_row("SELECT COUNT(*) FROM poll_participants WHERE poll_id = ?1", [poll], |r| r.get(0)).map_err(DbError::from)
}

/// Participants with the link (not invited, not users) who joined since `since`.
pub fn joined_since(conn: &Connection, poll: i64, since: i64) -> DbResult<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM poll_participants WHERE poll_id = ?1 AND invited = 0 AND user_hash IS NULL AND created_at >= ?2",
        params![poll, since],
        |r| r.get(0),
    )
    .map_err(DbError::from)
}

/// The addresses of the poll waiting for their confirmation.
pub fn pending_addresses(conn: &Connection, poll: i64) -> DbResult<Vec<String>> {
    let mut st = conn.prepare("SELECT email_pending FROM poll_participants WHERE poll_id = ?1 AND email_pending IS NOT NULL")?;
    let rows = st.query_map([poll], |r| r.get(0))?;
    rows.collect::<Result<Vec<String>, _>>().map_err(DbError::from)
}

/// How long a confirmation mail counts against the poll's caps (seconds).
pub const CONFIRMATION_MAILS_WINDOW: i64 = 24 * 3600;

/// The confirmation mails the poll sent in the last day that are still
/// unconfirmed: in all, and to `mailbox` (V185).
pub fn confirmation_mails(conn: &Connection, poll: i64, mailbox: &str, now: i64) -> DbResult<(usize, usize)> {
    conn.execute("DELETE FROM poll_confirmation_mails WHERE poll_id = ?1 AND sent_at < ?2", params![poll, now - CONFIRMATION_MAILS_WINDOW])?;
    conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(mailbox = ?2), 0) FROM poll_confirmation_mails WHERE poll_id = ?1",
        params![poll, mailbox],
        |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as usize)),
    )
    .map_err(DbError::from)
}

pub fn add_confirmation_mail(conn: &Connection, poll: i64, participant: i64, mailbox: &str, now: i64) -> DbResult<()> {
    conn.execute("INSERT INTO poll_confirmation_mails (poll_id, participant_id, mailbox, sent_at) VALUES (?1, ?2, ?3, ?4)", params![poll, participant, mailbox, now])?;
    Ok(())
}

/// The participant confirmed an address in `mailbox`: its mails stop counting.
pub fn confirmed_mails(conn: &Connection, participant: i64, mailbox: &str) -> DbResult<()> {
    conn.execute("DELETE FROM poll_confirmation_mails WHERE participant_id = ?1 AND mailbox = ?2", params![participant, mailbox])?;
    Ok(())
}

pub struct NewParticipant<'a> {
    pub poll_id: i64,
    pub name: &'a str,
    pub email: Option<&'a str>,
    pub invited: bool,
    pub required: bool,
    pub token_hash: Option<&'a str>,
    pub user: Option<(&'a str, &'a str)>,
}

pub fn insert_participant(conn: &Connection, p: &NewParticipant, now: i64) -> DbResult<i64> {
    conn.execute(
        "INSERT INTO poll_participants (poll_id, name, email, invited, required, token_hash, user_hash, user_login, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![p.poll_id, p.name, p.email, p.invited as i64, p.required as i64, p.token_hash, p.user.map(|u| u.0), p.user.map(|u| u.1), now],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn set_name(conn: &Connection, id: i64, name: &str) -> DbResult<()> {
    conn.execute("UPDATE poll_participants SET name = ?2 WHERE id = ?1", params![id, name])?;
    Ok(())
}

/// The interface language the participant answered in (`crate::mail_text::given`).
pub fn set_language(conn: &Connection, id: i64, language: &str) -> DbResult<()> {
    conn.execute("UPDATE poll_participants SET language = ?2 WHERE id = ?1", params![id, language])?;
    Ok(())
}

pub fn set_token(conn: &Connection, id: i64, token_hash: &str) -> DbResult<()> {
    conn.execute("UPDATE poll_participants SET token_hash = ?2 WHERE id = ?1", params![id, token_hash])?;
    Ok(())
}

pub fn set_required(conn: &Connection, poll: i64, id: i64, required: bool) -> DbResult<bool> {
    Ok(conn.execute("UPDATE poll_participants SET required = ?3 WHERE id = ?1 AND poll_id = ?2", params![id, poll, required as i64])? > 0)
}

pub fn set_hold(conn: &Connection, id: i64, hold: bool) -> DbResult<()> {
    conn.execute("UPDATE poll_participants SET hold = ?2 WHERE id = ?1", params![id, hold as i64])?;
    Ok(())
}

pub fn set_reminded_participant(conn: &Connection, id: i64, now: i64) -> DbResult<()> {
    conn.execute("UPDATE poll_participants SET reminded_at = ?2 WHERE id = ?1", params![id, now])?;
    Ok(())
}

/// An address typed with the link waits for its confirmation (`verify_hash`).
pub fn set_pending_email(conn: &Connection, id: i64, email: &str, verify_hash: &str) -> DbResult<()> {
    conn.execute("UPDATE poll_participants SET email_pending = ?2, verify_hash = ?3 WHERE id = ?1", params![id, email, verify_hash])?;
    Ok(())
}

/// The waiting address was confirmed: it is where the invitation goes.
pub fn confirm_email(conn: &Connection, id: i64) -> DbResult<()> {
    conn.execute("UPDATE poll_participants SET email = email_pending, email_pending = NULL, verify_hash = NULL WHERE id = ?1 AND email_pending IS NOT NULL", [id])?;
    Ok(())
}

pub fn delete_participant(conn: &Connection, poll: i64, id: i64) -> DbResult<bool> {
    Ok(conn.execute("DELETE FROM poll_participants WHERE id = ?1 AND poll_id = ?2", params![id, poll])? > 0)
}

/// A participant's answers become `answers` (options of the poll, checked
/// by the caller); they have answered from now on.
pub fn set_answers(conn: &Connection, participant: i64, answers: &[(i64, Answer)], now: i64) -> DbResult<()> {
    conn.execute("DELETE FROM poll_votes WHERE participant_id = ?1", [participant])?;
    for (option, answer) in answers {
        conn.execute("INSERT INTO poll_votes (participant_id, option_id, answer) VALUES (?1, ?2, ?3)", params![participant, option, answer.as_str()])?;
    }
    conn.execute("UPDATE poll_participants SET answered_at = ?2 WHERE id = ?1", params![participant, now])?;
    Ok(())
}

/// Every answer on the poll: participant → option → answer.
pub fn answers(conn: &Connection, poll: i64) -> DbResult<HashMap<i64, HashMap<i64, Answer>>> {
    let mut st = conn.prepare(
        "SELECT v.participant_id, v.option_id, v.answer FROM poll_votes v JOIN poll_participants p ON p.id = v.participant_id WHERE p.poll_id = ?1",
    )?;
    let rows = st.query_map([poll], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
    let mut out: HashMap<i64, HashMap<i64, Answer>> = HashMap::new();
    for row in rows {
        let (p, o, a) = row?;
        if let Some(a) = Answer::parse(&a) {
            out.entry(p).or_default().insert(o, a);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Comments
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Comment {
    pub id: i64,
    /// `None`: the organiser.
    pub participant_id: Option<i64>,
    pub body: String,
    pub created_at: i64,
}

pub fn comments(conn: &Connection, poll: i64) -> DbResult<Vec<Comment>> {
    let mut st = conn.prepare("SELECT id, participant_id, body, created_at FROM poll_comments WHERE poll_id = ?1 ORDER BY id")?;
    let rows = st.query_map([poll], |r| Ok(Comment { id: r.get(0)?, participant_id: r.get(1)?, body: r.get(2)?, created_at: r.get(3)? }))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

pub fn count_comments(conn: &Connection, poll: i64) -> DbResult<i64> {
    conn.query_row("SELECT COUNT(*) FROM poll_comments WHERE poll_id = ?1", [poll], |r| r.get(0)).map_err(DbError::from)
}

pub fn insert_comment(conn: &Connection, poll: i64, participant: Option<i64>, body: &str, now: i64) -> DbResult<()> {
    conn.execute("INSERT INTO poll_comments (poll_id, participant_id, body, created_at) VALUES (?1, ?2, ?3, ?4)", params![poll, participant, body, now])?;
    Ok(())
}

pub fn delete_comment(conn: &Connection, poll: i64, id: i64) -> DbResult<bool> {
    Ok(conn.execute("DELETE FROM poll_comments WHERE id = ?1 AND poll_id = ?2", params![id, poll])? > 0)
}

// ---------------------------------------------------------------------------
// A voter's tentative holds, in their own database
// ---------------------------------------------------------------------------

/// The users who hold times of this organiser's polls: (slug, their data
/// directory), read before the organiser's data is deleted.
pub fn user_holders(conn: &Connection) -> DbResult<Vec<(String, String)>> {
    let mut st = conn.prepare("SELECT p.slug, pp.user_hash FROM poll_participants pp JOIN polls p ON p.id = pp.poll_id WHERE pp.user_hash IS NOT NULL AND pp.hold = 1")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// The event source of a hold.
pub const HOLD_SOURCE: &str = "poll";

/// The uid prefix of a poll's holds: `poll-hold:<slug>:`.
pub fn hold_prefix(slug: &str) -> String {
    format!("poll-hold:{slug}:")
}

/// The user's holds of the poll `slug`: (event, option).
pub fn holds(conn: &Connection, slug: &str) -> DbResult<Vec<(String, i64)>> {
    let prefix = hold_prefix(slug);
    let mut st = conn.prepare("SELECT id, source_uid FROM calendar_events WHERE source = ?1 AND substr(source_uid, 1, ?2) = ?3")?;
    let rows = st.query_map(params![HOLD_SOURCE, prefix.len() as i64, prefix], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, uid) = row?;
        if let Some(option) = uid.strip_prefix(&prefix).and_then(|o| o.parse().ok()) {
            out.push((id, option));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The server database
// ---------------------------------------------------------------------------

/// The organiser of a poll: (hash, login).
pub fn owner_of(conn: &Connection, slug: &str) -> DbResult<Option<(String, String)>> {
    conn.query_row("SELECT owner_hash, owner_login FROM poll_links WHERE slug = ?1", [slug], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(DbError::from)
}

pub fn add_link(conn: &Connection, slug: &str, owner_hash: &str, owner_login: &str, due_at: i64, now: i64) -> DbResult<()> {
    conn.execute(
        "INSERT INTO poll_links (slug, owner_hash, owner_login, due_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![slug, owner_hash, owner_login, due_at, now],
    )?;
    Ok(())
}

pub fn remove_link(conn: &Connection, slug: &str, owner_hash: &str) -> DbResult<()> {
    conn.execute("DELETE FROM poll_links WHERE slug = ?1 AND owner_hash = ?2", params![slug, owner_hash])?;
    Ok(())
}

pub fn set_due(conn: &Connection, slug: &str, owner_hash: &str, due_at: i64) -> DbResult<()> {
    conn.execute("UPDATE poll_links SET due_at = ?3 WHERE slug = ?1 AND owner_hash = ?2", params![slug, owner_hash, due_at])?;
    Ok(())
}

/// Polls the sweep should look at by `now`: (slug, owner hash, owner login).
pub fn due(conn: &Connection, now: i64, limit: usize) -> DbResult<Vec<(String, String, String)>> {
    let mut st = conn.prepare("SELECT slug, owner_hash, owner_login FROM poll_links WHERE due_at <= ?1 ORDER BY due_at LIMIT ?2")?;
    let rows = st.query_map(params![now, limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}
