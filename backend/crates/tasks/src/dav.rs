//! Rave's task lists as CalDAV collections (#319; the HTTP side is
//! rave-calendar-app's CalDAV server, `caldav_server::tasks`): which lists
//! are offered, their objects with the names clients gave them, and whole
//! objects written and deleted by a CalDAV client.
//!
//! - **Lists**: Rave's own (kind `local`, detached ones too) and shared
//!   boards (`matrix`), read-only where the user may not change them
//!   (`task_lists.can_write`: a board's role or a newer format). CalDAV task
//!   lists are on a CalDAV server the client can use itself, and Google
//!   Tasks lists cannot hold most of what a client writes (priority, alarms,
//!   categories): neither is offered.
//! - **Objects**: a task's stored object (`tasks.raw`) is what a client gets,
//!   named `dav_name` (what the client PUT it as) or `<id>.ics`. The change
//!   log is `calendar_changes` under [`log_key`] (V177 triggers).
//! - **Writes** go where every other write of the list goes: [`put`] stores
//!   a client's object in a list of Rave's own as [`super::update`] stores a
//!   change (`store::put_task`, so webhooks, labels from CATEGORIES and links
//!   follow), keeping all of it; on a shared board the fields a card carries
//!   become a change of the card (`shared::update_card`, `create_card_for`),
//!   which goes to the room. A card keeps no other properties, and a new
//!   card gets a UID of its own.

use chrono_tz::Tz;
use rusqlite::{params, Connection, OptionalExtension};

use super::store::{self, RemoteRef};
use super::vtodo::{self, Patch, Todo};
use super::{shared, TaskError};
use crate::db::DbError;
use rave_calendar::ical_edit::Ical;

/// Bytes of objects one list may hold when a client writes to it (as a
/// synced account's lists, [`store::MAX_SOURCE_BYTES`]); a change that does
/// not grow the list always goes.
pub const MAX_LIST_BYTES: i64 = store::MAX_SOURCE_BYTES;

/// The key of a list's changes in `calendar_changes`: its id, negative.
pub fn log_key(list: i64) -> i64 {
    -list
}

/// A list offered as a collection.
#[derive(Debug, Clone, PartialEq)]
pub struct DavList {
    pub id: i64,
    pub name: String,
    /// A palette colour's name.
    pub color: String,
    /// A shared board (kind `matrix`).
    pub shared: bool,
    pub can_write: bool,
}

const LIST_SQL: &str = "SELECT id, name, color, kind, can_write FROM task_lists WHERE kind IN ('local', 'matrix')";

fn row_to_list(r: &rusqlite::Row<'_>) -> rusqlite::Result<DavList> {
    Ok(DavList { id: r.get(0)?, name: r.get(1)?, color: r.get(2)?, shared: r.get::<_, String>(3)? == "matrix", can_write: r.get::<_, i64>(4)? != 0 })
}

/// The lists offered, as the Tasks view orders them (a default list is made
/// when the user has none, as there).
pub fn lists(conn: &Connection) -> Result<Vec<DavList>, DbError> {
    store::ensure_default_list(conn)?;
    let mut st = conn.prepare(&format!("{LIST_SQL} ORDER BY kind = 'local' DESC, position, name COLLATE NOCASE, id"))?;
    let rows = st.query_map([], row_to_list)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

/// One list, when it is offered.
pub fn list(conn: &Connection, id: i64) -> Result<Option<DavList>, DbError> {
    conn.query_row(&format!("{LIST_SQL} AND id = ?1"), [id], row_to_list).optional().map_err(DbError::from)
}

/// A task as a resource of its list's collection.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub task_id: String,
    pub name: String,
    pub uid: String,
    /// The object a client gets.
    pub raw: String,
}

/// A resource's name, as the V177 triggers log it.
const NAME_SQL: &str = "COALESCE(dav_name, id || '.ics')";

fn objects_where(conn: &Connection, list: i64, extra: &str, arg: Option<&str>) -> Result<Vec<Object>, DbError> {
    let mut st = conn.prepare(&format!("SELECT id, {NAME_SQL}, uid, raw FROM tasks WHERE list_id = ?1{extra} ORDER BY id"))?;
    let map = |r: &rusqlite::Row<'_>| Ok(Object { task_id: r.get(0)?, name: r.get(1)?, uid: r.get(2)?, raw: r.get(3)? });
    let rows = match arg {
        Some(a) => st.query_map(params![list, a], map)?.collect::<Result<Vec<_>, _>>(),
        None => st.query_map(params![list], map)?.collect::<Result<Vec<_>, _>>(),
    };
    rows.map_err(DbError::from)
}

/// Every task of a list.
pub fn objects(conn: &Connection, list: i64) -> Result<Vec<Object>, DbError> {
    objects_where(conn, list, "", None)
}

/// The task of that name.
pub fn find(conn: &Connection, list: i64, name: &str) -> Result<Option<Object>, DbError> {
    Ok(objects_where(conn, list, &format!(" AND {NAME_SQL} = ?2"), Some(name))?.into_iter().next())
}

/// The name of the task with that UID (the same task PUT under another
/// name is refused).
fn name_of_uid(conn: &Connection, list: i64, uid: &str) -> Result<Option<String>, DbError> {
    conn.query_row(&format!("SELECT {NAME_SQL} FROM tasks WHERE list_id = ?1 AND uid = ?2 ORDER BY id LIMIT 1"), params![list, uid], |r| r.get(0))
        .optional()
        .map_err(DbError::from)
}

/// Why a client's write was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    NotFound,
    ReadOnly,
    /// If-Match / If-None-Match did not hold.
    Precondition,
    /// Another resource of the list (its name) holds the UID, or the
    /// object changes the resource's UID (its own name).
    UidConflict(String),
    /// Not an iCalendar object with one task: no VTODO, or events in it.
    NotTodo,
    /// UIDs that differ between its VTODOs.
    Invalid(String),
    /// Too many tasks in the list (or cards on the board).
    Limit,
    /// The list's objects would be over [`MAX_LIST_BYTES`].
    Quota,
    /// Anything else (logged by the caller, answered 500).
    Failed(String),
}

/// A write done.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub task_id: String,
    pub created: bool,
    /// The object as stored now (the client's, unless Rave changed it).
    pub raw: String,
    /// Marked done by this write.
    pub completed: bool,
    /// A shared board's change waits in its outbox: wake the user's board
    /// writer (`shared::wake`).
    pub wake: bool,
}

fn refused(e: TaskError) -> Refused {
    match e {
        TaskError::NotFound => Refused::NotFound,
        TaskError::ReadOnly => Refused::ReadOnly,
        TaskError::Limit => Refused::Limit,
        TaskError::Invalid(m) => Refused::Invalid(m),
        other => Refused::Failed(other.to_string()),
    }
}

/// The task a client sent: one VTODO (overrides of its occurrences may
/// follow, with the same UID), no events or journal entries.
fn read(raw: &str, zone: Tz) -> Result<Todo, Refused> {
    let cal = Ical::parse(raw).ok_or(Refused::NotTodo)?;
    if cal.components().any(|c| matches!(c.kind().as_str(), "VEVENT" | "VJOURNAL" | "VFREEBUSY")) {
        return Err(Refused::NotTodo);
    }
    let todo = vtodo::parse(raw, zone).ok_or(Refused::NotTodo)?;
    if cal.components().filter(|c| c.kind() == "VTODO").any(|c| c.uid() != Some(todo.uid.as_str())) {
        return Err(Refused::Invalid("one UID".into()));
    }
    Ok(todo)
}

/// What Rave keeps on a client's object that the client dropped: the link
/// to the mail the task was made from (as for a synced task,
/// `store::put_remote`: a client that drops unknown properties does not take
/// it away), and the board column while the status stays (a status of its
/// own moves the card, so the old column goes then).
fn kept_from(before: &Todo, sent: &Todo) -> Patch {
    let mut p = Patch::default();
    if sent.mail.is_none() && before.mail.is_some() {
        p.mail = Some(before.mail.clone());
    }
    let status_changed = before.completed != sent.completed || before.status != sent.status;
    if status_changed && sent.column.is_some() && sent.column == before.column {
        p.column = Some(None);
    } else if !status_changed && sent.column.is_none() && before.column.is_some() {
        p.column = Some(before.column.clone());
    }
    p
}

/// A card's change from a client's object: the fields a card carries and
/// the reminder (kept on the user's row) that differ from the card as it is.
fn card_patch(before: &Todo, sent: &Todo) -> Patch {
    let mut p = Patch::default();
    if before.title != sent.title {
        p.title = Some(sent.title.clone());
    }
    if before.notes != sent.notes {
        p.notes = Some(sent.notes.clone());
    }
    if before.due != sent.due {
        p.due = Some(sent.due.as_ref().map(|d| vtodo::DueInput { value: d.value.clone(), all_day: d.all_day, zone: d.zone.clone() }));
    }
    if before.priority != sent.priority {
        p.priority = Some(sent.priority);
    }
    if before.completed != sent.completed || before.status != sent.status {
        p.status = Some(match sent.status.as_deref().filter(|s| vtodo::STATUSES.contains(s)) {
            Some(s) => s.to_string(),
            None if sent.completed => "COMPLETED".to_string(),
            None => "NEEDS-ACTION".to_string(),
        });
    }
    if before.reminder_minutes != sent.reminder_minutes && (sent.reminder_minutes.is_some() || before.reminder_minutes.is_some()) {
        p.reminder_minutes = Some(sent.reminder_minutes);
    }
    p
}

/// Store a client's object as the resource `name` of `list`. `ok`: whether
/// the request's preconditions hold for the object there now (`None`: no
/// such resource); checked in the transaction that writes in a list of
/// Rave's own. `zone`: the user's, for dates and floating times.
pub fn put(conn: &Connection, list: &DavList, name: &str, raw: &str, zone: Tz, ok: &dyn Fn(Option<&str>) -> bool) -> Result<Result<Written, Refused>, DbError> {
    if !list.can_write {
        return Ok(Err(Refused::ReadOnly));
    }
    let sent = match read(raw, zone) {
        Ok(t) => t,
        Err(r) => return Ok(Err(r)),
    };
    if list.shared {
        return put_card(conn, list, name, &sent, ok);
    }
    let tx = store::write_tx(conn)?;
    let existing = find(&tx, list.id, name)?;
    if !ok(existing.as_ref().map(|o| o.raw.as_str())) {
        return Ok(Err(Refused::Precondition));
    }
    if let Some(r) = uid_clash(&tx, list.id, name, existing.as_ref(), &sent.uid)? {
        return Ok(Err(r));
    }
    let before = existing.as_ref().and_then(|o| vtodo::parse(&o.raw, zone));
    let keep = before.as_ref().map(|b| kept_from(b, &sent)).unwrap_or_default();
    let (raw, todo) = if keep.is_empty() {
        (raw.to_string(), sent)
    } else {
        let Ok(r) = vtodo::apply(raw, &keep, chrono::Utc::now()) else { return Ok(Err(Refused::Invalid("object".into()))) };
        let Some(t) = vtodo::parse(&r, zone) else { return Ok(Err(Refused::NotTodo)) };
        (r, t)
    };
    let held = existing.as_ref().map_or(0, |o| o.raw.len() as i64);
    if existing.is_none() {
        let n: i64 = tx.query_row("SELECT COUNT(*) FROM tasks WHERE list_id = ?1", [list.id], |r| r.get(0))?;
        if n >= store::MAX_TASKS_PER_LIST {
            return Ok(Err(Refused::Limit));
        }
    }
    let grows = raw.len() as i64 - held;
    if grows > 0 {
        let bytes: i64 = tx.query_row("SELECT COALESCE(SUM(length(raw)), 0) FROM tasks WHERE list_id = ?1", [list.id], |r| r.get(0))?;
        if bytes + grows > MAX_LIST_BYTES {
            return Ok(Err(Refused::Quota));
        }
    }
    let completed = todo.completed && !before.as_ref().is_some_and(|b| b.completed);
    let (id, created) = match &existing {
        Some(o) => (o.task_id.clone(), false),
        None => (uuid::Uuid::new_v4().to_string(), true),
    };
    store::put_task(&tx, &id, list.id, &RemoteRef::default(), &raw, &todo, "")?;
    if created {
        name_it(&tx, &id, name)?;
    }
    tx.commit()?;
    Ok(Ok(Written { task_id: id, created, raw, completed, wake: false }))
}

/// A client's object on a shared board: a new card, or a change of one.
/// The precondition is checked just before the change, which writes in
/// transactions of its own.
fn put_card(conn: &Connection, list: &DavList, name: &str, sent: &Todo, ok: &dyn Fn(Option<&str>) -> bool) -> Result<Result<Written, Refused>, DbError> {
    let existing = find(conn, list.id, name)?;
    if !ok(existing.as_ref().map(|o| o.raw.as_str())) {
        return Ok(Err(Refused::Precondition));
    }
    if let Some(r) = uid_clash(conn, list.id, name, existing.as_ref(), &sent.uid)? {
        return Ok(Err(r));
    }
    let zone = vtodo::zone_or_utc(crate::db::calendar::saved_time_zone(conn).as_deref());
    let (id, created, completed) = match &existing {
        None => {
            let id = match shared::create_card_for(conn, list.id, &super::patch_of_todo(sent), None, &[])? {
                Ok(id) => id,
                Err(e) => return Ok(Err(refused(e))),
            };
            name_it(conn, &id, name)?;
            (id, true, sent.completed)
        }
        Some(o) => {
            let before = vtodo::parse(&o.raw, zone).unwrap_or_default();
            let patch = card_patch(&before, sent);
            if !patch.is_empty()
                && let Err(e) = shared::update_card(conn, &o.task_id, &patch)?
            {
                return Ok(Err(refused(e)));
            }
            (o.task_id.clone(), false, sent.completed && !before.completed)
        }
    };
    let raw: String = conn.query_row("SELECT raw FROM tasks WHERE id = ?1", [&id], |r| r.get(0)).optional()?.unwrap_or_default();
    Ok(Ok(Written { task_id: id, created, raw, completed, wake: true }))
}

/// The UID rule: one resource per UID in a list, and a resource keeps its UID.
fn uid_clash(conn: &Connection, list: i64, name: &str, existing: Option<&Object>, uid: &str) -> Result<Option<Refused>, DbError> {
    if let Some(o) = existing {
        return Ok((o.uid != uid).then(|| Refused::UidConflict(name.to_string())));
    }
    Ok(name_of_uid(conn, list, uid)?.filter(|other| other != name).map(Refused::UidConflict))
}

/// The resource name a client gave a new task (none when it is the default).
fn name_it(conn: &Connection, id: &str, name: &str) -> Result<(), DbError> {
    if name != format!("{id}.ics") {
        conn.execute("UPDATE tasks SET dav_name = ?2 WHERE id = ?1", params![id, name])?;
    }
    Ok(())
}

/// Delete the resource `name` of `list` (on a shared board: its card, in
/// the room). `ok` as for [`put`]. Returns whether the board writer has to
/// be woken.
pub fn delete(conn: &Connection, list: &DavList, name: &str, ok: &dyn Fn(Option<&str>) -> bool) -> Result<Result<bool, Refused>, DbError> {
    if !list.can_write {
        return Ok(Err(Refused::ReadOnly));
    }
    if list.shared {
        let Some(o) = find(conn, list.id, name)? else { return Ok(Err(Refused::NotFound)) };
        if !ok(Some(&o.raw)) {
            return Ok(Err(Refused::Precondition));
        }
        return Ok(shared::delete_card(conn, &o.task_id)?.map(|()| true).map_err(refused));
    }
    let tx = store::write_tx(conn)?;
    let Some(o) = find(&tx, list.id, name)? else { return Ok(Err(Refused::NotFound)) };
    if !ok(Some(&o.raw)) {
        return Ok(Err(Refused::Precondition));
    }
    store::remove_task(&tx, &o.task_id)?;
    tx.commit()?;
    Ok(Ok(false))
}

/// Rename or recolour a list from a client (a shared board's name is the
/// room's: only its colour). Returns whether the list is there.
pub fn set_list(conn: &Connection, list: &DavList, name: Option<&str>, color: Option<&str>) -> Result<bool, DbError> {
    let name = name.and_then(store::clean_list_name).filter(|_| !list.shared);
    store::update_list(conn, list.id, name.as_deref(), color, None)
}

#[cfg(test)]
#[path = "dav_tests.rs"]
mod tests;
