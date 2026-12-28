//! Events of a calendar another user shares with this one (`share:` ids,
//! `calendar::sharing`): written in the owner's calendar; a meeting the
//! member organizes invites its guests from the member's account.

use serde_json::Value;

use super::{Change, invitations_json, my_addresses};
use crate::auth::session::SessionState;
use crate::calendar::scheduling;
use crate::calendar::sharing;
use crate::db::calendar::CreateEvent;
use crate::db::calendar_series::Scope;
use crate::error::AppError;
use rave_app::Services;
use crate::calendar::errors::share_error;

pub(super) async fn create(services: &Services, session: &SessionState, share: &str, body: CreateEvent, quiet: bool) -> Result<Value, AppError> {
    let env = sharing::Env::of(services);
    let done = sharing::create_event(&env, &session.user_hash, &session.email, share, body).await.map_err(share_error)?;
    sharing::changed(&env, &services.event_bus, &done.shared.share.owner_hash, &[done.shared.calendar_id], &[]).await;
    let event = done.event.ok_or_else(|| AppError::InternalError("Event not found after insert".to_string()))?;
    // The member organizes it: its guests are invited from the member's account.
    let me = my_addresses(&services.db_pool_manager, session).await;
    let after: Vec<String> = scheduling::shared::owner_id(&event.id).into_iter().collect();
    let invitations = scheduling::shared::schedule_member(services, session, &done.shared, None, &after, &me, &scheduling::deliver::Mode::unless_quiet(quiet)).await;
    let event = match invitations {
        Some(_) => sharing::get_event(&env, &session.user_hash, &event.id).await.unwrap_or(event),
        None => event,
    };
    Ok(invitations_json(&event, invitations))
}

pub(super) async fn update(services: &Services, session: &SessionState, id: &str, change: Change) -> Result<Value, AppError> {
    // Moving to another calendar is not offered for a shared calendar's events.
    let Change { event: mut body, time_zone, scope, quiet, .. } = change;
    body.time_zone = crate::db::calendar::valid_time_zone(time_zone.as_deref());
    let env = sharing::Env::of(services);
    let before = scheduling::shared::before_member_change(&env, &session.user_hash, id).await;
    let done = sharing::update_event(&env, &session.user_hash, &session.email, id, body, scope).await.map_err(share_error)?;
    sharing::changed(&env, &services.event_bus, &done.shared.share.owner_hash, &[done.shared.calendar_id], &[]).await;
    let Some(event) = done.event else { return Err(AppError::NotFound(format!("Event '{id}' not found"))) };
    // Its guests are told only when the member organizes it (`prepare`).
    let mut after: Vec<String> = before.iter().map(|b| b.master.id.clone()).collect();
    if let Some(master) = scheduling::shared::owner_id(event.series_id.as_deref().unwrap_or(&event.id))
        && !after.contains(&master)
    {
        after.push(master);
    }
    let me = my_addresses(&services.db_pool_manager, session).await;
    let invitations = scheduling::shared::schedule_member(services, session, &done.shared, before, &after, &me, &scheduling::deliver::Mode::unless_quiet(quiet)).await;
    let event = match invitations {
        Some(_) => sharing::get_event(&env, &session.user_hash, &event.id).await.unwrap_or(event),
        None => event,
    };
    Ok(invitations_json(&event, invitations))
}

pub(super) async fn delete(services: &Services, session: &SessionState, id: &str, scope: Scope, quiet: bool) -> Result<Value, AppError> {
    let env = sharing::Env::of(services);
    let before = scheduling::shared::before_member_change(&env, &session.user_hash, id).await;
    let s = sharing::delete_event(&env, &session.user_hash, &session.email, id, scope).await.map_err(share_error)?;
    sharing::changed(&env, &services.event_bus, &s.share.owner_hash, &[s.calendar_id], &[]).await;
    // Gone, or (one occurrence) changed: the master's id tells which.
    let after: Vec<String> = before.iter().map(|b| b.master.id.clone()).collect();
    let me = my_addresses(&services.db_pool_manager, session).await;
    let invitations = scheduling::shared::schedule_member(services, session, &s, before, &after, &me, &scheduling::deliver::Mode::unless_quiet(quiet)).await;
    Ok(super::deleted(invitations))
}
