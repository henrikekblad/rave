//! What changed on a shared board since the user last looked (#65, #66;
//! docs/tasks.md "Changes since you last looked").
//!
//! - **Kept as it comes** (`board_changes`, V136): when a card's state event
//!   from someone else goes into the projection ([`note_state`]: made,
//!   assigned to the user, moved, other fields changed) and when someone
//!   else's comment on it arrives ([`note_comment`]), a row is noted, one per
//!   card and kind (a move keeps the column the card left first; moved back
//!   there, it is no move) and one per comment. "Someone else" is another
//!   member, or an MCP agent working with the user's own account: its card
//!   changes carry [`super::shared::VIA_KEY`] and its comments
//!   [`super::comments::VIA_KEY`]. The user's own changes are never noted.
//! - **Seen:** opening a card takes its rows away ([`card_seen`]); *Mark all
//!   as seen* takes the board's and sets its `seen_at` ([`board_seen`]). It
//!   is the server's, so every device shows the same. Comments the sync
//!   brings late (older than a few minutes) count only when newer than
//!   `seen_at`, so a board's history is no news when it first comes.
//! - **Visits:** when the user last had the board open ([`visit`],
//!   `board_visits`, V138), for the activity log's "since your last visit"
//!   divider; unlike `seen_at` it needs no *Mark all as seen*.
//! - **Shown:** each card's [`CardChange`] on its task ([`attach`]), and per
//!   board the number of changed cards on it ([`changed_count`]; the Tasks
//!   icon adds them up).
//! - **Lists that are not shared** (#313): only an MCP agent working with the
//!   user's account changes them besides the user, so only its changes are
//!   noted (`task_changes`, V179), per task. The store tells [`touch`] before
//!   it writes or removes a task: the agent's first change keeps how the task
//!   was (`task_change_before`), and anyone else's change first compares that
//!   with how the task is now and notes the difference, so the user's own
//!   change is never the agent's. What is not compared yet is compared when
//!   it is shown. Kinds, seeing and the counts are as on a shared board.

// Comments are noted by rave-boards' `worker` (feature `matrix`).

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{Map, Value};

use super::shared::{read_card, CardRead, Place, StateEvent, CARD_EVENT, PLACE_EVENT, VIA_KEY};
use crate::db::DbError;

/// New comments noted per card at most (shown as "99+").
pub const MAX_COMMENTS: i64 = 99;

/// What someone else changed on a card since the user last looked.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CardChange {
    /// Made since.
    pub new: bool,
    /// Assigned to the user.
    pub assigned: bool,
    /// Moved: the column (id) it was in before.
    pub moved_from: Option<String>,
    /// New comments.
    pub comments: i64,
    /// Other fields changed (title, notes, due date, priority, labels,
    /// milestone, links, other assignees).
    pub edited: bool,
    /// Who made the latest of these changes (Matrix ID); `agent`: an MCP
    /// agent with the user's own account.
    pub by: String,
    pub agent: bool,
    /// When (ms).
    pub at: i64,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The user's Matrix ID on a shared board; `None`: not a shared board.
fn me(conn: &Connection, list_id: i64) -> Result<Option<String>, DbError> {
    conn.query_row("SELECT user_id FROM board_rooms WHERE list_id = ?1", [list_id], |r| r.get(0)).optional().map_err(DbError::from)
}

/// Whether an event's content says an MCP agent made it.
fn agent_mark(content: &Value) -> bool {
    content.get(VIA_KEY).and_then(Value::as_str) == Some("agent")
}

/// When the user last marked the board as seen (noted now when not yet).
pub fn seen_at(conn: &Connection, list_id: i64) -> Result<i64, DbError> {
    conn.execute("INSERT OR IGNORE INTO board_seen (list_id, seen_at) VALUES (?1, ?2)", params![list_id, now_ms()])?;
    conn.query_row("SELECT seen_at FROM board_seen WHERE list_id = ?1", [list_id], |r| r.get(0)).map_err(DbError::from)
}

fn put(conn: &Connection, list_id: i64, card: &str, kind: &str, ev: &StateEvent, agent: bool) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO board_changes (list_id, card_id, kind, by, agent, ts) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (list_id, card_id, kind, ref) DO UPDATE SET by = excluded.by, agent = excluded.agent, ts = MAX(board_changes.ts, excluded.ts)",
        params![list_id, card, kind, ev.sender, agent as i64, ev.ts],
    )?;
    Ok(())
}

/// A card's rows go (deleted, or seen).
fn forget_card(conn: &Connection, list_id: i64, card: &str) -> Result<usize, DbError> {
    conn.execute("DELETE FROM board_changes WHERE list_id = ?1 AND card_id = ?2", params![list_id, card]).map_err(DbError::from)
}

/// A card's state event going into the projection (`before`: the content
/// held until now, `{}` for none): someone else's change is noted. Call it
/// in the transaction that holds the event.
pub fn note_state(conn: &Connection, list_id: i64, ev: &StateEvent, before: &Map<String, Value>) -> Result<(), DbError> {
    if ev.kind != CARD_EVENT && ev.kind != PLACE_EVENT {
        return Ok(());
    }
    let Some(me) = me(conn, list_id)? else { return Ok(()) };
    let card = ev.state_key.as_str();
    let agent = agent_mark(&ev.content);
    let others = ev.sender != me || agent;
    if ev.kind == CARD_EVENT {
        let CardRead::Card(after) = read_card(&ev.content) else {
            // Deleted (or unreadable): nothing left to show.
            forget_card(conn, list_id, card)?;
            return Ok(());
        };
        if !others {
            return Ok(());
        }
        let CardRead::Card(prev) = read_card(&Value::Object(before.clone())) else { return put(conn, list_id, card, "created", ev, agent) };
        let mine = |v: &[String]| v.contains(&me);
        if !me.is_empty() && mine(&after.assignees) && !mine(&prev.assignees) {
            put(conn, list_id, card, "assigned", ev, agent)?;
        }
        let rest = |v: &[String]| v.iter().filter(|a| **a != me).cloned().collect::<Vec<_>>();
        let edited = prev.title != after.title
            || prev.notes != after.notes
            || prev.due != after.due
            || prev.priority != after.priority
            || prev.labels != after.labels
            || prev.milestone != after.milestone
            || prev.links != after.links
            || rest(&prev.assignees) != rest(&after.assignees)
            || (mine(&prev.assignees) && !mine(&after.assignees));
        if edited {
            put(conn, list_id, card, "edited", ev, agent)?;
        }
        return Ok(());
    }
    if !others || before.is_empty() {
        return Ok(());
    }
    let (b, a) = (Place::read(&Value::Object(before.clone())), Place::read(&ev.content));
    if b.column.is_empty() || a.column.is_empty() || a.column == b.column {
        return Ok(());
    }
    let from: Option<Option<String>> = conn
        .query_row("SELECT from_column FROM board_changes WHERE list_id = ?1 AND card_id = ?2 AND kind = 'moved'", params![list_id, card], |r| r.get(0))
        .optional()?;
    match from {
        // Back where the user last saw it: no move.
        Some(Some(f)) if f == a.column => {
            conn.execute("DELETE FROM board_changes WHERE list_id = ?1 AND card_id = ?2 AND kind = 'moved'", params![list_id, card])?;
        }
        Some(_) => put(conn, list_id, card, "moved", ev, agent)?,
        None => {
            conn.execute(
                "INSERT INTO board_changes (list_id, card_id, kind, from_column, by, agent, ts) VALUES (?1, ?2, 'moved', ?3, ?4, ?5, ?6)",
                params![list_id, card, b.column, ev.sender, agent as i64, ev.ts],
            )?;
        }
    }
    Ok(())
}

/// A comment that arrived on a card.
#[derive(Debug, Clone, Copy)]
pub struct Comment<'a> {
    pub event_id: &'a str,
    pub sender: &'a str,
    /// It carries the agent mark.
    pub agent: bool,
    /// origin_server_ts (ms).
    pub ts: i64,
    /// It came just now; else it counts only when newer than the board's
    /// `seen_at`.
    pub live: bool,
}

/// A comment on a card arrived; returns whether it was noted.
pub fn note_comment(conn: &Connection, list_id: i64, card: &str, c: Comment<'_>) -> Result<bool, DbError> {
    let Some(me) = me(conn, list_id)? else { return Ok(false) };
    if c.sender == me && !c.agent {
        return Ok(false);
    }
    if !c.live && c.ts <= seen_at(conn, list_id)? {
        return Ok(false);
    }
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM board_changes WHERE list_id = ?1 AND card_id = ?2 AND kind = 'comment'", params![list_id, card], |r| r.get(0))?;
    if n >= MAX_COMMENTS {
        return Ok(false);
    }
    let added = conn
        .execute(
            "INSERT OR IGNORE INTO board_changes (list_id, card_id, kind, ref, by, agent, ts) VALUES (?1, ?2, 'comment', ?3, ?4, ?5, ?6)",
            params![list_id, card, c.event_id, c.sender, c.agent as i64, c.ts],
        )?;
    Ok(added > 0)
}

/// A redacted comment is no news any more; `true` when it was.
pub fn forget_event(conn: &Connection, list_id: i64, event_id: &str) -> Result<bool, DbError> {
    Ok(conn.execute("DELETE FROM board_changes WHERE list_id = ?1 AND kind = 'comment' AND ref = ?2", params![list_id, event_id])? > 0)
}

/// The user opened a card: its changes are seen. Returns its board when
/// there were any.
pub fn card_seen(conn: &Connection, task_id: &str) -> Result<Option<i64>, DbError> {
    let at: Option<(i64, String)> =
        conn.query_row("SELECT list_id, card_id FROM board_cards WHERE task_id = ?1", [task_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((list, card)) = at else { return task_seen(conn, task_id) };
    Ok((forget_card(conn, list, &card)? > 0).then_some(list))
}

/// *Mark all as seen*: every change on the board (or list) is seen, from
/// now on. `false`: no such board or list.
pub fn board_seen(conn: &Connection, list_id: i64) -> Result<bool, DbError> {
    if me(conn, list_id)?.is_none() {
        return list_seen(conn, list_id);
    }
    conn.execute("DELETE FROM board_changes WHERE list_id = ?1", [list_id])?;
    conn.execute(
        "INSERT INTO board_seen (list_id, seen_at) VALUES (?1, ?2) ON CONFLICT (list_id) DO UPDATE SET seen_at = excluded.seen_at",
        params![list_id, now_ms()],
    )?;
    Ok(true)
}

/// The user has the board open (`at`, ms): noted as the last visit. Returns
/// the visit before (`None` inside: the first), for the activity log's
/// "since your last visit" divider; `None`: not a shared board. The time is
/// the server's, so every device agrees; it never goes back.
pub fn visit(conn: &Connection, list_id: i64, at: i64) -> Result<Option<Option<i64>>, DbError> {
    if me(conn, list_id)?.is_none() {
        return Ok(None);
    }
    let previous: Option<i64> = conn.query_row("SELECT visited_at FROM board_visits WHERE list_id = ?1", [list_id], |r| r.get(0)).optional()?;
    conn.execute(
        "INSERT INTO board_visits (list_id, visited_at) VALUES (?1, ?2)
         ON CONFLICT (list_id) DO UPDATE SET visited_at = MAX(board_visits.visited_at, excluded.visited_at)",
        params![list_id, at],
    )?;
    Ok(Some(previous))
}

/// [`visit`] now.
pub fn visit_now(conn: &Connection, list_id: i64) -> Result<Option<Option<i64>>, DbError> {
    visit(conn, list_id, now_ms())
}

/// Cards on the board (not archived) someone else changed since the user
/// last looked; on a list that is not shared, an MCP agent.
pub fn changed_count(conn: &Connection, list_id: i64) -> Result<i64, DbError> {
    if me(conn, list_id)?.is_none() {
        return local_count(conn, list_id);
    }
    conn.query_row(
        "SELECT COUNT(DISTINCT c.card_id) FROM board_changes c
         JOIN board_cards b ON b.list_id = c.list_id AND b.card_id = c.card_id
         JOIN tasks t ON t.id = b.task_id
         WHERE c.list_id = ?1 AND t.archived = 0",
        [list_id],
        |r| r.get(0),
    )
    .map_err(DbError::from)
}

/// Fill in the tasks' `change` (one query per shared board, a few per other list).
pub fn attach(conn: &Connection, tasks: &mut [super::store::TaskView]) -> Result<(), DbError> {
    let lists: HashSet<i64> = tasks.iter().map(|t| t.list_id).collect();
    let mut st = conn
        .prepare_cached(
            "SELECT b.task_id, c.kind, c.from_column, c.by, c.agent, c.ts FROM board_changes c
             JOIN board_cards b ON b.list_id = c.list_id AND b.card_id = c.card_id
             WHERE c.list_id = ?1 AND b.task_id IS NOT NULL",
        )?;
    let mut found: HashMap<String, CardChange> = HashMap::new();
    for list in lists {
        if me(conn, list)?.is_none() {
            let ids: HashSet<&str> = tasks.iter().filter(|t| t.list_id == list).map(|t| t.id.as_str()).collect();
            found.extend(local_changes(conn, list, Some(&ids))?);
            continue;
        }
        let rows = st.query_map([list], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)? != 0, r.get::<_, i64>(5)?))
        });
        for row in rows? {
            let (task, kind, from, by, agent, ts) = row?;
            add(found.entry(task).or_default(), &kind, from, by, agent, ts);
        }
    }
    for t in tasks.iter_mut() {
        t.change = found.remove(&t.id);
    }
    Ok(())
}

/// A noted row (`kind`) added to what a card shows.
fn add(c: &mut CardChange, kind: &str, from: Option<String>, by: String, agent: bool, ts: i64) {
    match kind {
        "created" => c.new = true,
        "assigned" => c.assigned = true,
        "moved" => c.moved_from = from,
        "comment" => c.comments += 1,
        _ => c.edited = true,
    }
    if ts >= c.at {
        (c.by, c.agent, c.at) = (by, agent, ts);
    }
}

// ---------------------------------------------------------------------------
// Lists that are not shared
// ---------------------------------------------------------------------------

/// A change the agent made to a task, found by comparing.
#[derive(Debug, Clone, PartialEq)]
enum Noted {
    Created,
    Assigned,
    Edited,
    /// From one column to another (ids).
    Moved(String, String),
}

/// Whether changes are noted per task in list `list_id`: a list that is
/// there and not a shared board (those note theirs from the room).
fn noted_here(conn: &Connection, list_id: i64) -> Result<bool, DbError> {
    Ok(super::store::list_kind(conn, list_id)?.is_some_and(|k| k != "matrix"))
}

/// The task `task_id` (of list `list_id` when it is new) is about to be
/// written or removed (`super::hooks::touch`, in the write's transaction):
/// an MCP agent's change keeps how it was, unless that is kept already;
/// anyone else's first notes what the agent changed until now. A note that
/// cannot be written is logged and never fails the write: a full disk, or
/// a database busy where the write runs without a transaction of its own,
/// lose only the note (half a note is taken back, [`settle`]); when the
/// error broke the transaction, the write itself fails with it.
pub fn touch(conn: &Connection, task_id: &str, list_id: Option<i64>) {
    let done = if crate::db::pool::by_agent() { keep_before(conn, task_id, list_id) } else { settle(conn, task_id) };
    if let Err(e) = done {
        tracing::warn!(error = %e, "Agent's task change not noted");
    }
}

/// How the task is now, kept before the agent changes it (one statement).
fn keep_before(conn: &Connection, task_id: &str, list_id: Option<i64>) -> Result<(), DbError> {
    let before = super::hooks::snap(conn, task_id)?;
    let Some(list) = before.as_ref().map(|s| s.list_id).or(list_id) else { return Ok(()) };
    if !noted_here(conn, list)? {
        return Ok(());
    }
    let before = before.map(|s| serde_json::to_string(&s).unwrap_or_default());
    conn.execute(
        "INSERT INTO task_change_before (task_id, before, ts) VALUES (?1, ?2, ?3)
         ON CONFLICT (task_id) DO UPDATE SET ts = excluded.ts",
        params![task_id, before, now_ms()],
    )?;
    Ok(())
}

/// How the task was before the agent's changes not compared yet (`None`
/// inside: the agent made it), and when it last changed it.
fn kept_before(conn: &Connection, task_id: &str) -> Result<Option<(Option<super::hooks::Snap>, i64)>, DbError> {
    let row: Option<(Option<String>, i64)> =
        conn.query_row("SELECT before, ts FROM task_change_before WHERE task_id = ?1", [task_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    Ok(row.map(|(before, ts)| (before.and_then(|b| serde_json::from_str(&b).ok()), ts)))
}

/// The agent's changes to the task until now, noted: all of it or nothing
/// (a savepoint), so a failure halfway neither loses them nor leaves the
/// kept state for a later change of the user's to be credited to the agent.
fn settle(conn: &Connection, task_id: &str) -> Result<(), DbError> {
    let Some((before, ts)) = kept_before(conn, task_id)? else { return Ok(()) };
    conn.execute_batch("SAVEPOINT seen_settle")?;
    match settle_in(conn, task_id, before.as_ref(), ts) {
        Ok(()) => conn.execute_batch("RELEASE seen_settle").map_err(DbError::from),
        Err(e) => {
            // Taking it back fails only when the transaction is broken: the
            // write that follows fails with that.
            let _ = conn.execute_batch("ROLLBACK TO seen_settle; RELEASE seen_settle");
            Err(e)
        }
    }
}

fn settle_in(conn: &Connection, task_id: &str, before: Option<&super::hooks::Snap>, ts: i64) -> Result<(), DbError> {
    conn.execute("DELETE FROM task_change_before WHERE task_id = ?1", [task_id])?;
    let Some(now) = super::hooks::snap(conn, task_id)? else { return Ok(()) };
    let layout = Layout::of(conn, now.list_id)?;
    for n in compare(&layout, before, &now) {
        let kind = match &n {
            Noted::Created => "created",
            Noted::Assigned => "assigned",
            Noted::Edited => "edited",
            Noted::Moved(from, to) => {
                let first: Option<Option<String>> = conn
                    .query_row("SELECT from_column FROM task_changes WHERE task_id = ?1 AND kind = 'moved'", [task_id], |r| r.get(0))
                    .optional()?;
                match first {
                    // Back where the user last saw it: no move.
                    Some(Some(f)) if f == *to => {
                        conn.execute("DELETE FROM task_changes WHERE task_id = ?1 AND kind = 'moved'", [task_id])?;
                    }
                    Some(_) => {
                        conn.execute("UPDATE task_changes SET ts = MAX(ts, ?2) WHERE task_id = ?1 AND kind = 'moved'", params![task_id, ts])?;
                    }
                    None => {
                        conn.execute("INSERT INTO task_changes (task_id, kind, from_column, ts) VALUES (?1, 'moved', ?2, ?3)", params![task_id, from, ts])?;
                    }
                }
                continue;
            }
        };
        conn.execute(
            "INSERT INTO task_changes (task_id, kind, ts) VALUES (?1, ?2, ?3)
             ON CONFLICT (task_id, kind, ref) DO UPDATE SET ts = MAX(task_changes.ts, excluded.ts)",
            params![task_id, kind, ts],
        )?;
    }
    Ok(())
}

/// A list's board as comparing needs it (read once per list).
struct Layout {
    list_id: i64,
    google: bool,
    board: super::board::Board,
}

impl Layout {
    fn of(conn: &Connection, list_id: i64) -> Result<Layout, DbError> {
        let row: Option<(String, Option<String>)> =
            conn.query_row("SELECT kind, board FROM task_lists WHERE id = ?1", [list_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let (kind, board) = row.unwrap_or_default();
        Ok(Layout { list_id, google: kind == "google", board: super::board::Board::read(board.as_deref()) })
    }

    /// The board column (id) a task is in.
    fn column_of(&self, s: &super::hooks::Snap) -> Option<String> {
        let held = super::board::Held::of(s.status.as_deref(), s.completed, self.google);
        self.board.column_for(held, s.column_id.as_deref(), self.google).map(|i| self.board.columns[i].id.clone())
    }
}

/// What changed between `before` (`None`: nothing, it is new) and `now`
/// (in list `layout`), as on a shared board: assigned to the user, moved to
/// another column, other fields (title, notes, due date, priority, labels,
/// milestone, links, unassigned). Status alone shows as the move it makes on
/// the board.
fn compare(layout: &Layout, before: Option<&super::hooks::Snap>, now: &super::hooks::Snap) -> Vec<Noted> {
    let Some(b) = before else { return vec![Noted::Created] };
    let mut out = Vec::new();
    let mine = |v: &[String]| v.iter().any(|a| a == super::store::ME);
    if mine(&now.assignees) && !mine(&b.assignees) {
        out.push(Noted::Assigned);
    }
    if b.title != now.title
        || b.notes != now.notes
        || b.due != now.due
        || b.due_all_day != now.due_all_day
        || b.priority != now.priority
        || b.labels != now.labels
        || b.milestone != now.milestone
        || b.links != now.links
        || (mine(&b.assignees) && !mine(&now.assignees))
    {
        out.push(Noted::Edited);
    }
    // Columns compare within one list only: a task Rave moved to another
    // list itself (its done tasks when a list is shared, a synced list
    // detached) is in another board's columns, not moved.
    if b.list_id == layout.list_id && now.list_id == layout.list_id
        && let (Some(from), Some(to)) = (layout.column_of(b), layout.column_of(now))
        && from != to
    {
        out.push(Noted::Moved(from, to));
    }
    out
}

/// Whether a card's change has anything to show.
fn shows(c: &CardChange) -> bool {
    c.new || c.assigned || c.moved_from.is_some() || c.comments > 0 || c.edited
}

/// What the agent changed on the tasks of a list that is not shared since
/// the user last looked (by task id; archived tasks included), of the tasks
/// in `only` when given.
fn local_changes(conn: &Connection, list_id: i64, only: Option<&HashSet<&str>>) -> Result<HashMap<String, CardChange>, DbError> {
    let wanted = |t: &str| only.is_none_or(|o| o.contains(t));
    let mut found: HashMap<String, CardChange> = HashMap::new();
    let mut st = conn.prepare_cached(
        "SELECT c.task_id, c.kind, c.from_column, c.ts FROM task_changes c JOIN tasks t ON t.id = c.task_id WHERE t.list_id = ?1",
    )?;
    let rows = st.query_map([list_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, i64>(3)?)))?;
    for row in rows {
        let (task, kind, from, ts) = row?;
        if wanted(&task) {
            add(found.entry(task).or_default(), &kind, from, String::new(), true, ts);
        }
    }
    // Not compared yet: compared now, as they would be noted (reads never
    // write: a read between an agent's change and its write would compare
    // too early and lose the change).
    let pending: Vec<(String, Option<String>, i64)> = conn
        .prepare_cached("SELECT b.task_id, b.before, b.ts FROM task_change_before b JOIN tasks t ON t.id = b.task_id WHERE t.list_id = ?1")?
        .query_map([list_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut layout = None;
    for (task, before, ts) in pending {
        if !wanted(&task) {
            continue;
        }
        let Some(now) = super::hooks::snap(conn, &task)? else { continue };
        let before: Option<super::hooks::Snap> = before.and_then(|b| serde_json::from_str(&b).ok());
        if layout.is_none() {
            layout = Some(Layout::of(conn, list_id)?);
        }
        let Some(l) = layout.as_ref() else { continue };
        let noted = compare(l, before.as_ref(), &now);
        if noted.is_empty() {
            continue;
        }
        let c = found.entry(task).or_default();
        for n in noted {
            match n {
                Noted::Created => add(c, "created", None, String::new(), true, ts),
                Noted::Assigned => add(c, "assigned", None, String::new(), true, ts),
                Noted::Edited => add(c, "edited", None, String::new(), true, ts),
                // As [`settle`] notes it: back where the user last saw it, no move.
                Noted::Moved(from, to) => {
                    let first = match c.moved_from.take() {
                        Some(f) if f == to => None,
                        Some(f) => Some(f),
                        None => Some(from),
                    };
                    add(c, "moved", first, String::new(), true, ts);
                }
            }
        }
    }
    found.retain(|_, c| shows(c));
    Ok(found)
}

/// [`changed_count`] of a list that is not shared.
fn local_count(conn: &Connection, list_id: i64) -> Result<i64, DbError> {
    let changes = local_changes(conn, list_id, None)?;
    if changes.is_empty() {
        return Ok(0);
    }
    let mut st = conn.prepare_cached("SELECT archived FROM tasks WHERE id = ?1")?;
    let mut n = 0;
    for task in changes.keys() {
        if st.query_row([task], |r| r.get::<_, i64>(0)).optional()? == Some(0) {
            n += 1;
        }
    }
    Ok(n)
}

/// [`card_seen`] of a task in a list that is not shared.
fn task_seen(conn: &Connection, task_id: &str) -> Result<Option<i64>, DbError> {
    let Some(list) = conn.query_row("SELECT list_id FROM tasks WHERE id = ?1", [task_id], |r| r.get::<_, i64>(0)).optional()? else { return Ok(None) };
    let gone = conn.execute("DELETE FROM task_changes WHERE task_id = ?1", [task_id])? + conn.execute("DELETE FROM task_change_before WHERE task_id = ?1", [task_id])?;
    Ok((gone > 0).then_some(list))
}

/// [`board_seen`] of a list that is not shared; `false`: no such list.
fn list_seen(conn: &Connection, list_id: i64) -> Result<bool, DbError> {
    if !noted_here(conn, list_id)? {
        return Ok(false);
    }
    forget_list(conn, list_id)?;
    Ok(true)
}

/// Everything noted of the tasks in a list goes (seen, or the list is a
/// shared board now: [`super::shared::share_list`]), by the tasks in it now.
pub fn forget_list(conn: &Connection, list_id: i64) -> Result<(), DbError> {
    conn.execute("DELETE FROM task_changes WHERE task_id IN (SELECT id FROM tasks WHERE list_id = ?1)", [list_id])?;
    conn.execute("DELETE FROM task_change_before WHERE task_id IN (SELECT id FROM tasks WHERE list_id = ?1)", [list_id])?;
    Ok(())
}

/// Per list that is not shared, the tasks with an agent's changes noted or
/// not compared yet, their rows and when the latest was made: what an MCP
/// tool call changed shows as a difference before and after it (the server
/// tells the user's open Rave then, `BoardUpdate`).
pub fn agent_marks(conn: &Connection) -> Result<HashMap<i64, (i64, i64, i64)>, DbError> {
    let mut st = conn.prepare_cached(
        "SELECT t.list_id, COUNT(DISTINCT x.task_id), COUNT(*), MAX(x.ts) FROM
             (SELECT task_id, ts FROM task_changes UNION ALL SELECT task_id, ts FROM task_change_before) x
         JOIN tasks t ON t.id = x.task_id GROUP BY t.list_id",
    )?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, (r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))))?;
    rows.collect::<Result<_, _>>().map_err(DbError::from)
}

/// A comment an MCP agent added to a task of a list that is not shared
/// (`super::comments::add_local`).
pub fn note_local_comment(conn: &Connection, task_id: &str, comment_id: &str, ts: i64) -> Result<(), DbError> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM task_changes WHERE task_id = ?1 AND kind = 'comment'", [task_id], |r| r.get(0))?;
    if n >= MAX_COMMENTS {
        return Ok(());
    }
    conn.execute("INSERT OR IGNORE INTO task_changes (task_id, kind, ref, ts) VALUES (?1, 'comment', ?2, ?3)", params![task_id, comment_id, ts])?;
    Ok(())
}

/// A comment of a list that is not shared was deleted: no news any more.
pub fn forget_local_comment(conn: &Connection, task_id: &str, comment_id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM task_changes WHERE task_id = ?1 AND kind = 'comment' AND ref = ?2", params![task_id, comment_id])?;
    Ok(())
}

#[cfg(test)]
#[path = "seen_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "seen_local_tests.rs"]
mod local_tests;
