use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::calendar::events::{self, NewEventIn};
use crate::calendar::ics;
use crate::calendar::scheduling;
use crate::calendar::sharing;
use crate::db;
use crate::db::calendar::{CreateEvent, UpdateCalendarSettings, UpdateEvent};
use crate::db::calendars::CalendarsError;
use crate::error::AppError;
use rave_app::Services;
use crate::calendar::errors::{calendars_error, share_error};
use crate::calendar::{notify, prune_changes};

// ---------------------------------------------------------------------------
// Query / request types
// ---------------------------------------------------------------------------

/// Query parameters for `GET /api/calendar/events`.
#[derive(Deserialize)]
pub struct ListEventsParams {
    /// Start of the time range (ISO 8601).
    pub start: String,
    /// End of the time range (ISO 8601).
    pub end: String,
}

/// JSON body for `POST /api/calendar/meeting-templates`.
#[derive(Deserialize)]
pub struct CreateMeetingTemplateRequest {
    pub name: String,
    pub url_template: String,
    #[serde(default)]
    pub icon: String,
}

/// Query parameters for `POST /api/calendar/events/import-ics`.
#[derive(Deserialize, Default)]
pub struct ImportIcsParams {
    /// One of the user's own calendars; the default when not given.
    #[serde(default)]
    pub calendar: Option<i64>,
}

/// Response for ICS import.
#[derive(Serialize)]
pub struct ImportIcsResponse {
    pub created: usize,
    pub skipped: usize,
    pub events: Vec<db::calendar::CalendarEvent>,
}

// ---------------------------------------------------------------------------
// Event handlers
// ---------------------------------------------------------------------------

/// `GET /api/calendar/events?start=...&end=...`
///
/// List events within a time range.
pub async fn list_events(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Query(params): Query<ListEventsParams>,
) -> Result<Response, AppError> {
    let events = events::list(&db_pool_manager, &session.user_hash, params.start, params.end).await?;
    Ok(Json(serde_json::json!({ "events": events })).into_response())
}

/// `GET /api/calendar/events?start=...&end=...` in the web app: the user's
/// calendars ([`list_events`], which agents use) and the calendars other
/// users share with them (`calendar::sharing`; never an agent's).
pub async fn list_events_web(
    Extension(session): Extension<SessionState>,
    services: Services,
    Query(params): Query<ListEventsParams>,
) -> Result<Response, AppError> {
    let shared = sharing::list_events(&sharing::Env::of(&services), &session.user_hash, &params.start, &params.end).await;
    let own = list_events(Extension(session), Extension(services.db_pool_manager.clone()), Query(params)).await?;
    let shared = match shared {
        Ok(s) if !s.is_empty() => s,
        Ok(_) => return Ok(own),
        Err(e) => {
            tracing::warn!(error = ?e, "Calendars shared with the user could not be listed");
            return Ok(own);
        }
    };
    let bytes = axum::body::to_bytes(own.into_body(), usize::MAX).await.map_err(|e| AppError::InternalError(e.to_string()))?;
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| AppError::InternalError(e.to_string()))?;
    if let Some(list) = v["events"].as_array_mut() {
        list.extend(shared.into_iter().filter_map(|e| serde_json::to_value(e).ok()));
    }
    Ok(Json(v).into_response())
}

/// `GET /api/calendar/events/{id}` in the web app: also an event of a
/// calendar shared with the user (`share:<share>:<event>`).
pub async fn get_event_web(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    if id.starts_with("share:") {
        let e = sharing::get_event(&sharing::Env::of(&services), &session.user_hash, &id).await.map_err(share_error)?;
        return Ok(Json(e).into_response());
    }
    get_event(Extension(session), Extension(services.db_pool_manager.clone()), Path(id)).await
}

/// `GET /api/calendar/events/{id}`
///
/// Get a single event by ID.
pub async fn get_event(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    Ok(Json(events::get(&db_pool_manager, &session, &id).await?).into_response())
}

pub use crate::calendar::events::GoogleTarget;

/// `POST /api/calendar/events`
///
/// Create a new calendar event.
#[derive(serde::Deserialize)]
pub struct CreateEventBody {
    #[serde(flatten)]
    pub event: CreateEvent,
    /// Create the event in this Google calendar instead.
    #[serde(default)]
    pub google: Option<GoogleTarget>,
    /// Or in this CalDAV calendar (`cal_calendars.id`).
    #[serde(default)]
    pub caldav: Option<i64>,
    /// Or in this Outlook / Microsoft 365 calendar (`cal_calendars.id`).
    #[serde(default)]
    pub graph: Option<i64>,
    /// Or in this one of Rave's own calendars (`calendars.id`); the default
    /// when none of these is given.
    #[serde(default)]
    pub calendar: Option<i64>,
    /// Or in this calendar another user shares with this one (a share id,
    /// `write` role; `calendar::sharing`). Never for agents.
    #[serde(default)]
    pub shared: Option<String>,
    /// IANA zone of the event's local times (the browser's), for Google.
    #[serde(default)]
    pub time_zone: Option<String>,
    /// Google: the guests are not told (an agent without `mail.send`).
    /// Outlook and CalDAV servers decide themselves; agents check first.
    #[serde(default)]
    pub quiet: bool,
}

/// Which occurrences of a recurring event a change or deletion applies to
/// (`?scope=this|following|all`; this when not given).
#[derive(Deserialize, Default)]
pub struct ScopeQuery {
    #[serde(default)]
    pub scope: db::calendar_series::Scope,
    /// The guests are not told this time: Rave queues no update or
    /// cancellation for its own calendars, shared ones and CalDAV calendars
    /// it schedules for; Google is asked not to mail them (`sendUpdates=none`).
    /// Outlook and CalDAV servers that schedule themselves decide on their own.
    #[serde(default)]
    pub quiet: bool,
    /// The change was made by dragging the event in the calendar: its
    /// guests' update is held back a minute for more changes and sent once
    /// (Rave's own calendars, `calendar::scheduling::deferred`). Ignored by
    /// a deletion.
    #[serde(default)]
    pub defer: bool,
}

pub async fn create_event(
    Extension(session): Extension<SessionState>,
    services: Services,
    Json(CreateEventBody { event, google, caldav, graph, calendar, shared, time_zone, quiet }): Json<CreateEventBody>,
) -> Result<Response, AppError> {
    let target = NewEventIn::of(google, graph, caldav, shared, calendar);
    let created = events::create(&services, &session, target, events::NewEvent { event, time_zone, quiet }).await?;
    services.db_pool_manager.stats().bump(&session.user_hash, crate::db::internal_stats::Key::CalendarCreated);
    Ok((axum::http::StatusCode::CREATED, Json(created)).into_response())
}

/// `PUT /api/calendar/events/{id}`
///
/// Update an existing calendar event.
#[derive(serde::Deserialize)]
pub struct UpdateEventBody {
    #[serde(flatten)]
    pub event: UpdateEvent,
    #[serde(default)]
    pub time_zone: Option<String>,
    /// An event of Rave's own calendars moves to this one of them (a series
    /// whole, whatever `scope` says). Ignored for other calendars' events.
    #[serde(default)]
    pub calendar_id: Option<i64>,
}

pub async fn update_event(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path(id): Path<String>,
    Query(ScopeQuery { scope, quiet, defer }): Query<ScopeQuery>,
    Json(UpdateEventBody { event, time_zone, calendar_id }): Json<UpdateEventBody>,
) -> Result<Response, AppError> {
    let change = events::Change { event, time_zone, calendar_id, scope, quiet, defer };
    Ok(Json(events::update(&services, &session, id, change).await?).into_response())
}

/// `DELETE /api/calendar/events/{id}`
///
/// Delete a calendar event.
pub async fn delete_event(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path(id): Path<String>,
    Query(ScopeQuery { scope, quiet, .. }): Query<ScopeQuery>,
) -> Result<Response, AppError> {
    Ok(Json(events::delete(&services, &session, &id, scope, quiet).await?).into_response())
}

/// `POST /api/calendar/events/import-ics?calendar=<id>`
///
/// Import events from ICS text into one of the user's calendars (the
/// default when not given). Deduplicates by source_uid.
pub async fn import_ics(
    Extension(session): Extension<SessionState>,
    services: Services,
    Query(ImportIcsParams { calendar }): Query<ImportIcsParams>,
    body: String,
) -> Result<Response, AppError> {
    let db_pool_manager = services.db_pool_manager.clone();
    if body.trim().is_empty() {
        return Err(AppError::BadRequest("Empty ICS body".to_string()));
    }

    let parsed = ics::parse_ics(&body)
        .map_err(|e| AppError::BadRequest(format!("Failed to parse ICS: {e}")))?;
    // Series with extra or removed dates or changed occurrences go in as a
    // CalDAV app's object (`parse_ics` gives their masters alone).
    let series = crate::caldav_server::ical_map::imported_series(&body);
    let login = session.email.clone();

    let found = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let calendar = match db::calendars::resolve(conn, calendar) {
            Ok(c) => c,
            Err(e) => return Ok(Err(e)),
        };
        let mut created_events = Vec::new();
        let mut skipped = 0usize;

        for event_data in parsed {
            // Deduplicate by source_uid, and by UID in the calendar: a
            // calendar app may have put the event there already (one object
            // per UID in a CalDAV calendar).
            if let Some(ref uid) = event_data.source_uid
                && (matches!(db::calendar::find_event_by_source_uid(conn, uid), Ok(Some(_)))
                    || matches!(crate::caldav_server::store::name_of_uid(conn, calendar, uid), Ok(Some(_))))
            {
                skipped += 1;
                continue;
            }

            if let Some(uid) = event_data.source_uid.as_deref()
                && let Some((raw, projected)) = series.get(uid)
            {
                match import_series(conn, calendar, uid, raw, projected, &login) {
                    Ok(Imported::Created(event)) => {
                        created_events.push(*event);
                        continue;
                    }
                    // Over the calendar's budget for such objects: imported as before.
                    Ok(Imported::OverBudget) => {}
                    Err(e) => {
                        tracing::warn!("Failed to import a repeating event: {e}");
                        skipped += 1;
                        continue;
                    }
                }
            }
            match db::calendar::create_event_in(conn, &event_data, Some(calendar)) {
                Ok(event) => created_events.push(event),
                Err(e) => {
                    tracing::warn!("Failed to create imported event: {e}");
                    skipped += 1;
                }
            }
        }
        prune_changes(conn);

        Ok(Ok((created_events, skipped, calendar)))
    })
    .await
    .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?
    .map_err(calendars_error)?;
    let (created_events, skipped, calendar) = found;
    if !created_events.is_empty() {
        notify(&services, &session.user_hash, Some(calendar), None).await;
    }

    Ok(Json(ImportIcsResponse {
        created: created_events.len(),
        skipped,
        events: created_events,
    })
    .into_response())
}

enum Imported {
    Created(Box<db::calendar::CalendarEvent>),
    /// The calendar's objects would go over their budget
    /// ([`crate::caldav_server::store::MAX_CALENDAR_BYTES`]).
    OverBudget,
}

/// One series of an imported file stored as a CalDAV app's object would be
/// (`caldav_server::store::put`), so its RDATEs, EXDATEs and changed
/// occurrences are kept, marked as imported (`source_uid`, so importing the
/// file again skips it).
fn import_series(
    conn: &rusqlite::Connection,
    calendar: i64,
    uid: &str,
    raw: &str,
    projected: &crate::caldav_server::ical_map::Projected,
    login: &str,
) -> Result<Imported, crate::db::DbError> {
    use crate::caldav_server::store;
    if store::stored_bytes(conn, calendar)? + raw.len() as i64 > store::MAX_CALENDAR_BYTES {
        return Ok(Imported::OverBudget);
    }
    crate::db::write_atomic(conn, |tx| {
        let id = store::put(tx, calendar, None, &format!("{uid}.ics"), projected, raw, login)?;
        tx.execute("UPDATE calendar_events SET source = 'ics', source_uid = ?2 WHERE id = ?1", rusqlite::params![id, uid])?;
        let e = db::calendar::get_row(tx, &id)?.ok_or_else(|| crate::db::DbError::no_row("Imported event not found"))?;
        Ok(Imported::Created(Box::new(e)))
    })
}

// ---------------------------------------------------------------------------
// Rave's own calendars
// ---------------------------------------------------------------------------

/// `GET /api/calendar/calendars`: the user's own calendars (the default
/// first, each with how many members it is shared with) and the calendars
/// other users share with them (`calendar::sharing`; *Unavailable* while
/// their owner is disabled).
pub async fn list_calendars(
    Extension(session): Extension<SessionState>,
    services: Services,
) -> Result<Response, AppError> {
    let own = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, |conn| Ok(db::calendars::list(conn)))
        .await
        .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?
        .map_err(calendars_error)?;
    let env = sharing::Env::of(&services);
    let counts = sharing::member_counts(&env, &session.user_hash).await.map_err(share_error)?;
    let own: Vec<serde_json::Value> = own
        .into_iter()
        .map(|c| {
            let mut v = serde_json::to_value(&c).unwrap_or_default();
            v["members"] = serde_json::json!(counts.get(&c.uid).copied().unwrap_or(0));
            v
        })
        .collect();
    let shared = sharing::shared_with_me(&env, &session.user_hash).await.map_err(share_error)?;
    Ok(Json(serde_json::json!({ "own": own, "shared_with_me": shared })).into_response())
}

/// Query of `GET /api/calendar/scheduling`.
#[derive(Deserialize, Default)]
pub struct SchedulingQuery {
    /// One of Rave's own calendars (the default when neither is given).
    #[serde(default)]
    pub calendar: Option<i64>,
    /// A CalDAV calendar (`cal_calendars.id`).
    #[serde(default)]
    pub caldav: Option<i64>,
    /// A meeting in a calendar shared with the user (`?shared=true`).
    #[serde(default)]
    pub shared: bool,
}

/// `GET /api/calendar/scheduling?calendar=<id>` or `?caldav=<id>`: who mails
/// the invitations of a calendar's meetings, for the event form's "Rave will
/// email invitations to 3 guests from …". `by`: `rave` (from `from`),
/// `server` (the CalDAV server sends them itself), `unknown` (the server could
/// not be asked: Rave sends nothing); `demo`: nothing is ever sent.
pub async fn scheduling_info(
    Extension(session): Extension<SessionState>,
    services: rave_app::Services,
    Query(q): Query<SchedulingQuery>,
) -> Result<Response, AppError> {
    let s = scheduling::settings();
    let limits = serde_json::json!({ "per_hour": s.per_hour, "per_day": s.per_day, "guests": scheduling::MAX_GUESTS });
    let demo = services.config.demo.mode;
    let login = session.email.clone();
    let pool = services.db_pool_manager.clone();
    // A meeting the user makes in a calendar shared with them: from their own account.
    if q.shared {
        let from = db::pool::with_user_db(&pool, &session.user_hash, move |c| Ok(scheduling::deliver::sender_for_address(c, &login, &login).ok()))
            .await
            .map_err(AppError::InternalError)?;
        return Ok(Json(serde_json::json!({ "by": "rave", "from": from, "demo": demo, "limits": limits })).into_response());
    }
    if let Some(cal) = q.caldav {
        let by = match crate::calendar::caldav_accounts::global() {
            Some(svc) => match svc.schedules(&session.user_hash, cal).await {
                Ok(true) => "server",
                Ok(false) => "rave",
                Err(_) => "unknown",
            },
            None => "unknown",
        };
        // Rave writes the login's address as the organizer of new CalDAV meetings.
        let from = if by == "rave" {
            db::pool::with_user_db(&pool, &session.user_hash, move |c| Ok(scheduling::deliver::sender_for_address(c, &login, &login).ok()))
                .await
                .map_err(AppError::InternalError)?
        } else {
            None
        };
        return Ok(Json(serde_json::json!({ "by": by, "from": from, "demo": demo, "limits": limits })).into_response());
    }
    let from = db::pool::with_user_db(&pool, &session.user_hash, move |c| {
        let id = match db::calendars::resolve(c, q.calendar) {
            Ok(id) => id,
            Err(e) => return Ok(Err(e)),
        };
        Ok(Ok(scheduling::organizer_for(c, id, &login).ok()))
    })
    .await
    .map_err(AppError::InternalError)?
    .map_err(calendars_error)?;
    Ok(Json(serde_json::json!({ "by": "rave", "from": from, "demo": demo, "limits": limits })).into_response())
}

/// `POST /api/calendar/scheduling/held`: invitations a phone's meetings left
/// waiting for a sign-in (`scheduling::held`) go out now (the user is signed
/// in), and the calendar's notice says what happened: `waiting` (still held,
/// over a limit), `sent` and `expired` within the last hour (recipients),
/// `at` the latest of those (the app tells each once).
pub async fn release_held_invitations(Extension(session): Extension<SessionState>, services: Services) -> Result<Response, AppError> {
    scheduling::held::settle(&services, &session.user_hash, Some(&session)).await;
    let now = chrono::Utc::now().timestamp();
    let notice = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| scheduling::held::notice(c, now))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(Json(notice).into_response())
}

/// JSON body for `POST /api/calendar/calendars`.
#[derive(Deserialize)]
pub struct NewCalendar {
    pub name: String,
    #[serde(default = "default_calendar_color")]
    pub color: String,
}

fn default_calendar_color() -> String {
    "blue".to_string()
}

/// `POST /api/calendar/calendars`: a new calendar.
pub async fn create_calendar(
    Extension(session): Extension<SessionState>,
    services: Services,
    Json(body): Json<NewCalendar>,
) -> Result<Response, AppError> {
    let created = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| {
        prune_changes(conn);
        Ok(db::calendars::create(conn, &body.name, &body.color))
    })
    .await
    .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?
    .map_err(calendars_error)?;
    notify(&services, &session.user_hash, Some(created.id), None).await;
    Ok((axum::http::StatusCode::CREATED, Json(created)).into_response())
}

/// `PUT /api/calendar/calendars/{id}`: name, colour, default, position.
pub async fn update_calendar(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path(id): Path<i64>,
    Json(body): Json<db::calendars::CalendarChange>,
) -> Result<Response, AppError> {
    let updated = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| Ok(db::calendars::update(conn, id, &body)))
        .await
        .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?
        .map_err(calendars_error)?;
    notify(&services, &session.user_hash, Some(updated.id), None).await;
    Ok(Json(updated).into_response())
}

/// `DELETE /api/calendar/calendars/{id}`: a calendar that is not the
/// default, with its events (the app asks first, naming how many and its
/// members). Its members go first (their access ends), then the events.
pub async fn delete_calendar(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let check = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| Ok(db::calendars::get(conn, id)))
        .await
        .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?
        .map_err(calendars_error)?;
    match check {
        None => return Err(calendars_error(CalendarsError::NotFound)),
        Some(c) if c.is_default => return Err(calendars_error(CalendarsError::IsDefault)),
        Some(_) => {}
    }
    let env = sharing::Env::of(&services);
    sharing::calendar_deleted(&env, &services.event_bus, &session.user_hash, &session.email, id).await.map_err(share_error)?;
    let events = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| Ok(db::calendars::delete(conn, id)))
        .await
        .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?
        .map_err(calendars_error)?;
    sharing::changed(&env, &services.event_bus, &session.user_hash, &[], &[id]).await;
    Ok(Json(serde_json::json!({ "status": "deleted", "events": events })).into_response())
}

// ---------------------------------------------------------------------------
// Sharing own calendars (#170, `calendar::sharing`)
// ---------------------------------------------------------------------------

/// `GET /api/calendar/calendars/{id}/members`: who the owner shares a calendar with.
pub async fn calendar_members(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    let members = sharing::members(&sharing::Env::of(&services), &session.user_hash, id).await.map_err(share_error)?;
    Ok(Json(serde_json::json!({ "members": members })).into_response())
}

/// JSON body for `POST /api/calendar/calendars/{id}/members`.
#[derive(Deserialize)]
pub struct NewMember {
    pub login: String,
    #[serde(default = "default_role")]
    pub role: String,
}

fn default_role() -> String {
    "read".to_string()
}

/// JSON body for `PUT /api/calendar/calendars/{id}/members/{share}`.
#[derive(Deserialize)]
pub struct MemberRole {
    pub role: String,
}

fn role(s: &str) -> Result<sharing::Role, AppError> {
    sharing::Role::parse(s).filter(|r| r.offered()).ok_or_else(|| AppError::BadRequest("Not a role that can be given".to_string()))
}

/// `POST /api/calendar/calendars/{id}/members`: share a calendar with a
/// user of this server (`read` or `write`).
pub async fn add_calendar_member(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path(id): Path<i64>,
    Json(body): Json<NewMember>,
) -> Result<Response, AppError> {
    let role = role(&body.role)?;
    let m = sharing::add_member(&sharing::Env::of(&services), &services.event_bus, &session.user_hash, &session.email, id, &body.login, role)
        .await
        .map_err(share_error)?;
    Ok((axum::http::StatusCode::CREATED, Json(m)).into_response())
}

/// `PUT /api/calendar/calendars/{id}/members/{share}`: another role.
pub async fn update_calendar_member(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path((id, share)): Path<(i64, String)>,
    Json(body): Json<MemberRole>,
) -> Result<Response, AppError> {
    let role = role(&body.role)?;
    let m = sharing::set_member_role(&sharing::Env::of(&services), &services.event_bus, &session.user_hash, &session.email, id, &share, role)
        .await
        .map_err(share_error)?;
    Ok(Json(m).into_response())
}

/// `DELETE /api/calendar/calendars/{id}/members/{share}`: the owner removes a member (at once).
pub async fn remove_calendar_member(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path((id, share)): Path<(i64, String)>,
) -> Result<Response, AppError> {
    sharing::remove_member_of(&sharing::Env::of(&services), &services.event_bus, &session.user_hash, &session.email, id, &share)
        .await
        .map_err(share_error)?;
    Ok(Json(serde_json::json!({ "status": "removed" })).into_response())
}

/// `DELETE /api/calendar/calendars/{id}/members`: the owner stops sharing
/// the calendar with everyone (each logged as removed) → `{removed: n}`.
pub async fn remove_all_calendar_members(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    let n = sharing::remove_all_members(&sharing::Env::of(&services), &services.event_bus, &session.user_hash, &session.email, id).await.map_err(share_error)?;
    Ok(Json(serde_json::json!({ "removed": n })).into_response())
}

/// `GET /api/calendar/calendars/{id}/log`: the calendar's membership log (the owner's).
pub async fn calendar_share_log(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    let log = sharing::calendar_log(&sharing::Env::of(&services), &session.user_hash, id).await.map_err(share_error)?;
    Ok(Json(serde_json::json!({ "log": log })).into_response())
}

/// `PUT /api/calendar/shared/{share}`: the member's own colour and reminders
/// for a calendar shared with them.
pub async fn update_shared_calendar(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path(share): Path<String>,
    Json(body): Json<sharing::ViewChange>,
) -> Result<Response, AppError> {
    let s = sharing::set_member_view(&sharing::Env::of(&services), &session.user_hash, &share, body).await.map_err(share_error)?;
    services
        .event_bus
        .publish(&session.user_hash, rave_core::events::MailEvent::CalendarChanged { calendars: vec![sharing::quick_key(&s.share.id)], removed: Vec::new() })
        .await;
    Ok(Json(serde_json::json!({ "share": s.share.id, "color": s.color(), "member_color": s.share.member_color, "reminder": s.share.member_reminder }))
        .into_response())
}

/// `DELETE /api/calendar/shared/{share}`: the member leaves a calendar shared with them.
pub async fn leave_shared_calendar(Extension(session): Extension<SessionState>, services: Services, Path(share): Path<String>) -> Result<Response, AppError> {
    sharing::leave_calendar(&sharing::Env::of(&services), &services.event_bus, &session.user_hash, &share).await.map_err(share_error)?;
    Ok(Json(serde_json::json!({ "status": "left" })).into_response())
}

// ---------------------------------------------------------------------------
// Settings handlers
// ---------------------------------------------------------------------------

/// `GET /api/calendar/settings`
///
/// Get calendar settings.
pub async fn get_calendar_settings(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let settings = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        db::calendar::get_calendar_settings(conn)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(settings).into_response())
}

/// `PUT /api/calendar/settings`
///
/// Update calendar settings.
pub async fn update_calendar_settings(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<UpdateCalendarSettings>,
) -> Result<Response, AppError> {
    let settings = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        db::calendar::update_calendar_settings(conn, &body)
    })
    .await
    .map_err(|e| match e {
        db::DbError::Invalid(m) => AppError::BadRequest(m.into_owned()).with_code(crate::error::codes::INVALID_SETTING).with_detail("week_starts_on"),
        e => AppError::InternalError(format!("Database error: {e}")),
    })?;

    Ok(Json(settings).into_response())
}

// ---------------------------------------------------------------------------
// Meeting template handlers
// ---------------------------------------------------------------------------

/// `GET /api/calendar/meeting-templates`
///
/// List all meeting templates.
pub async fn list_meeting_templates(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let templates = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        db::calendar::list_meeting_templates(conn)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(serde_json::json!({ "templates": templates })).into_response())
}

/// `POST /api/calendar/meeting-templates`
///
/// Create a new meeting template.
pub async fn create_meeting_template(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<CreateMeetingTemplateRequest>,
) -> Result<Response, AppError> {
    if body.name.trim().is_empty() {
        return Err(AppError::BadRequest("Name is required".to_string()));
    }
    if body.url_template.trim().is_empty() {
        return Err(AppError::BadRequest(
            "URL template is required".to_string(),
        ));
    }

    let template = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        db::calendar::create_meeting_template(conn, &body.name, &body.url_template, &body.icon)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok((axum::http::StatusCode::CREATED, Json(template)).into_response())
}

/// `DELETE /api/calendar/meeting-templates/{id}`
///
/// Delete a meeting template.
pub async fn delete_meeting_template(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let deleted = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        db::calendar::delete_meeting_template(conn, id)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    if deleted {
        Ok(Json(serde_json::json!({ "status": "deleted" })).into_response())
    } else {
        Err(AppError::NotFound(format!(
            "Meeting template '{id}' not found"
        )))
    }
}

/// `GET /api/calendar/events/{id}/details` — for a Google event: conference
/// (phone numbers, PIN), guests with their answers, attachments, the link to
/// it in Google Calendar, and the mail that carried its invitation.
pub async fn event_details(
    Extension(session): Extension<SessionState>,
    services: rave_app::Services,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let pool = services.db_pool_manager.clone();
    let details = db::pool::with_user_db(&pool, &session.user_hash, {
        let id = id.clone();
        move |conn| crate::calendar::google::event_details(conn, &id)
    })
    .await
    .map_err(|e| AppError::InternalError(e.to_string()))?
    .ok_or_else(|| AppError::NotFound(format!("Event '{id}' not found")))?;

    let invitation = match details.ical_uid.clone() {
        Some(ical) => find_invitation(&services, &session, &ical, &details.summary).await,
        None => None,
    };
    let mut json = serde_json::to_value(&details).map_err(|e| AppError::InternalError(e.to_string()))?;
    json["invitation"] = match invitation {
        Some((folder, uid)) => serde_json::json!({ "folder": folder, "uid": uid }),
        None => serde_json::Value::Null,
    };
    Ok(Json(json).into_response())
}

/// The mail with this invitation: known from caching, or else looked for among
/// recent mail with the event's title in the subject (fetching at most a few).
async fn find_invitation(
    services: &rave_app::Services,
    session: &SessionState,
    ical: &str,
    summary: &str,
) -> Option<(String, u32)> {
    let pool = services.db_pool_manager.clone();
    let known = {
        let ical = ical.to_string();
        db::pool::with_user_db(&pool, &session.user_hash, move |conn| crate::calendar::invite::find_invite_message(conn, &ical))
            .await
            .ok()
            .flatten()
    };
    if known.is_some() || summary.trim().is_empty() {
        return known;
    }
    let candidates: Vec<(String, u32)> = {
        let pattern = format!("%{}%", summary.replace(['%', '_'], ""));
        db::pool::with_user_db(&pool, &session.user_hash, move |conn| {
            conn.prepare(&format!(
                "SELECT folder, uid FROM messages
                 WHERE subject LIKE ?1 AND has_attachments = 1 AND {}
                 ORDER BY date_epoch DESC LIMIT 5",
                crate::db::folder_kind::sql_not_excluded(conn, "folder")
            ))
            .and_then(|mut st| st.query_map([pattern], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_default()
    };
    let creds = session.imap_creds();
    for (folder, uid) in candidates {
        let Ok(body) = services.imap_client.fetch_body(&creds, &folder, uid).await else { continue };
        let Some(found) = crate::calendar::invite::invite_uid(&body) else { continue };
        let (f, u, fu) = (folder.clone(), uid, found.clone());
        let _ = db::pool::with_user_db(&pool, &session.user_hash, move |conn| {
            crate::calendar::invite::record_invite_message(conn, &f, u, &fu)
        })
        .await;
        if found == ical {
            return Some((folder, uid));
        }
    }
    None
}

#[derive(serde::Deserialize)]
pub struct RespondBody {
    /// accepted, tentative or declined
    pub response: String,
}

/// `POST /api/calendar/events/{id}/respond` — answer an invitation: a Google
/// event's, or one in a CalDAV calendar (the user's PARTSTAT in their copy;
/// a server that does not schedule gets the REPLY to the organizer by mail).
pub async fn respond(
    Extension(session): Extension<SessionState>,
    services: rave_app::Services,
    gate: Option<Extension<crate::calendar::events::MailGate>>,
    Path(id): Path<String>,
    Json(body): Json<RespondBody>,
) -> Result<Response, AppError> {
    let gate = gate.as_ref().map(|Extension(g)| g);
    Ok(Json(events::respond(&services, &session, gate, &id, &body.response).await?).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, put, delete};

    Routes::new()
        .route(
            "/calendar/events",
            get(list_events_web).post(create_event),
        )
        .demo_capped(Method::POST, Demo::Write, "calendar_events", 150)
        .route(
            "/calendar/events/import-ics",
            post(import_ics),
        )
        .route(
            "/calendar/events/{id}",
            get(get_event_web)
                .put(update_event)
                .delete(delete_event),
        )
        .demo(Method::PUT, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route("/calendar/calendars", get(list_calendars).post(create_calendar))
        .demo_capped(Method::POST, Demo::Write, "calendars", 5)
        .route("/calendar/calendars/{id}", put(update_calendar).delete(delete_calendar))
        .demo(Method::PUT, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route("/calendar/scheduling", get(scheduling_info))
        // Sends mail: never in the demo (nothing is ever held there).
        .route("/calendar/scheduling/held", post(release_held_invitations))
        // Sharing with other users: never in the demo (one visitor's calendar
        // in another's list).
        .route("/calendar/calendars/{id}/members", get(calendar_members).post(add_calendar_member).delete(remove_all_calendar_members))
        .demo_hidden()
        .route("/calendar/calendars/{id}/members/{share}", put(update_calendar_member).delete(remove_calendar_member))
        .route("/calendar/calendars/{id}/log", get(calendar_share_log))
        .demo_hidden()
        .route("/calendar/shared/{share}", put(update_shared_calendar).delete(leave_shared_calendar))
        .route("/calendar/events/{id}/details", get(event_details))
        .route("/calendar/events/{id}/respond", post(respond))
        .demo(Method::POST, Demo::Send)
        .route(
            "/calendar/settings",
            get(get_calendar_settings)
                .put(update_calendar_settings),
        )
        .demo(Method::PUT, Demo::Write)
        .route(
            "/calendar/meeting-templates",
            get(list_meeting_templates)
                .post(create_meeting_template),
        )
        .demo_capped(Method::POST, Demo::Write, "meeting_templates", 20)
        .route(
            "/calendar/meeting-templates/{id}",
            delete(delete_meeting_template),
        )
        .demo(Method::DELETE, Demo::Write)
        .authed()
}
