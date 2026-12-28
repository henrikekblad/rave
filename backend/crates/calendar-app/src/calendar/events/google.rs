//! Events of a connected Google account's calendars: written through the
//! Google Calendar API, which mails the guests itself (unless `quiet`).

use std::sync::Arc;

use serde_json::{Value, json};

use super::{Change, GoogleTarget, attendee_list, current, saved};
use crate::auth::session::SessionState;
use crate::calendar::google::{EventInput, GoogleCalendar, NOT_ORGANIZER};
use crate::db::calendar::CreateEvent;
use crate::db::calendar_series::Scope;
use crate::error::AppError;
use rave_app::Services;

/// Google calendars (when the server has Google sign-in set up).
fn service() -> Result<&'static Arc<GoogleCalendar>, AppError> {
    crate::calendar::google::global().ok_or_else(|| AppError::ServiceUnavailable("Google calendars are not set up".to_string()))
}

/// A Google refusal as an API error: 403 with its own code when only the
/// organizer may change the event.
fn refusal(e: String) -> AppError {
    if e == NOT_ORGANIZER {
        return AppError::Status {
            status: axum::http::StatusCode::FORBIDDEN,
            code: crate::error::codes::CALENDAR_NOT_ORGANIZER,
            message: e,
        };
    }
    AppError::BadRequest(e)
}

pub(super) async fn create(services: &Services, session: &SessionState, target: &GoogleTarget, body: &CreateEvent, time_zone: Option<String>, quiet: bool) -> Result<Value, AppError> {
    let g = service()?;
    let input = EventInput {
        title: body.title.clone(),
        description: body.description.clone(),
        location: body.location.clone(),
        start_time: body.start_time.clone(),
        end_time: body.end_time.clone(),
        all_day: body.all_day,
        attendees: attendee_list(&body.attendees),
        time_zone,
        recurrence: body.recurrence_rule.clone(),
        quiet,
    };
    let pool = &services.db_pool_manager;
    let id = g.create_event(pool, &session.user_hash, target.account_id, &target.calendar_id, &input).await.map_err(|e| {
        tracing::warn!(error = %e, "Creating Google event failed");
        refusal(e)
    })?;
    saved(pool, &session.user_hash, id).await
}

pub(super) async fn update(services: &Services, session: &SessionState, id: &str, account_id: i64, event_id: &str, change: Change) -> Result<Value, AppError> {
    let Change { event: body, time_zone, scope, quiet, .. } = change;
    let pool = &services.db_pool_manager;
    // Refused before anything is read where the calendar cannot be written.
    let g = service()?;
    let current = current(pool, &session.user_hash, id).await?;
    let input = EventInput {
        title: body.title.unwrap_or(current.title),
        description: body.description.unwrap_or(current.description),
        location: body.location.unwrap_or(current.location),
        start_time: body.start_time.unwrap_or(current.start_time),
        end_time: body.end_time.unwrap_or(current.end_time),
        all_day: body.all_day.unwrap_or(current.all_day),
        attendees: attendee_list(&body.attendees.unwrap_or(current.attendees)),
        time_zone,
        recurrence: body.recurrence_rule,
        quiet,
    };
    let new_id = g.update_event(pool, &session.user_hash, account_id, event_id, &input, scope).await.map_err(|e| {
        tracing::warn!(error = %e, "Updating Google event failed");
        refusal(e)
    })?;
    saved(pool, &session.user_hash, new_id).await
}

pub(super) async fn delete(services: &Services, session: &SessionState, account_id: i64, event_id: &str, scope: Scope, quiet: bool) -> Result<Value, AppError> {
    service()?
        .delete_event(&services.db_pool_manager, &session.user_hash, account_id, event_id, scope, quiet)
        .await
        .map_err(refusal)?;
    Ok(super::deleted(None))
}

pub(super) async fn respond(services: &Services, session: &SessionState, account_id: i64, event_id: &str, response: &str) -> Result<Value, AppError> {
    service()?
        .respond(&services.db_pool_manager, &session.user_hash, account_id, event_id, response)
        .await
        .map_err(AppError::BadRequest)?;
    Ok(json!({ "status": "ok", "response": response, "via": "google" }))
}
