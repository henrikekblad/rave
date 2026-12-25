//! Calendar events (`calendar.read`, `calendar.write`): listing them, free
//! time, creating, changing and deleting events, and answering invitations.

use serde::Deserialize;
use serde_json::{Value, json};

use super::mailbox::fid;
use super::{ToolCtx, ToolDef, ToolError, ToolOutput, cut, outcome, untrusted, user_db, AUDIT_NAME_CHARS, MAX_EVENTS};
use crate::auth::app_tokens::{SCOPE_CALENDAR_READ, SCOPE_CALENDAR_WRITE, SCOPE_MAIL_SEND};
use crate::calendar::events;
use crate::db::calendar_series::Scope;
use crate::db;

pub(super) const LIST_EVENTS: ToolDef = ToolDef {
    name: "list_events",
    title: "List calendar events",
    scope: SCOPE_CALENDAR_READ,
    needs_login: false,
    read_only: true,
    description: "Events in the user's calendars (Rave's own and connected ones) between start and end, recurring ones \
expanded. Times are as stored: with an offset or Z, or floating local times in the event's time_zone. calendar_id: \
which of Rave's own calendars an event is in, as list_calendars names it.",
    schema: || {
        json!({ "type": "object", "properties": {
            "start": { "type": "string", "description": "YYYY-MM-DD or YYYY-MM-DDTHH:MM:SS" },
            "end": { "type": "string", "description": "YYYY-MM-DD or YYYY-MM-DDTHH:MM:SS (at most 400 days after start)" }
        }, "required": ["start", "end"] })
    },
    run: run!(list_events),
};

pub(super) const FIND_FREE_TIME: ToolDef = ToolDef {
    name: "find_free_time",
    title: "Find free time",
    scope: SCOPE_CALENDAR_READ,
    needs_login: false,
    read_only: true,
    description: "Free stretches of at least duration_minutes between the user's events, within working hours \
(day_start–day_end in time_zone; weekends only if asked). All-day events do not count as busy.",
    schema: || {
        json!({ "type": "object", "properties": {
            "start": { "type": "string", "description": "YYYY-MM-DD or a date and time" },
            "end": { "type": "string", "description": "YYYY-MM-DD or a date and time (at most 62 days after start)" },
            "duration_minutes": { "type": "integer", "minimum": 5, "maximum": 1440 },
            "time_zone": { "type": "string", "description": "IANA zone, e.g. Europe/Stockholm; default: the user's calendar zone" },
            "day_start": { "type": "string", "default": "09:00" },
            "day_end": { "type": "string", "default": "17:00" },
            "include_weekends": { "type": "boolean", "default": false },
            "max_results": { "type": "integer", "minimum": 1, "maximum": 50, "default": 10 }
        }, "required": ["start", "end", "duration_minutes"] })
    },
    run: run!(find_free_time),
};

pub(super) const CREATE_EVENT: ToolDef = ToolDef {
    name: "create_event",
    title: "Create an event",
    scope: SCOPE_CALENDAR_WRITE,
    needs_login: false,
    read_only: false,
    description: "Add an event to one of the user's calendars: calendar_id from list_calendars (a writable one), else Rave's \
own. Times are local in time_zone (default: the user's calendar zone), YYYY-MM-DDTHH:MM:SS; for all_day, dates. \
attendees: guests' email addresses. Invitations are mailed (by the server for Google, Outlook or a CalDAV server \
that schedules; by Rave from the user's address for Rave's calendars and other CalDAV ones) only if this token also \
has the scope mail.send (it counts against the send limit). Without mail.send a Google, Rave or plain CalDAV event is \
saved with its guests but nobody is told, and Outlook or a scheduling CalDAV server is refused; the result says \
whether the guests were told. Only add guests when the user asked for it.",
    schema: || {
        json!({ "type": "object", "properties": {
            "title": { "type": "string" },
            "start": { "type": "string" },
            "end": { "type": "string" },
            "all_day": { "type": "boolean", "default": false },
            "location": { "type": "string" },
            "description": { "type": "string" },
            "time_zone": { "type": "string", "description": "IANA zone" },
            "calendar_id": { "type": "string", "description": "From list_calendars; default rave (Rave's own default calendar)" },
            "attendees": { "type": "array", "items": { "type": "string" }, "maxItems": super::calendars::MAX_GUESTS, "description": "Guests' email addresses" }
        }, "required": ["title", "start", "end"] })
    },
    run: run!(create_event),
};

pub(super) const RESPOND_TO_INVITATION: ToolDef = ToolDef {
    name: "respond_to_invitation",
    title: "Answer an invitation",
    scope: SCOPE_CALENDAR_WRITE,
    needs_login: true,
    read_only: false,
    description: "Accept, tentatively accept or decline a meeting invitation, as Rave's invitation card does: either an \
event in a connected calendar (event_id from list_events) or an invitation mail (folder and uid). The organizer is told \
the answer (by their calendar server, or by a reply mail). A reply mail is a send: it also needs the scope mail.send, \
counts against the send limit, and is refused when the invitation's organizer did not send the mail.",
    schema: || {
        json!({ "type": "object", "properties": {
            "response": { "type": "string", "enum": ["accepted", "tentative", "declined"] },
            "event_id": { "type": "string" },
            "folder": { "type": "string" },
            "uid": { "type": "integer", "minimum": 1 }
        }, "required": ["response"] })
    },
    run: run!(respond),
};

pub(super) const UPDATE_EVENT: ToolDef = ToolDef {
    name: "update_event",
    title: "Change an event",
    scope: SCOPE_CALENDAR_WRITE,
    needs_login: false,
    read_only: false,
    description: "Change the title, time, location, description or guests of an event in the user's calendars (event_id \
from list_events); only the fields given change. Times: start and end together, local YYYY-MM-DDTHH:MM:SS in time_zone \
(default: the event's zone, else the user's calendar zone), dates for an all-day event. attendees replaces the guest \
list ([] removes every guest). Changing a meeting tells its guests as create_event does: only with the scope mail.send, \
else Google is asked not to mail them, Rave mails nobody, and Outlook or a scheduling CalDAV server is refused; the result says whether \
they were told. Invitations and other people's meetings are refused (answer them with respond_to_invitation), as are \
read-only calendars. A recurring event (recurring true in list_events) needs scope: this (only this occurrence), \
following (this and the later ones) or all. Connected calendars are changed on their server; a clash with a change \
made there is refused as a conflict.",
    schema: || {
        json!({ "type": "object", "properties": {
            "event_id": { "type": "string" },
            "title": { "type": "string" },
            "start": { "type": "string" },
            "end": { "type": "string" },
            "location": { "type": "string" },
            "description": { "type": "string" },
            "time_zone": { "type": "string", "description": "IANA zone of start and end" },
            "attendees": { "type": "array", "items": { "type": "string" }, "maxItems": super::calendars::MAX_GUESTS, "description": "The guests' email addresses (replaces the list)" },
            "scope": { "type": "string", "enum": ["this", "following", "all"], "description": "Which occurrences of a recurring event" }
        }, "required": ["event_id"] })
    },
    run: run!(update_event),
};

pub(super) const DELETE_EVENT: ToolDef = ToolDef {
    name: "delete_event",
    title: "Delete an event",
    scope: SCOPE_CALENDAR_WRITE,
    needs_login: false,
    read_only: false,
    description: "Delete an event from the user's calendars (event_id from list_events), as Rave's calendar does. The \
same rules as update_event: a meeting's guests get a cancellation only with the scope mail.send (else Google is asked \
not to mail them, Rave mails nobody, and Outlook or a scheduling CalDAV server is refused), no invitations or other people's meetings, no \
read-only calendars, and a recurring event needs scope (this, following or all). Only when the user has asked for it.",
    schema: || {
        json!({ "type": "object", "properties": {
            "event_id": { "type": "string" },
            "scope": { "type": "string", "enum": ["this", "following", "all"], "description": "Which occurrences of a recurring event" }
        }, "required": ["event_id"] })
    },
    run: run!(delete_event),
};

fn utc_zone() -> chrono_tz::Tz {
    chrono_tz::UTC
}

/// A range bound as the calendar compares it (`YYYY-MM-DDTHH:MM:SS`).
fn range_bound(s: &str, end: bool) -> Result<String, ToolError> {
    let s = s.trim();
    if chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok() {
        return Ok(format!("{s}T{}", if end { "23:59:59" } else { "00:00:00" }));
    }
    if crate::mcp::free_time::parse_time(s, utc_zone()).is_some() {
        return Ok(s.to_string());
    }
    Err(format!("Not a date or date and time: {s}").into())
}

async fn events_between(ctx: &ToolCtx, start: &str, end: &str, max_days: i64) -> Result<Vec<Value>, ToolError> {
    let (start, end) = (range_bound(start, false)?, range_bound(end, true)?);
    let (a, b) = (crate::mcp::free_time::parse_time(&start, utc_zone()), crate::mcp::free_time::parse_time(&end, utc_zone()));
    match (a, b) {
        (Some(a), Some(b)) if b < a => return Err("end is before start".into()),
        (Some(a), Some(b)) if b - a > chrono::Duration::days(max_days) => return Err(format!("At most {max_days} days at a time").into()),
        _ => {}
    }
    let found = outcome(events::list(&ctx.services.db_pool_manager, &ctx.session.user_hash, start, end).await).await?;
    Ok(found.into_iter().map(|e| serde_json::to_value(e).unwrap_or(Value::Null)).collect())
}

#[derive(Deserialize)]
struct RangeArgs {
    start: String,
    end: String,
}

async fn list_events(ctx: &ToolCtx, a: RangeArgs) -> Result<ToolOutput, ToolError> {
    let events = events_between(ctx, &a.start, &a.end, 400).await?;
    let default = super::calendars::default_calendar(ctx).await?;
    let total = events.len();
    let rows: Vec<Value> = events
        .iter()
        .take(MAX_EVENTS)
        .map(|e| {
            let attendees: Vec<Value> = e["attendees"]
                .as_str()
                .and_then(|j| serde_json::from_str::<Vec<Value>>(j).ok())
                .unwrap_or_default()
                .into_iter()
                .take(20)
                .collect();
            json!({
                "id": e["id"],
                "title": e["title"],
                "start": e["start_time"],
                "end": e["end_time"],
                "all_day": e["all_day"],
                "time_zone": e["time_zone"],
                "location": e["location"],
                "description": cut(e["description"].as_str().unwrap_or(""), 500).0,
                "organizer": e["organizer"],
                "attendees": attendees,
                "status": e["status"],
                "recurring": !e["recurrence_rule"].is_null(),
                "source": e["source"],
                "calendar_id": super::calendars::event_calendar(e, default),
            })
        })
        .collect();
    let count = rows.len();
    let data = json!({ "total": total, "events": rows });
    let summary = if total > count { format!("{count} of {total} events (narrow the range for the rest).") } else { format!("{count} events.") };
    Ok(ToolOutput { text: untrusted(&summary, &data), count: Some(count as i64), detail: None })
}

#[derive(Deserialize)]
struct FreeArgs {
    start: String,
    end: String,
    duration_minutes: i64,
    time_zone: Option<String>,
    day_start: Option<String>,
    day_end: Option<String>,
    #[serde(default)]
    include_weekends: bool,
    max_results: Option<usize>,
}

pub(super) async fn user_zone(ctx: &ToolCtx, asked: Option<&str>) -> Result<chrono_tz::Tz, ToolError> {
    if let Some(z) = asked {
        return z.trim().parse::<chrono_tz::Tz>().map_err(|_| ToolError::from(format!("Unknown time zone: {z}")));
    }
    let saved = user_db(ctx, |c| Ok(db::calendar::saved_time_zone(c))).await?;
    Ok(saved.and_then(|z| z.parse().ok()).unwrap_or(chrono_tz::UTC))
}

async fn find_free_time(ctx: &ToolCtx, a: FreeArgs) -> Result<ToolOutput, ToolError> {
    use crate::mcp::free_time::{Window, free_slots, parse_time};
    if !(5..=1440).contains(&a.duration_minutes) {
        return Err("duration_minutes must be 5 to 1440".into());
    }
    let zone = user_zone(ctx, a.time_zone.as_deref()).await?;
    let hm = |s: Option<&str>, default: &str| {
        let s = s.unwrap_or(default);
        chrono::NaiveTime::parse_from_str(s, "%H:%M").map_err(|_| ToolError::from(format!("Not a time (HH:MM): {s}")))
    };
    let (day_start, day_end) = (hm(a.day_start.as_deref(), "09:00")?, hm(a.day_end.as_deref(), "17:00")?);
    if day_end <= day_start {
        return Err("day_end must be after day_start".into());
    }
    let start = parse_time(&range_bound(&a.start, false)?, zone).ok_or_else(|| ToolError::from("Bad start"))?;
    let end = parse_time(&range_bound(&a.end, true)?, zone).ok_or_else(|| ToolError::from("Bad end"))?;
    let events = events_between(ctx, &a.start, &a.end, 62).await?;
    let busy: Vec<_> = events
        .iter()
        .filter(|e| !e["all_day"].as_bool().unwrap_or(false))
        .filter(|e| !matches!(e["status"].as_str(), Some("cancelled" | "declined")))
        .filter_map(|e| {
            let z = e["time_zone"].as_str().and_then(|z| z.parse::<chrono_tz::Tz>().ok()).unwrap_or(zone);
            Some((parse_time(e["start_time"].as_str()?, z)?, parse_time(e["end_time"].as_str()?, z)?))
        })
        .collect();
    let window = Window {
        start,
        end,
        zone,
        day_start,
        day_end,
        weekends: a.include_weekends,
        min_length: chrono::Duration::minutes(a.duration_minutes),
        max_results: a.max_results.unwrap_or(10).clamp(1, 50),
    };
    let slots: Vec<Value> = free_slots(busy, &window)
        .into_iter()
        .map(|(s, e)| json!({ "start": s.with_timezone(&zone).to_rfc3339(), "end": e.with_timezone(&zone).to_rfc3339(), "minutes": (e - s).num_minutes() }))
        .collect();
    let count = slots.len();
    let data = json!({ "time_zone": zone.name(), "free": slots });
    Ok(ToolOutput { text: data.to_string(), count: Some(count as i64), detail: None })
}

#[derive(Deserialize)]
struct EventArgs {
    title: String,
    start: String,
    end: String,
    #[serde(default)]
    all_day: bool,
    #[serde(default)]
    location: String,
    #[serde(default)]
    description: String,
    time_zone: Option<String>,
    calendar_id: Option<String>,
    #[serde(default)]
    attendees: Vec<String>,
}

async fn create_event(ctx: &ToolCtx, a: EventArgs) -> Result<ToolOutput, ToolError> {
    if a.title.trim().is_empty() || a.title.chars().count() > 300 {
        return Err("Give a title (at most 300 characters)".into());
    }
    if a.description.chars().count() > 10_000 || a.location.chars().count() > 500 {
        return Err("The description or location is too long".into());
    }
    let zone = user_zone(ctx, a.time_zone.as_deref()).await?;
    let (start, end) = event_times(a.all_day, &a.start, &a.end)?;
    let guests = super::calendars::guest_list(&a.attendees)?;
    let target = super::calendars::target(ctx, a.calendar_id.as_deref()).await?;
    let mine = my_addresses_lower(ctx).await;
    let others = guests.iter().any(|g| !mine.contains(&g.to_lowercase()));
    let mut told = super::calendars::plan(ctx, target.home, others).await?;
    // As the web's create form sends it (the fields it leaves out at their defaults).
    let event = db::calendar::CreateEvent {
        title: a.title.trim().to_string(),
        description: a.description,
        location: a.location,
        start_time: start,
        end_time: end,
        all_day: a.all_day,
        recurrence_rule: None,
        attendees: serde_json::to_string(&guests).unwrap_or_else(|_| "[]".into()),
        organizer: String::new(),
        status: "confirmed".into(),
        source: "manual".into(),
        source_uid: None,
        source_message_uid: None,
        source_message_folder: None,
        meeting_url: None,
        color: None,
        reminder_minutes: None,
        time_zone: None,
    };
    let new = events::NewEvent { event, time_zone: Some(zone.name().to_string()), quiet: super::calendars::quiet(ctx, told.as_ref()) };
    let v = outcome(events::create(&ctx.services, &ctx.session, target.into, new).await).await?;
    // Counted as the web's create route counts it.
    ctx.services.db_pool_manager.stats().bump(&ctx.session.user_hash, crate::internal_stats::Key::CalendarCreated);
    super::calendars::charge(ctx, told.as_ref(), &v);
    let mut data = json!({ "id": v["id"], "title": v["title"], "start": v["start_time"], "end": v["end_time"], "all_day": v["all_day"], "time_zone": v["time_zone"], "status": v["status"] });
    let calendar = a.calendar_id.as_deref().map(str::trim).filter(|c| !c.is_empty()).unwrap_or("rave").to_string();
    data["calendar_id"] = json!(calendar);
    data["attendees"] = json!(guests);
    let mut detail = json!({ "calendar_id": calendar, "attendees": guests.len() });
    let mut summary = String::from("Event created.");
    if let Some(t) = &mut told {
        t.after(&v);
        data["guests"] = t.json();
        detail["guests_told"] = json!(t.told);
        summary = format!("Event created. {}", t.note);
    }
    Ok(ToolOutput { text: untrusted(&summary, &data), count: Some(1), detail: Some(detail) })
}

/// The user's addresses (identities, login, connected accounts), lower case.
async fn my_addresses_lower(ctx: &ToolCtx) -> Vec<String> {
    events::my_addresses(&ctx.services.db_pool_manager, &ctx.session)
        .await
        .into_iter()
        .map(|m| m.trim().to_lowercase())
        .collect()
}

#[derive(Deserialize)]
struct RespondArgs {
    response: String,
    event_id: Option<String>,
    folder: Option<String>,
    uid: Option<u32>,
}

/// What an answer that goes by mail must pass: it is a send, so it needs
/// `mail.send` (beyond `calendar.write`) and counts against the send limit.
/// Answers through a calendar's own API do not.
fn mail_gate(ctx: &ToolCtx) -> crate::messages::invite::MailGate {
    let (scope, token_id, mcp) = (ctx.token.scope.clone(), ctx.token.id.clone(), std::sync::Arc::clone(&ctx.services.mcp));
    crate::messages::invite::MailGate(std::sync::Arc::new(move || {
        if !crate::auth::app_tokens::has_scope(&scope, SCOPE_MAIL_SEND) {
            return Err("This invitation is answered by mailing the organizer, which needs the scope mail.send as well \
(this token does not have it). The user can answer it in Rave, or create a token with mail.send."
                .to_string());
        }
        mcp.take_send(&token_id)
    }))
}

async fn respond(ctx: &ToolCtx, a: RespondArgs) -> Result<ToolOutput, ToolError> {
    let response = a.response.trim().to_lowercase();
    if !matches!(response.as_str(), "accepted" | "tentative" | "declined") {
        return Err("response must be accepted, tentative or declined".into());
    }
    let gate = mail_gate(ctx);
    let v = match (a.event_id, a.folder, a.uid) {
        (Some(id), None, None) => outcome(events::respond(&ctx.services, &ctx.session, Some(&gate), &id, &response).await).await?,
        (None, Some(folder), Some(uid)) => {
            let body = crate::messages::invite::ReplyBody { response: response.to_uppercase(), calendar: None };
            outcome(crate::messages::invite::reply(&ctx.services, &ctx.session, Some(&gate), &fid(ctx, &folder), uid, body).await).await?
        }
        _ => return Err("Give either event_id, or folder and uid of the invitation mail".into()),
    };
    let audit = json!({ "organizer": v["organizer"], "via": v["via"] });
    Ok(ToolOutput { text: json!({ "status": "answered", "response": response, "via": v["via"] }).to_string(), count: Some(1), detail: Some(audit) })
}

/// Start and end as the calendar stores them: local date-times, or for an
/// all-day event its days (`T00:00:00` to `T23:59:59`, as the web's form).
fn event_times(all_day: bool, start: &str, end: &str) -> Result<(String, String), ToolError> {
    let (start, end) = if all_day {
        let d = |s: &str| chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| ToolError::from(format!("Not a date: {s}")));
        let (s, e) = (d(start)?, d(end)?);
        (format!("{s}T00:00:00"), format!("{e}T23:59:59"))
    } else {
        let t = |s: &str| {
            let s = s.trim();
            chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M"))
                .map(|t| t.format("%Y-%m-%dT%H:%M:%S").to_string())
                .map_err(|_| ToolError::from(format!("Not a local date and time (YYYY-MM-DDTHH:MM:SS): {s}")))
        };
        (t(start)?, t(end)?)
    };
    if end < start {
        return Err("end is before start".into());
    }
    Ok((start, end))
}

/// One row of a series, as far as the meeting check goes.
struct SeriesRow {
    attendees: String,
    organizer: String,
    source: String,
    guest_copy: bool,
}

/// Every stored row of the series `e` is part of: the master and its
/// overrides in Rave's calendar, the instances of a Google series, the
/// VEVENTs of the same CalDAV object or a Graph series' master and
/// instances. An event outside a series is its own only row.
fn series_rows(conn: &rusqlite::Connection, id: &str, series: Option<&str>) -> Result<Vec<SeriesRow>, String> {
    let read = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<Vec<SeriesRow>, String> {
        let mut st = conn.prepare(sql).map_err(|e| e.to_string())?;
        st.query_map(p, |r| {
            Ok(SeriesRow {
                attendees: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                organizer: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                source: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                guest_copy: r.get::<_, Option<i64>>(3)?.unwrap_or(0) != 0,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
    };
    if let Some(rest) = id.strip_prefix("google:") {
        let (account, event) = rest.split_once(':').ok_or("Not an event id")?;
        let series = series.unwrap_or(event);
        return read(
            "SELECT attendees, '', '', guest_copy FROM google_events WHERE account_id = ?1 AND (recurring_event_id = ?2 OR event_id = ?2)",
            &[&account, &series],
        );
    }
    if let Some((calendar, event)) = crate::calendar::store::parse_cal_id(id) {
        return read(
            "WITH me AS (SELECT object_href, COALESCE(series_master_id, event_id) AS master FROM cal_events WHERE calendar_id = ?1 AND event_id = ?2)
             SELECT attendees, '', '', guest_copy FROM cal_events
             WHERE calendar_id = ?1 AND (event_id = ?2
                OR object_href = (SELECT object_href FROM me)
                OR series_master_id = (SELECT master FROM me)
                OR event_id = (SELECT master FROM me))",
            &[&calendar, &event],
        );
    }
    let master = series.unwrap_or(id);
    read("SELECT attendees, organizer, source, 0 FROM calendar_events WHERE id = ?1 OR series_id = ?1", &[&master])
}

const MEETING_REFUSAL: &str = "This event is an invitation or someone else's meeting: agents do not change or delete it. \
Answer it with respond_to_invitation; the user can remove it in Rave.";

/// An event an agent may change or delete: as `GET /api/calendar/events/{id}`
/// gives it, the recurrence scope, and whether the change reaches guests
/// (the event or any row of its series, the master's guests included
/// whatever the scope: a changed occurrence's own list says nothing of who
/// Rave mails, has guests other than the user).
struct Writable {
    event: Value,
    scope: Scope,
    guests: bool,
}

/// The event when an agent may change or delete it: not an invitation or
/// someone else's meeting, and a recurring one only with `scope`; with
/// `following` or `all`, no other occurrence of the series may be one
/// either. Who tells the guests is [`super::calendars::plan`]'s; read-only
/// calendars are refused by the calendar routes themselves.
///
/// Other calendars (Google, CalDAV, Microsoft) store an organizer for every
/// event, the user's own too (or a secondary calendar's id), so there the
/// provider's own "someone else organizes it" (`guest_copy`) decides; in
/// Rave's own calendar an organizer that is none of the user's addresses does.
async fn writable_event(ctx: &ToolCtx, id: &str, scope: Option<&str>) -> Result<Writable, ToolError> {
    let e = outcome(events::get(&ctx.services.db_pool_manager, &ctx.session, id).await).await?;
    let e = serde_json::to_value(e).unwrap_or(Value::Null);
    let remote = crate::calendar::store::is_remote_id(id);
    let mine = my_addresses_lower(ctx).await;
    let someone_elses = |organizer: &str| {
        let o = organizer.trim().to_lowercase();
        let o = o.trim_start_matches("mailto:");
        !o.is_empty() && !mine.iter().any(|m| m == o)
    };
    let invitation =
        e["guest_copy"].as_bool() == Some(true) || e["source"] == "invite" || (!remote && someone_elses(e["organizer"].as_str().unwrap_or("")));
    if invitation {
        return Err(MEETING_REFUSAL.into());
    }
    let mut guests = super::calendars::others_in(e["attendees"].as_str().unwrap_or(""), &mine);
    let recurring = !e["recurrence_rule"].is_null() || !e["series_id"].is_null();
    let scope = match (recurring, scope.map(str::trim)) {
        (_, Some("this")) | (false, None) => Scope::This,
        (_, Some("following")) => Scope::Following,
        (_, Some("all")) => Scope::All,
        (true, None) => {
            return Err("This event repeats: give scope this (only this occurrence), following (this one and the later ones) \
or all (every occurrence)."
                .into());
        }
        (_, Some(other)) => return Err(format!("scope must be this, following or all, not {other}").into()),
    };
    if recurring {
        let (id, series) = (id.to_string(), e["series_id"].as_str().map(str::to_string));
        let rows = user_db(ctx, move |c| series_rows(c, &id, series.as_deref())).await?;
        if scope != Scope::This && rows.iter().any(|r| r.guest_copy || r.source == "invite" || (!remote && someone_elses(&r.organizer))) {
            return Err("An occurrence of this series is an invitation or someone else's meeting: agents do not change or delete \
it. Use scope this for another occurrence, or the user can change it in Rave."
                .into());
        }
        guests |= rows.iter().any(|r| super::calendars::others_in(&r.attendees, &mine));
    }
    Ok(Writable { event: e, scope, guests })
}

#[derive(Deserialize)]
struct UpdateEventArgs {
    event_id: String,
    title: Option<String>,
    start: Option<String>,
    end: Option<String>,
    location: Option<String>,
    description: Option<String>,
    time_zone: Option<String>,
    attendees: Option<Vec<String>>,
    scope: Option<String>,
}

async fn update_event(ctx: &ToolCtx, a: UpdateEventArgs) -> Result<ToolOutput, ToolError> {
    if a.title.as_deref().is_some_and(|t| t.trim().is_empty() || t.chars().count() > 300) {
        return Err("A title must have text (at most 300 characters)".into());
    }
    if a.description.as_deref().is_some_and(|d| d.chars().count() > 10_000) || a.location.as_deref().is_some_and(|l| l.chars().count() > 500) {
        return Err("The description or location is too long".into());
    }
    if a.start.is_some() != a.end.is_some() {
        return Err("Give start and end together".into());
    }
    if [&a.title, &a.start, &a.location, &a.description].iter().all(|f| f.is_none()) && a.attendees.is_none() {
        return Err("Give at least one of title, start and end, location, description, attendees".into());
    }
    let guests = a.attendees.as_deref().map(super::calendars::guest_list).transpose()?;
    let Writable { event: current, scope, guests: had_guests } = writable_event(ctx, &a.event_id, a.scope.as_deref()).await?;
    let mine = my_addresses_lower(ctx).await;
    let gets_guests = guests.as_ref().is_some_and(|g| g.iter().any(|g| !mine.contains(&g.to_lowercase())));
    let home = super::calendars::home_of(ctx, &a.event_id).await?;
    let mut told = super::calendars::plan(ctx, home, had_guests || gets_guests).await?;
    let mut body = db::calendar::UpdateEvent {
        title: a.title.map(|t| t.trim().to_string()),
        location: a.location,
        description: a.description,
        attendees: guests.as_ref().map(|g| serde_json::to_string(g).unwrap_or_else(|_| "[]".into())),
        ..Default::default()
    };
    let mut zone = None;
    if let (Some(start), Some(end)) = (&a.start, &a.end) {
        let (s, e) = event_times(current["all_day"].as_bool().unwrap_or(false), start, end)?;
        body.start_time = Some(s);
        body.end_time = Some(e);
        // The given zone, else the event's own, else the user's.
        let z = match a.time_zone.as_deref().or(current["time_zone"].as_str()) {
            Some(z) => user_zone(ctx, Some(z)).await?,
            None => user_zone(ctx, None).await?,
        };
        zone = Some(z.name().to_string());
    }
    let change = events::Change { event: body, time_zone: zone, calendar_id: None, scope, quiet: super::calendars::quiet(ctx, told.as_ref()), defer: false };
    let v = outcome(events::update(&ctx.services, &ctx.session, a.event_id.clone(), change).await).await?;
    super::calendars::charge(ctx, told.as_ref(), &v);
    let mut data = json!({ "id": v["id"], "title": v["title"], "start": v["start_time"], "end": v["end_time"], "all_day": v["all_day"], "time_zone": v["time_zone"], "status": v["status"] });
    let mut detail = json!({ "event_id": a.event_id, "scope": scope_name(scope) });
    if let Some(g) = &guests {
        detail["attendees"] = json!(g.len());
    }
    let mut summary = String::from("Event changed.");
    if let Some(t) = &mut told {
        t.after(&v);
        data["guests"] = t.json();
        detail["guests_told"] = json!(t.told);
        summary = format!("Event changed. {}", t.note);
    }
    Ok(ToolOutput { text: untrusted(&summary, &data), count: Some(1), detail: Some(detail) })
}

fn scope_name(s: Scope) -> &'static str {
    match s {
        Scope::This => "this",
        Scope::Following => "following",
        Scope::All => "all",
    }
}

#[derive(Deserialize)]
struct DeleteEventArgs {
    event_id: String,
    scope: Option<String>,
}

async fn delete_event(ctx: &ToolCtx, a: DeleteEventArgs) -> Result<ToolOutput, ToolError> {
    let Writable { event, scope, guests } = writable_event(ctx, &a.event_id, a.scope.as_deref()).await?;
    let title = cut(event["title"].as_str().unwrap_or(""), AUDIT_NAME_CHARS).0;
    let home = super::calendars::home_of(ctx, &a.event_id).await?;
    let mut told = super::calendars::plan(ctx, home, guests).await?;
    let v = outcome(events::delete(&ctx.services, &ctx.session, &a.event_id, scope, super::calendars::quiet(ctx, told.as_ref())).await).await?;
    super::calendars::charge(ctx, told.as_ref(), &v);
    let mut out = json!({ "status": "deleted", "event_id": a.event_id, "scope": scope_name(scope) });
    let mut detail = json!({ "event_id": a.event_id, "scope": scope_name(scope), "title": title });
    if let Some(t) = &mut told {
        t.after(&v);
        out["guests"] = t.json();
        detail["guests_told"] = json!(t.told);
    }
    Ok(ToolOutput { text: out.to_string(), count: Some(1), detail: Some(detail) })
}
