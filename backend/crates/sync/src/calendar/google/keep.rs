//! A Google account's calendar turned off without disconnecting the account
//! (V157 `google_accounts.calendar`): its events are kept in a calendar of
//! the user's own, or removed from Rave. Either way the account's Google
//! calendars and their synced copy go, and the calendar is no longer synced
//! until it is turned on again (which syncs it afresh and leaves a kept copy
//! alone).
//!
//! Turned off with keep again later, the events go into the calendar kept the
//! first time, if it is still there: it is found by its uid, made from the
//! account's address ([`kept_calendar_uid`]), so a rename does not lose it.
//! Each event copied from Google has a uid made from where it came from
//! ([`kept_uid`]), so the second copy replaces the first one's version of an
//! event instead of adding it again. Events the user added to the kept
//! calendar stay, and so do those Google no longer has (they were the user's).
//!
//! The kept copy is the user's from then on: editable, never written to
//! Google. Times are kept as they were; a series keeps its rule (from its
//! first occurrence, on the wall clock of the user's zone), with the
//! occurrences Google had removed or moved left out and the moved ones as
//! events of their own. Guests and the organizer are kept as text in the
//! description, not as guests: Rave would otherwise mail them about changes
//! to a meeting someone else organizes.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, NaiveDateTime, TimeZone};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::db;
use crate::db::DbError;
use crate::db::calendars::CalendarsError;
use crate::db::calendar::{format_stored_time, occurrence_starts, parse_stored_time, CreateEvent, TimeForm};
use crate::db::DbResult;

/// One synced Google event, as `google_events` keeps it.
struct Synced {
    calendar_id: String,
    event_id: String,
    summary: String,
    description: String,
    location: String,
    start: String,
    end: String,
    all_day: bool,
    organizer: String,
    attendees: String,
    meeting_url: Option<String>,
    reminders: Option<String>,
    series: Option<String>,
    original_start: Option<String>,
}

/// What turning the calendar off did: the calendar the events were kept in
/// (none when there were none to keep).
#[derive(Debug, PartialEq)]
pub struct Released {
    pub calendar_id: Option<i64>,
    pub events: usize,
}

/// Turn an account's calendar off: keep its events in a new calendar of the
/// user's own (`keep`) or remove them from Rave. Nothing is changed at Google.
/// Refused as a whole, with [`CalendarsError::Limit`], when keeping needs a
/// calendar and the user has as many as allowed.
pub fn release(conn: &Connection, account_id: i64, keep: bool) -> Result<Released, CalendarsError> {
    db::write_atomic(conn, |conn| {
        let email: Option<String> = conn
            .query_row("SELECT email FROM google_accounts WHERE id = ?1", [account_id], |r| r.get(0))
            .optional()?;
        let Some(email) = email else { return Err(CalendarsError::NotFound) };
        let kept = if keep { keep_events(conn, account_id, &email)? } else { None };
        conn.execute("DELETE FROM google_events WHERE account_id = ?1", [account_id])?;
        conn.execute("DELETE FROM google_series WHERE account_id = ?1", [account_id])?;
        conn.execute("DELETE FROM google_calendars WHERE account_id = ?1", [account_id])?;
        conn.execute("UPDATE google_accounts SET calendar = 0 WHERE id = ?1", [account_id])?;
        Ok(match kept {
            Some((calendar, events)) => Released { calendar_id: Some(calendar), events },
            None => Released { calendar_id: None, events: 0 },
        })
    })
}

/// The calendar is on again (synced from the next sync on).
pub fn turn_on(conn: &Connection, account_id: i64) -> Result<bool, DbError> {
    conn.execute("UPDATE google_accounts SET calendar = 1 WHERE id = ?1", [account_id])
        .map(|n| n > 0)
        .map_err(DbError::from)
}

/// Whether the account's calendar is on (V157; an unknown account: no).
/// A sync checks it again in the transaction that stores what it fetched: a
/// calendar turned off meanwhile ([`release`]) must not be filled again.
pub(crate) fn is_on(conn: &Connection, account_id: i64) -> DbResult<bool> {
    conn.query_row("SELECT calendar FROM google_accounts WHERE id = ?1", [account_id], |r| r.get::<_, i64>(0))
        .optional()
        .map(|v| v.is_some_and(|v| v != 0))
        .map_err(DbError::from)
}

fn load(conn: &Connection, account_id: i64) -> Result<Vec<Synced>, DbError> {
    conn.prepare(
        "SELECT e.calendar_id, e.event_id, e.summary, e.description, e.location, e.start_time, e.end_time, e.all_day, e.organizer,
                e.attendees, e.meeting_url, COALESCE(e.reminders, c.default_reminders), e.recurring_event_id, e.original_start
         FROM google_events e JOIN google_calendars c ON c.account_id = e.account_id AND c.calendar_id = e.calendar_id
         WHERE e.account_id = ?1 AND e.status != 'cancelled'
         ORDER BY COALESCE(e.original_start, e.start_time), e.start_time",
    )
    .and_then(|mut st| {
        st.query_map([account_id], |r| {
            Ok(Synced {
                calendar_id: r.get(0)?,
                event_id: r.get(1)?,
                summary: r.get(2)?,
                description: r.get(3)?,
                location: r.get(4)?,
                start: r.get(5)?,
                end: r.get(6)?,
                all_day: r.get::<_, i64>(7)? != 0,
                organizer: r.get(8)?,
                attendees: r.get(9)?,
                meeting_url: r.get(10)?,
                reminders: r.get(11)?,
                series: r.get(12)?,
                original_start: r.get(13)?,
            })
        })?
        .collect()
    })
    .map_err(DbError::from)
}

/// The new calendar's name: the account's, marked as from Google.
fn calendar_name(email: &str) -> String {
    format!("Google – {email}").chars().take(db::calendars::MAX_NAME).collect()
}

fn hex16(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The uid of the calendar an account's events are kept in: 16 bytes hex,
/// as Rave's random ones, but the same each time for the same account.
fn kept_calendar_uid(email: &str) -> String {
    hex16(&format!("google-kept\n{}", email.to_lowercase()))
}

/// The uid of an event kept from a Google event (a series: its id), the same
/// each time it is kept. Not Google's iCalUID: incoming invitation mail
/// finds events by that and would then change the kept copy.
fn kept_uid(email: &str, calendar_id: &str, event_id: &str) -> String {
    format!("{}@rave", hex16(&format!("{}\n{calendar_id}\n{event_id}", email.to_lowercase())))
}

/// Copy the account's synced events into the calendar kept for it before, or
/// a new calendar of the user's own (none made when there are no events).
fn keep_events(conn: &Connection, account_id: i64, email: &str) -> Result<Option<(i64, usize)>, CalendarsError> {
    let events = load(conn, account_id)?;
    if events.is_empty() {
        return Ok(None);
    }
    let uid = kept_calendar_uid(email);
    let before: Option<i64> = conn.query_row("SELECT id FROM calendars WHERE uid = ?1", [&uid], |r| r.get(0)).optional()?;
    let calendar = match before {
        Some(id) => id,
        None => new_calendar(conn, account_id, email, &uid)?,
    };
    let keep = Keep { conn, calendar, email };
    let zone = db::calendar::saved_time_zone(conn);

    let mut singles = Vec::new();
    let mut series: BTreeMap<(String, String), Vec<Synced>> = BTreeMap::new();
    for e in events {
        match e.series.clone() {
            Some(s) => series.entry((e.calendar_id.clone(), s)).or_default().push(e),
            None => singles.push(e),
        }
    }
    let mut copied = 0;
    for e in &singles {
        keep.add(e, plain(e))?;
        copied += 1;
    }
    for ((_, series_id), instances) in series {
        let rule: Option<String> = conn
            .query_row("SELECT rule FROM google_series WHERE account_id = ?1 AND event_id = ?2", params![account_id, series_id], |r| r.get(0))
            .optional()?
            .flatten();
        copied += match rule {
            Some(rule) => keep_series(&keep, &series_id, &rule, &instances, zone.as_deref())?,
            None => {
                for e in &instances {
                    keep.add(e, plain(e))?;
                }
                instances.len()
            }
        };
    }
    Ok(Some((calendar, copied)))
}

fn new_calendar(conn: &Connection, account_id: i64, email: &str, uid: &str) -> Result<i64, CalendarsError> {
    let color: Option<String> = conn
        .query_row(
            "SELECT color FROM google_calendars WHERE account_id = ?1 ORDER BY is_primary DESC, summary LIMIT 1",
            [account_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let color = color.as_deref().map_or("blue", crate::calendar::store::nearest_color);
    Ok(db::calendars::create_as(conn, Some(uid), &calendar_name(email), color)?.id)
}

/// Where the events are being kept.
struct Keep<'a> {
    conn: &'a Connection,
    calendar: i64,
    email: &'a str,
}

impl Keep<'_> {
    /// Add `data`, copied from the Google event (or series) `event_id`, in
    /// place of the copy an earlier keep made of it (with the occurrences
    /// the user changed in it since).
    fn add_as(&self, calendar_id: &str, event_id: &str, mut data: CreateEvent) -> Result<String, DbError> {
        let uid = kept_uid(self.email, calendar_id, event_id);
        self.conn.execute("DELETE FROM calendar_events WHERE calendar_id = ?1 AND uid = ?2", params![self.calendar, uid])?;
        data.source_uid = Some(uid);
        db::calendar_series::prepare_new_rule(&mut data).map_err(DbError::invalid)?;
        Ok(db::calendar::create_event_in(self.conn, &data, Some(self.calendar))?.id)
    }

    fn add(&self, e: &Synced, data: CreateEvent) -> Result<String, DbError> {
        self.add_as(&e.calendar_id, &e.event_id, data)
    }
}

/// The guests and the organizer, as lines after the description.
fn described(e: &Synced) -> String {
    let guests: Vec<String> = serde_json::from_str(&e.attendees).unwrap_or_default();
    let mut lines = Vec::new();
    if !e.organizer.is_empty() {
        lines.push(format!("Organizer: {}", e.organizer));
    }
    if !guests.is_empty() {
        lines.push(format!("Guests: {}", guests.join(", ")));
    }
    match (e.description.is_empty(), lines.is_empty()) {
        (_, true) => e.description.clone(),
        (true, false) => lines.join("\n"),
        (false, false) => format!("{}\n\n{}", e.description, lines.join("\n")),
    }
}

/// The earliest of Google's reminders (most minutes before), for a timed event.
fn reminder(e: &Synced) -> Option<i64> {
    if e.all_day {
        return None;
    }
    let list: Vec<i64> = serde_json::from_str(e.reminders.as_deref()?).ok()?;
    list.into_iter().max()
}

/// Rave's times of a synced event: UTC as it is; all-day from 00:00 on the
/// first day to 23:59:59 on the last (Google's end is the day after).
fn times(e: &Synced) -> (String, String) {
    crate::calendar::store::shown_times(e.start.clone(), e.end.clone(), e.all_day)
}

fn plain(e: &Synced) -> CreateEvent {
    let (start_time, end_time) = times(e);
    CreateEvent {
        title: e.summary.clone(),
        description: described(e),
        location: e.location.clone(),
        start_time,
        end_time,
        all_day: e.all_day,
        recurrence_rule: None,
        attendees: "[]".to_string(),
        organizer: String::new(),
        status: "confirmed".to_string(),
        source: "manual".to_string(),
        source_uid: None,
        source_message_uid: None,
        source_message_folder: None,
        meeting_url: e.meeting_url.clone(),
        color: None,
        reminder_minutes: reminder(e),
        time_zone: None,
    }
}

/// A time as the series' master keeps it: all-day as floating midnight, a
/// timed one on the wall clock of `zone` (so the series keeps its local time
/// across daylight saving), or UTC without a zone.
fn master_time(s: &str, all_day: bool, zone: Option<chrono_tz::Tz>) -> Option<(NaiveDateTime, TimeForm)> {
    let (t, form) = parse_stored_time(s)?;
    Some(match (all_day, form, zone) {
        (true, _, _) => (t.date().and_hms_opt(0, 0, 0)?, TimeForm::Floating),
        (false, TimeForm::Utc, Some(z)) => (z.from_utc_datetime(&t).naive_local(), TimeForm::Floating),
        _ => (t, form),
    })
}

/// A Google series as one of Rave's: the rule from its first occurrence;
/// occurrences Google no longer lists (removed) left out, and those that
/// were changed left out of the rule and kept as events of their own.
fn keep_series(keep: &Keep<'_>, series_id: &str, rule: &str, instances: &[Synced], zone: Option<&str>) -> Result<usize, DbError> {
    let conn = keep.conn;
    let tz: Option<chrono_tz::Tz> = zone.and_then(|z| z.parse().ok());
    let first = &instances[0];
    let all_day = first.all_day;
    let original = |e: &Synced| master_time(e.original_start.as_deref().unwrap_or(&e.start), all_day, tz);
    let (Some((start, form)), Some((first_end, _))) = (original(first), master_time(&first.end, all_day, tz)) else {
        for e in instances {
            keep.add(e, plain(e))?;
        }
        return Ok(instances.len());
    };
    // The first one's own length (it may have been moved: its own start).
    let length = master_time(&first.start, all_day, tz).map_or(Duration::zero(), |(s, _)| first_end - s);
    let (start_s, end_s) = if all_day {
        let end = start + length - Duration::seconds(1);
        (format_stored_time(start, form), format_stored_time(end.max(start), form))
    } else {
        (format_stored_time(start, form), format_stored_time(start + length, form))
    };
    let mut master = plain(first);
    master.start_time = start_s;
    master.end_time = end_s;
    master.recurrence_rule = Some(rule.to_string());
    master.time_zone = if form == TimeForm::Floating && !all_day { zone.map(str::to_string) } else { None };
    let id = keep.add_as(&first.calendar_id, series_id, master)?;
    let stored_rule: Option<String> = conn
        .query_row("SELECT recurrence_rule FROM calendar_events WHERE id = ?1", [&id], |r| r.get(0))?;
    let Some(stored_rule) = stored_rule else { return Ok(1) };

    // Every occurrence the rule gives up to the last one Google listed.
    let last = instances.iter().filter_map(|e| original(e).map(|(s, _)| s)).max().unwrap_or(start);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let expected: BTreeSet<NaiveDateTime> =
        occurrence_starts(&id, &stored_rule, start, form, start, last, deadline).map_err(|e| DbError::corrupt(format!("{e:?}")))?.into_iter().collect();

    let mut present = BTreeSet::new();
    let mut copied = 1;
    for e in instances {
        let Some((orig, _)) = original(e) else { continue };
        let moved = master_time(&e.start, all_day, tz).map(|(s, _)| s) != Some(orig);
        let changed = moved || e.summary != first.summary || e.location != first.location;
        if !changed && expected.contains(&orig) {
            present.insert(orig);
        } else {
            // Changed at Google: an event of its own, out of the rule.
            keep.add(e, plain(e))?;
            copied += 1;
        }
    }
    let exdates: Vec<String> = expected.difference(&present).map(|s| format_stored_time(*s, form)).collect();
    if !exdates.is_empty() {
        let json = serde_json::to_string(&exdates)?;
        conn.execute("UPDATE calendar_events SET exdates = ?2 WHERE id = ?1", params![id, json])?;
    }
    Ok(copied)
}

#[cfg(test)]
#[path = "keep_tests.rs"]
mod tests;
