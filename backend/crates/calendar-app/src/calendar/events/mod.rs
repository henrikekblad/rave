//! Writing one event, wherever its calendar is: Rave's own calendars, a
//! calendar another user shares, Google, Outlook / Microsoft 365 (Graph) or
//! a CalDAV server. Each write ([`create`], [`update`], [`delete`],
//! [`respond`]) finds the event's calendar once ([`event_home`], or a new
//! event's [`NewEventIn`]) and hands it to that provider's module, as the
//! task lists do with their kinds (`tasks`). The calendar routes and the
//! agents' tools call these; [`list`] and [`get`] read events for both.
//!
//! The writes' answers are the API's JSON (an event, or `{"status": ...}`),
//! with what became of the guests' invitations where Rave sends them.

mod caldav;
mod google;
mod graph;
mod rave;
mod shared;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::session::SessionState;
use crate::calendar::caldav_accounts::edit::EventInput as EditInput;
use crate::calendar::scheduling::{self, deliver::Outcome, own};
use crate::db;
use crate::db::calendar::{CreateEvent, UpdateEvent};
use crate::db::calendar_series::Scope;
use crate::error::AppError;
use rave_app::Services;

/// An AI agent's answer (`crate::mcp`) passes this before a reply goes by
/// mail: the agent's own check (the `mail.send` scope, its send limit). An
/// answer through a calendar (Google, CalDAV, Microsoft) does not; the web
/// passes none. (The mail side of invitations, the server's
/// `messages::invite`, takes it too.)
#[derive(Clone)]
pub struct MailGate(pub Arc<dyn Fn() -> Result<(), String> + Send + Sync>);

impl MailGate {
    /// The agent's check, refused as the agent's own refusal (`MCP_REFUSED`).
    pub fn check(&self) -> Result<(), AppError> {
        (self.0)().map_err(|e| AppError::BadRequest(e).with_code(crate::error::codes::MCP_REFUSED))
    }
}

/// Which calendar an existing event is in (from its id): what a change,
/// deletion or answer dispatches on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventHome {
    /// An Outlook / Microsoft 365 calendar (`cal:` of a Microsoft account).
    Graph,
    /// Another `cal:` calendar: a CalDAV server's, or a subscription
    /// (`subscription`; the CalDAV writer refuses those as read-only).
    CalDav { calendar: i64, subscription: bool },
    Google { account_id: i64, event_id: String },
    /// Rave's own calendars.
    Rave,
    /// A calendar another user shares with this one (`share:<share>:<event>`).
    Shared,
}

/// Where the event `id` is.
pub async fn event_home(pool: &db::pool::DbPoolManager, user_hash: &str, id: &str) -> Result<EventHome, String> {
    if id.starts_with("share:") {
        return Ok(EventHome::Shared);
    }
    if let Some((calendar, _)) = super::store::parse_cal_id(id) {
        let kind = db::pool::with_user_db(pool, user_hash, move |c| super::store::calendar_kind(c, calendar)).await?;
        return Ok(match kind.as_deref() {
            Some("graph") => EventHome::Graph,
            Some("caldav") => EventHome::CalDav { calendar, subscription: false },
            _ => EventHome::CalDav { calendar, subscription: true },
        });
    }
    if let Some((account_id, event_id)) = super::google::parse_id(id) {
        return Ok(EventHome::Google { account_id, event_id });
    }
    Ok(EventHome::Rave)
}

/// A Google calendar a new event goes into.
#[derive(Clone, Debug, Deserialize)]
pub struct GoogleTarget {
    pub account_id: i64,
    pub calendar_id: String,
}

/// Which calendar a new event goes into: what [`create`] dispatches on.
#[derive(Clone, Debug)]
pub enum NewEventIn {
    Google(GoogleTarget),
    /// An Outlook / Microsoft 365 calendar (`cal_calendars.id`).
    Graph(i64),
    /// A CalDAV calendar (`cal_calendars.id`).
    CalDav(i64),
    /// A calendar another user shares with this one (a share id, `write` role).
    Shared(String),
    /// One of Rave's own calendars (`calendars.id`; the default when `None`).
    Rave(Option<i64>),
}

impl NewEventIn {
    /// The target the create form names, the first of these that is given:
    /// Google, Outlook, CalDAV, a shared calendar, else Rave's own.
    pub fn of(google: Option<GoogleTarget>, graph: Option<i64>, caldav: Option<i64>, shared: Option<String>, calendar: Option<i64>) -> Self {
        if let Some(g) = google {
            return NewEventIn::Google(g);
        }
        if let Some(c) = graph {
            return NewEventIn::Graph(c);
        }
        if let Some(c) = caldav {
            return NewEventIn::CalDav(c);
        }
        if let Some(s) = shared {
            return NewEventIn::Shared(s);
        }
        NewEventIn::Rave(calendar)
    }
}

/// A new event: the form's fields, the zone of its floating times (the
/// browser's) and whether its guests are left untold (`quiet`).
pub struct NewEvent {
    pub event: CreateEvent,
    pub time_zone: Option<String>,
    pub quiet: bool,
}

/// A change to an event: the changed fields, the zone of its floating
/// times, the own calendar it moves to (Rave's own calendars only), which
/// occurrences of a series, and whether its guests are left untold.
pub struct Change {
    pub event: UpdateEvent,
    pub time_zone: Option<String>,
    pub calendar_id: Option<i64>,
    pub scope: Scope,
    pub quiet: bool,
    /// Made by dragging: the guests' update is held back a minute for more
    /// changes (Rave's own calendars; elsewhere it goes as usual).
    pub defer: bool,
}

/// Create an event in `target`.
pub async fn create(services: &Services, session: &SessionState, target: NewEventIn, new: NewEvent) -> Result<Value, AppError> {
    let NewEvent { event: mut body, time_zone, quiet } = new;
    if body.title.trim().is_empty() {
        return Err(AppError::BadRequest("Title is required".to_string()));
    }
    if body.start_time.trim().is_empty() {
        return Err(AppError::BadRequest("Start time is required".to_string()));
    }
    if body.end_time.trim().is_empty() {
        return Err(AppError::BadRequest("End time is required".to_string()));
    }
    body.recurrence_rule = checked_rule(body.recurrence_rule.take())?.filter(|r| !r.is_empty());
    checked_guests(Some(&body.attendees))?;
    // Becomes the event's iCalendar UID (what its guests' invitations carry).
    if body.source_uid.as_deref().is_some_and(|u| !uid_ok(u)) {
        return Err(AppError::BadRequest("Invalid source_uid".to_string()));
    }
    match target {
        NewEventIn::Google(t) => google::create(services, session, &t, &body, time_zone, quiet).await,
        NewEventIn::Graph(calendar) => graph::create(services, session, calendar, &body, time_zone).await,
        NewEventIn::CalDav(calendar) => caldav::create(services, session, calendar, &body, time_zone, quiet).await,
        NewEventIn::Shared(share) => shared::create(services, session, &share, local(body, time_zone)?, quiet).await,
        NewEventIn::Rave(calendar) => rave::create(services, session, calendar, local(body, time_zone)?, quiet).await,
    }
}

/// A new event for a calendar Rave keeps: the form's times are floating, in
/// the browser's zone, kept with the event so its reminders fire at the
/// right instant; a repeat rule is made ready for storing.
fn local(mut body: CreateEvent, time_zone: Option<String>) -> Result<CreateEvent, AppError> {
    body.time_zone = db::calendar::valid_time_zone(time_zone.as_deref());
    db::calendar_series::prepare_new_rule(&mut body).map_err(AppError::BadRequest)?;
    Ok(body)
}

/// Change the event `id`.
pub async fn update(services: &Services, session: &SessionState, id: String, mut change: Change) -> Result<Value, AppError> {
    change.event.recurrence_rule = checked_rule(change.event.recurrence_rule.take())?;
    checked_guests(change.event.attendees.as_deref())?;
    match home(services, session, &id).await? {
        EventHome::Rave => rave::update(services, session, id, change).await,
        EventHome::Shared => shared::update(services, session, &id, change).await,
        EventHome::Graph => graph::update(services, session, &id, change).await,
        EventHome::CalDav { .. } => caldav::update(services, session, &id, change).await,
        EventHome::Google { account_id, event_id } => google::update(services, session, &id, account_id, &event_id, change).await,
    }
}

/// Delete the event `id` (`scope`: which occurrences of a series).
pub async fn delete(services: &Services, session: &SessionState, id: &str, scope: Scope, quiet: bool) -> Result<Value, AppError> {
    match home(services, session, id).await? {
        EventHome::Shared => shared::delete(services, session, id, scope, quiet).await,
        EventHome::Graph => graph::delete(session, id, scope).await,
        EventHome::CalDav { .. } => caldav::delete(services, session, id, scope, quiet).await,
        EventHome::Google { account_id, event_id } => google::delete(services, session, account_id, &event_id, scope, quiet).await,
        EventHome::Rave => rave::delete(services, session, id, scope, quiet).await,
    }
}

/// Answer the invitation `id` (`response`: accepted, tentative or declined)
/// in its calendar: Outlook, a CalDAV calendar (by mail to the organizer when
/// its server does not schedule; an agent's mail passes `gate` first) or
/// Google. Rave's own and shared calendars' events are not answered here.
pub async fn respond(services: &Services, session: &SessionState, gate: Option<&MailGate>, id: &str, response: &str) -> Result<Value, AppError> {
    match home(services, session, id).await? {
        EventHome::Graph => graph::respond(session, id, response).await,
        EventHome::CalDav { .. } => caldav::respond(services, session, gate, id, response).await,
        EventHome::Google { account_id, event_id } => google::respond(services, session, account_id, &event_id, response).await,
        EventHome::Rave | EventHome::Shared => Err(AppError::BadRequest("Only Google and CalDAV events can be answered here".to_string())),
    }
}

/// The user's events from `start` to `end` (the web's list and agents'):
/// Rave's own calendars and the other calendars kept here (Google,
/// subscriptions, CalDAV, Microsoft), a meeting in both only once. Not the
/// calendars other users share (`calendar::sharing`; never an agent's).
pub async fn list(
    db_pool_manager: &Arc<db::pool::DbPoolManager>,
    user_hash: &str,
    start: String,
    end: String,
) -> Result<Vec<db::calendar::CalendarEvent>, AppError> {
    let events = db::pool::with_user_db(db_pool_manager, user_hash, move |conn| {
        let mut events = db::calendar::list_events(conn, &start, &end)?;
        for e in &mut events {
            e.calendars = vec![format!("rave:{}", e.calendar_id.unwrap_or(1))];
        }
        // Other calendars' events (Google, subscriptions), minus meetings
        // already in Rave's own calendar; those name the other calendars
        // too, so hiding Rave's in the quick list leaves them shown.
        let own: std::collections::HashMap<String, usize> = events
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.source_uid.as_ref().map(|u| (format!("{u}|{}", e.start_time), i)))
            .collect();
        let remote = crate::calendar::store::events_in_range(conn, &start, &end).unwrap_or_default();
        let mut shown = Vec::with_capacity(remote.len());
        for g in remote {
            match g.source_uid.as_ref().and_then(|u| own.get(&format!("{u}|{}", g.start_time))) {
                Some(&at) => {
                    for c in g.calendars {
                        if !events[at].calendars.contains(&c) {
                            events[at].calendars.push(c);
                        }
                    }
                }
                None => shown.push(g),
            }
        }
        events.extend(shown);
        Ok(events)
    })
    .await
    .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?;

    // Fetch changes from Google in the background (at most once a minute).
    if let Some(g) = crate::calendar::google::global() {
        g.sync_soon(Arc::clone(db_pool_manager), user_hash);
    }

    Ok(events)
}

/// The event `id` of the user's calendars (the web's and agents'), with a
/// meeting's guests and, for a CalDAV meeting someone else organizes, the
/// user's answer. Never one of a calendar another user shares.
pub async fn get(db_pool_manager: &db::pool::DbPoolManager, session: &SessionState, id: &str) -> Result<db::calendar::CalendarEvent, AppError> {
    // A shared calendar's event is never reached here (agents use this).
    if id.starts_with("share:") {
        return Err(AppError::NotFound(format!("Event '{id}' not found")));
    }
    let event = db::pool::with_user_db(db_pool_manager, &session.user_hash, {
        let (id, login) = (id.to_string(), session.email.clone());
        move |conn| {
            if crate::calendar::store::is_remote_id(&id) {
                crate::calendar::store::get_event(conn, &id)
            } else {
                let mut event = db::calendar::get_event(conn, &id)?;
                // A meeting the user organizes: its guests and their answers.
                if let Some(e) = event.as_mut() {
                    let me = scheduling::incoming::own_addresses(conn, &login);
                    e.guests = own::guest_views(conn, e, &me)?;
                }
                Ok(event)
            }
        }
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    let Some(mut event) = event else { return Err(AppError::NotFound(format!("Event '{id}' not found"))) };
    // A CalDAV meeting someone else organizes: no editing, an answer instead.
    if event.source == "caldav" {
        let me = my_addresses(db_pool_manager, session).await;
        let eid = id.to_string();
        if let Ok(Some((guest, answer))) =
            db::pool::with_user_db(db_pool_manager, &session.user_hash, move |c| crate::calendar::caldav_accounts::edit::viewer_state(c, &eid, &me)).await
        {
            event.guest_copy = guest;
            event.my_response = answer;
        }
    }
    Ok(event)
}

/// The user's addresses (identities and login), to know their ATTENDEE line
/// and to organize meetings as.
pub async fn my_addresses(pool: &db::pool::DbPoolManager, session: &SessionState) -> Vec<String> {
    let mut out: Vec<String> = vec![session.email.clone()];
    let found: Result<_, String> = db::pool::with_user_db(pool, &session.user_hash, |c| {
        let mut all: Vec<String> = db::identities::list_identities(c)?.into_iter().map(|i| i.email).collect();
        // Connected accounts (mail, Microsoft) and Google accounts: their
        // addresses are the user's too.
        let mut st = c
            .prepare("SELECT username FROM fetch_accounts UNION SELECT email FROM google_accounts")
            .map_err(|e| e.to_string())?;
        let more = st.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        for a in more {
            let a = a.map_err(|e| e.to_string())?;
            if a.contains('@') {
                all.push(a);
            }
        }
        Ok(all)
    })
    .await;
    if let Ok(found) = found {
        out.extend(found);
    }
    out
}

async fn home(services: &Services, session: &SessionState, id: &str) -> Result<EventHome, AppError> {
    event_home(&services.db_pool_manager, &session.user_hash, id).await.map_err(AppError::InternalError)
}

// ---------------------------------------------------------------------------
// What the providers share
// ---------------------------------------------------------------------------

/// A repeat rule from the form, checked (`None` and `Some("")` pass).
fn checked_rule(rule: Option<String>) -> Result<Option<String>, AppError> {
    match rule {
        Some(r) if !r.trim().is_empty() => db::calendar_series::validate_rule(&r).map(Some).map_err(|e| {
            AppError::BadRequest(format!("Invalid repeat rule: {e}"))
                .with_code(crate::error::codes::CALENDAR_RECURRENCE_INVALID)
                .with_detail(e)
        }),
        other => Ok(other.map(|_| String::new())),
    }
}

/// Longest UID a new event may be given.
const MAX_UID_LEN: usize = 255;

/// A UID as an iCalendar line carries it: printable, one line, not too long.
fn uid_ok(uid: &str) -> bool {
    uid.len() <= MAX_UID_LEN && !uid.chars().any(char::is_control)
}

/// More guests than an event may have are refused before anything is saved.
fn checked_guests(attendees: Option<&str>) -> Result<(), AppError> {
    let n = attendees.map(scheduling::own::attendee_addresses).map_or(0, |a| a.len());
    if n > scheduling::MAX_GUESTS {
        return Err(AppError::BadRequest(format!("At most {} guests", scheduling::MAX_GUESTS))
            .with_code(crate::error::codes::CALENDAR_TOO_MANY_GUESTS));
    }
    Ok(())
}

fn attendee_list(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default().into_iter().filter(|a| a.contains('@')).collect()
}

/// The answer of a change with what became of its invitations
/// (`invitations`: see `calendar::scheduling::deliver::Outcome`).
fn invitations_json<T: Serialize>(value: &T, invitations: Option<Outcome>) -> Value {
    let mut v = serde_json::to_value(value).unwrap_or_default();
    if let (Some(o), Some(map)) = (invitations, v.as_object_mut()) {
        map.insert("invitations".into(), serde_json::to_value(o).unwrap_or_default());
    }
    v
}

/// "Deleted", with what became of the invitations.
fn deleted(invitations: Option<Outcome>) -> Value {
    invitations_json(&json!({ "status": "deleted" }), invitations)
}

/// A synced calendar's event as stored after a change, or only "saved" when
/// it is not (yet) here: a series whose instances come with the next sync.
async fn saved(pool: &db::pool::DbPoolManager, user_hash: &str, id: Option<String>) -> Result<Value, AppError> {
    let Some(id) = id else { return Ok(json!({ "status": "saved" })) };
    let event = db::pool::with_user_db(pool, user_hash, move |conn| super::store::get_event(conn, &id))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(match event {
        Some(e) => serde_json::to_value(e).unwrap_or_default(),
        None => json!({ "status": "saved" }),
    })
}

/// A synced calendar's event as it is now, which a change's fields go over.
async fn current(pool: &db::pool::DbPoolManager, user_hash: &str, id: &str) -> Result<db::calendar::CalendarEvent, AppError> {
    db::pool::with_user_db(pool, user_hash, {
        let id = id.to_string();
        move |conn| super::store::get_event(conn, &id)
    })
    .await
    .map_err(|e| AppError::InternalError(e.to_string()))?
    .ok_or_else(|| AppError::NotFound(format!("Event '{id}' not found")))
}

/// The zone of the form's floating times: the browser's, else the one last
/// remembered, else UTC.
async fn form_zone(pool: &db::pool::DbPoolManager, user_hash: &str, given: Option<&str>) -> chrono_tz::Tz {
    if let Some(z) = db::calendar::valid_time_zone(given).and_then(|z| z.parse().ok()) {
        let remember = given.map(str::to_string);
        let _ = db::pool::with_user_db(pool, user_hash, move |c| db::calendar::remember_time_zone(c, remember.as_deref())).await;
        return z;
    }
    db::pool::with_user_db(pool, user_hash, |c| Ok::<_, db::DbError>(db::calendar::saved_time_zone(c)))
        .await
        .ok()
        .flatten()
        .and_then(|z| z.parse().ok())
        .unwrap_or(chrono_tz::UTC)
}

/// A new event from the form as the Outlook and CalDAV writers take it.
fn edit_input(body: &CreateEvent, zone: chrono_tz::Tz) -> EditInput {
    EditInput {
        title: body.title.clone(),
        description: body.description.clone(),
        location: body.location.clone(),
        start: body.start_time.clone(),
        end: body.end_time.clone(),
        all_day: body.all_day,
        zone,
        meeting_url: body.meeting_url.clone(),
        attendees: attendee_list(&body.attendees),
        rule: body.recurrence_rule.clone(),
        reminder_minutes: body.reminder_minutes,
    }
}

/// A change's fields over the event as it is now, as the Outlook and
/// CalDAV writers take them (`meeting_url`: what the writer keeps of it).
fn changed_input(body: UpdateEvent, current: db::calendar::CalendarEvent, zone: chrono_tz::Tz, meeting_url: Option<String>) -> EditInput {
    EditInput {
        title: body.title.unwrap_or(current.title),
        description: body.description.unwrap_or(current.description),
        location: body.location.unwrap_or(current.location),
        start: body.start_time.unwrap_or(current.start_time),
        end: body.end_time.unwrap_or(current.end_time),
        all_day: body.all_day.unwrap_or(current.all_day),
        zone,
        meeting_url,
        attendees: attendee_list(&body.attendees.unwrap_or(current.attendees)),
        rule: body.recurrence_rule,
        reminder_minutes: body.reminder_minutes,
    }
}
