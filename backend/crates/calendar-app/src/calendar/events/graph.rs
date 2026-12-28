//! Events of an Outlook / Microsoft 365 calendar: written through Microsoft
//! Graph, which mails the guests itself.

use std::sync::Arc;

use serde_json::{Value, json};

use super::{Change, changed_input, current, edit_input, form_zone, saved};
use crate::auth::session::SessionState;
use crate::calendar::graph_accounts::GraphAccounts;
use crate::db::calendar::CreateEvent;
use crate::db::calendar_series::Scope;
use crate::error::AppError;
use rave_app::Services;
use crate::calendar::errors::{caldav_refusal, read_only};

/// Microsoft calendars (not in demo mode, nor without Microsoft sign-in).
fn service() -> Result<&'static Arc<GraphAccounts>, AppError> {
    crate::calendar::graph_accounts::global().ok_or_else(read_only)
}

pub(super) async fn create(services: &Services, session: &SessionState, calendar: i64, body: &CreateEvent, time_zone: Option<String>) -> Result<Value, AppError> {
    let pool = &services.db_pool_manager;
    let zone = form_zone(pool, &session.user_hash, time_zone.as_deref()).await;
    let input = edit_input(body, zone);
    let id = service()?.create_event(&session.user_hash, calendar, &input).await.map_err(caldav_refusal)?;
    saved(pool, &session.user_hash, id).await
}

pub(super) async fn update(services: &Services, session: &SessionState, id: &str, change: Change) -> Result<Value, AppError> {
    let Change { event: body, time_zone, scope, .. } = change;
    let pool = &services.db_pool_manager;
    let current = current(pool, &session.user_hash, id).await?;
    let zone = form_zone(pool, &session.user_hash, time_zone.as_deref()).await;
    // Outlook keeps its own meeting link.
    let input = changed_input(body, current, zone, None);
    let new_id = service()?.update_event(&session.user_hash, id, &input, scope).await.map_err(caldav_refusal)?;
    saved(pool, &session.user_hash, new_id).await
}

pub(super) async fn delete(session: &SessionState, id: &str, scope: Scope) -> Result<Value, AppError> {
    service()?.delete_event(&session.user_hash, id, scope).await.map_err(caldav_refusal)?;
    Ok(super::deleted(None))
}

pub(super) async fn respond(session: &SessionState, id: &str, response: &str) -> Result<Value, AppError> {
    service()?.respond(&session.user_hash, id, response).await.map_err(caldav_refusal)?;
    Ok(json!({ "status": "ok", "response": response, "via": "microsoft" }))
}
