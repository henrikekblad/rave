//! A booking found in mail as an event in one of Rave's own calendars,
//! through the calendar's own create and update (`calendar::events`).
//! Adding it again updates the event made the first time (also from a
//! later mail about the same booking); a cancelled booking's event can be
//! taken out again.

use chrono::Duration;
use serde::Deserialize;
use serde_json::{Value, json};

use super::normalize::When;
use super::{Booking, store};
use crate::app::AppServices;
use crate::auth::session::SessionState;
use crate::calendar::events::{self, Change, NewEvent, NewEventIn};
use crate::db;
use crate::db::calendar::{CreateEvent, UpdateEvent};
use crate::error::AppError;
use crate::folder_cipher::FolderId;

/// Longest title and description taken from the web app (characters).
const MAX_TITLE: usize = 300;
const MAX_DESCRIPTION: usize = 4000;

#[derive(Debug, Default, Deserialize)]
pub struct AddBody {
    /// One of the user's own calendars (`calendars.id`); the default when not
    /// given, or where the event already is.
    #[serde(default)]
    pub calendar: Option<i64>,
    /// IANA zone of times the mail gives without a UTC offset (the browser's).
    #[serde(default)]
    pub time_zone: Option<String>,
    /// The event's title and description as the web app writes them, in the
    /// user's language; Rave's English ones when not given.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// The event's times: start, end, all day, and whether they are floating
/// (local times in `time_zone`) rather than UTC. An end can float after a
/// UTC start: an arrival the mail gives without its offset.
#[derive(Debug, PartialEq, Eq)]
pub struct Times {
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub floating: bool,
}

/// How far behind UTC a zone can be (UTC-12), in seconds.
const FURTHEST_BEHIND: i64 = 12 * 3600;

/// When the event is, from the booking's times: UTC when the mail gives
/// offsets (a flight from one zone to another keeps both ends right), else
/// local times; a date without a time makes it all day, from 00:00 on the
/// first day to 23:59:59 on the last (as the calendar's form stores days).
pub fn times(b: &Booking) -> Option<Times> {
    let start = b.start_when()?;
    if b.all_day() {
        let last = b.end_when().map_or_else(|| b.start.clone(), |e| e.local.format("%Y-%m-%d").to_string());
        let last = if last < b.start { b.start.clone() } else { last };
        return Some(Times { start: format!("{}T00:00:00", b.start), end: format!("{last}T23:59:59"), all_day: true, floating: true });
    }
    let fallback = |s: &When| When { local: s.local + Duration::minutes(if matches!(b.kind, super::BookingKind::Restaurant | super::BookingKind::Event) { 120 } else { 60 }), ..*s };
    let mut end = b.end_when().filter(|e| !e.date_only).unwrap_or_else(|| fallback(&start));
    // An end without an offset after a start with one: in the start's zone
    // only when the booking names no two places (the same place, as far as
    // anyone can tell); an arrival elsewhere keeps its wall clock, floating,
    // rather than a zone guessed wrong.
    let elsewhere = b.from.as_ref().and_then(|p| p.short()).zip(b.to.as_ref().and_then(|p| p.short())).is_some_and(|(f, t)| !f.eq_ignore_ascii_case(t));
    if start.offset.is_some() && end.offset.is_none() && !elsewhere {
        end.offset = start.offset;
    }
    if start.offset.is_none() {
        end.offset = None;
    }
    let mixed = start.offset.is_some() && end.offset.is_none();
    // Before the start (for a floating end: whatever its zone).
    if end.epoch() + if mixed { FURTHEST_BEHIND } else { 0 } < start.epoch() {
        end = fallback(&start);
    }
    let utc = |w: &When| chrono::DateTime::from_timestamp(w.epoch(), 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let wall = |w: &When| w.local.format("%Y-%m-%dT%H:%M:%S").to_string();
    Some(match (start.offset, end.offset) {
        (Some(_), Some(_)) => Times { start: utc(&start), end: utc(&end), all_day: false, floating: false },
        (Some(_), None) => Times { start: utc(&start), end: wall(&end), all_day: false, floating: false },
        _ => Times { start: wall(&start), end: wall(&end), all_day: false, floating: true },
    })
}

/// Rave's English description of the booking (the web app sends its own).
pub fn description(b: &Booking) -> String {
    let mut lines = Vec::new();
    if let Some(r) = &b.reference {
        lines.push(format!("Booking reference: {r}"));
    }
    if let Some(n) = &b.name {
        lines.push(n.clone());
    }
    if let (Some(from), Some(to)) = (&b.from, &b.to) {
        let name = |p: &super::BookingPlace| p.name.clone().or_else(|| p.code.clone()).unwrap_or_default();
        lines.push(format!("{} → {}", name(from), name(to)));
    }
    if let Some(g) = &b.gate {
        lines.push(g.clone());
    }
    if let Some(s) = &b.seat {
        lines.push(format!("Seat {s}"));
    }
    if let Some(n) = b.party_size {
        lines.push(format!("Party of {n}"));
    }
    if !b.people.is_empty() {
        lines.push(b.people.join(", "));
    }
    if let Some(u) = &b.url {
        lines.push(u.clone());
    }
    lines.join("\n")
}

fn clip(s: Option<String>, max: usize) -> Option<String> {
    s.map(|s| s.trim().chars().take(max).collect::<String>()).filter(|s| !s.is_empty())
}

async fn found(services: &AppServices, session: &SessionState, folder_id: &FolderId, uid: u32, idx: u32) -> Result<(String, store::FoundBooking), AppError> {
    let folder = crate::messages::access::folder_for(session, folder_id)?;
    let f = folder.clone();
    let one = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| store::one(conn, &f, uid, idx))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?
        .ok_or_else(|| AppError::NotFound("No such booking in this message".to_string()))?;
    Ok((folder, one))
}

/// Adds booking `idx` of the message to the calendar, or updates the event
/// made from it before. Answers `{event_id, updated, event}`.
pub async fn add(services: &AppServices, session: &SessionState, folder_id: &FolderId, uid: u32, idx: u32, body: AddBody) -> Result<Value, AppError> {
    let (folder, found) = found(services, session, folder_id, uid, idx).await?;
    let b = &found.booking;
    let t = times(b).ok_or_else(|| AppError::BadRequest("The booking has no time".to_string()))?;
    let title = clip(body.title, MAX_TITLE).unwrap_or_else(|| b.title());
    let description = clip(body.description, MAX_DESCRIPTION).unwrap_or_else(|| description(b));
    let location = b.location().unwrap_or_default();
    let time_zone = if t.floating && !t.all_day { body.time_zone } else { None };
    let (event, updated) = match found.event_id.clone() {
        Some(id) => {
            let change = UpdateEvent {
                title: Some(title),
                description: Some(description),
                location: Some(location),
                start_time: Some(t.start),
                end_time: Some(t.end),
                all_day: Some(t.all_day),
                ..Default::default()
            };
            let change = Change { event: change, time_zone, calendar_id: body.calendar, scope: Default::default(), quiet: true, defer: false };
            (events::update(&services.base(), session, id, change).await?, true)
        }
        None => {
            let event = CreateEvent {
                title,
                description,
                location,
                start_time: t.start,
                end_time: t.end,
                all_day: t.all_day,
                recurrence_rule: None,
                attendees: "[]".to_string(),
                organizer: String::new(),
                status: "confirmed".to_string(),
                source: "mail".to_string(),
                source_uid: None,
                source_message_uid: Some(i64::from(uid)),
                source_message_folder: Some(folder),
                meeting_url: None,
                color: None,
                reminder_minutes: None,
                time_zone: None,
            };
            let new = NewEvent { event, time_zone, quiet: true };
            (events::create(&services.base(), session, NewEventIn::Rave(body.calendar), new).await?, false)
        }
    };
    let event_id = event["id"].as_str().map(str::to_string).ok_or_else(|| AppError::InternalError("The event has no id".to_string()))?;
    let (key, id) = (found.key.clone(), event_id.clone());
    db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| store::link(conn, &key, Some(&id)))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(json!({ "event_id": event_id, "updated": updated, "event": event }))
}

/// Takes the event made from booking `idx` out of the calendar again (a
/// cancelled booking). Answers `{removed}`.
pub async fn remove(services: &AppServices, session: &SessionState, folder_id: &FolderId, uid: u32, idx: u32) -> Result<Value, AppError> {
    let (_, found) = found(services, session, folder_id, uid, idx).await?;
    let Some(id) = found.event_id else { return Ok(json!({ "removed": false })) };
    events::delete(&services.base(), session, &id, Default::default(), true).await?;
    let key = found.key;
    db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| store::link(conn, &key, None))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(json!({ "removed": true }))
}
