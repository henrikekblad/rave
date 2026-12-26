//! Events of Rave's own calendars: stored here, their guests invited by
//! mail from the calendar's organizer (`calendar::scheduling::own`).

use serde_json::Value;

use super::{Change, invitations_json, my_addresses};
use crate::auth::session::SessionState;
use crate::calendar::scheduling::{self, own};
use crate::calendar::sharing::{self, ShareError};
use crate::db;
use crate::db::calendar::{CalendarEvent, CreateEvent, UpdateEvent};
use crate::db::calendars::CalendarsError;
use crate::error::AppError;
use crate::app::AppServices;
use crate::calendar::errors::{calendars_error, share_error};
use crate::calendar::{notify, prune_changes};

pub(super) async fn create(services: &AppServices, session: &SessionState, calendar: Option<i64>, body: CreateEvent, quiet: bool) -> Result<Value, AppError> {
    let pool = &services.db_pool_manager;
    let login = session.email.clone();
    let event = db::pool::with_user_db(pool, &session.user_hash, move |conn| {
        let calendar = match db::calendars::resolve(conn, calendar) {
            Ok(c) => c,
            Err(e) => return Ok(Err(e)),
        };
        db::calendar::remember_time_zone(conn, body.time_zone.as_deref())?;
        let tx = db::write_tx(conn).map_err(|e| e.to_string())?;
        let event = db::calendar::create_event_in(&tx, &body, Some(calendar))?;
        db::calendar::mark_created(&tx, &event.id, &login)?;
        let event = db::calendar::get_event(&tx, &event.id)?.ok_or("Event not found after insert")?;
        tx.commit().map_err(|e| e.to_string())?;
        prune_changes(conn);
        Ok(Ok(event))
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?
    .map_err(calendars_error)?;
    notify(services, &session.user_hash, event.calendar_id, None).await;

    // Its guests are invited (by mail, from the calendar's organizer).
    let me = my_addresses(pool, session).await;
    let invitations = scheduling::schedule_own(services, session, None, std::slice::from_ref(&event.id), &me, quiet).await;
    let event = match invitations {
        // Organizer and SEQUENCE are set now.
        Some(_) => reload(pool, &session.user_hash, event).await,
        None => event,
    };
    Ok(invitations_json(&event, invitations))
}

pub(super) async fn update(services: &AppServices, session: &SessionState, id: String, change: Change) -> Result<Value, AppError> {
    let pool = &services.db_pool_manager;
    let Change { event: body, time_zone, calendar_id, scope, quiet, defer } = change;
    // The event as it was, for what its guests are told.
    let before = {
        let id = id.clone();
        db::pool::with_user_db(pool, &session.user_hash, move |c| own::load_by_id(c, &id)).await.map_err(|e| AppError::InternalError(e.to_string()))?
    };
    let event = update_rave_event(services, session, id, RaveChange { body, time_zone, calendar_id, scope }).await?;
    let me = my_addresses(pool, session).await;
    // Its master now, and the rest of a series split by "this and following".
    let mut after: Vec<String> = before.iter().map(|b| b.master.id.clone()).collect();
    let master = event.series_id.clone().unwrap_or_else(|| event.id.clone());
    if !after.contains(&master) {
        after.push(master);
    }
    let invitations = if defer && !quiet {
        scheduling::schedule_own_deferred(services, session, before, &after, &me).await
    } else {
        scheduling::schedule_own(services, session, before, &after, &me, quiet).await
    };
    let event = match invitations {
        Some(_) => reload(pool, &session.user_hash, event).await,
        None => event,
    };
    Ok(invitations_json(&event, invitations))
}

pub(super) async fn delete(services: &AppServices, session: &SessionState, id: &str, scope: db::calendar_series::Scope, quiet: bool) -> Result<Value, AppError> {
    let pool = &services.db_pool_manager;
    let login = session.email.clone();
    let deleted = db::pool::with_user_db(pool, &session.user_hash, {
        let id = id.to_string();
        move |conn| {
            let tx = db::write_tx(conn).map_err(|e| e.to_string())?;
            // The owner may always delete (`calendar::sharing::check_organizer`).
            if let Some(current) = db::calendar::get_event(&tx, &id)?
                && let Err(e) = sharing::check_organizer(&current, None, &login, &sharing::Organizers::owner_only(&login))
            {
                return Ok(Err(e));
            }
            let calendar = db::calendars::calendar_of(&tx, &id).map_err(|e| e.to_string())?;
            // The event as it was, for the cancellation its guests get.
            let before = own::load_by_id(&tx, &id)?;
            let done = db::calendar_series::delete_scoped(&tx, &id, scope)?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(Ok(done.then_some((calendar, before))))
        }
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?
    .map_err(share_error)?;

    let Some((calendar, before)) = deleted else { return Err(AppError::NotFound(format!("Event '{id}' not found"))) };
    notify(services, &session.user_hash, calendar, None).await;
    // Gone, or (one occurrence) changed: the master's id tells which.
    let after: Vec<String> = before.iter().map(|b| b.master.id.clone()).collect();
    let me = my_addresses(pool, session).await;
    let invitations = scheduling::schedule_own(services, session, before, &after, &me, quiet).await;
    Ok(super::deleted(invitations))
}

/// An own event as stored now (after scheduling wrote its organizer).
async fn reload(pool: &db::pool::DbPoolManager, user: &str, event: CalendarEvent) -> CalendarEvent {
    let id = event.id.clone();
    match db::pool::with_user_db(pool, user, move |c| db::calendar::get_event(c, &id)).await {
        Ok(Some(e)) => e,
        _ => event,
    }
}

/// A change to an event of Rave's own calendars, maybe to another of them.
struct RaveChange {
    body: UpdateEvent,
    time_zone: Option<String>,
    calendar_id: Option<i64>,
    scope: db::calendar_series::Scope,
}

async fn update_rave_event(
    services: &AppServices,
    session: &SessionState,
    id: String,
    RaveChange { mut body, time_zone, calendar_id, scope }: RaveChange,
) -> Result<CalendarEvent, AppError> {
    body.time_zone = db::calendar::valid_time_zone(time_zone.as_deref());
    let login = session.email.clone();
    // Who may organize the events of each of the user's shared calendars.
    let writers = sharing::writers_of(&sharing::Env::of(services), &session.user_hash).await.map_err(share_error)?;
    let updated = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, {
        let id = id.clone();
        move |conn| {
            // Moved first, in one transaction with the change: a series moves whole.
            let tx = db::write_tx(conn).map_err(|e| e.to_string())?;
            // An event with guests that a member organizes keeps its times,
            // guests and calendar unless they change them (the owner too).
            if let Some(current) = db::calendar::get_event(&tx, &id)? {
                let leaves = calendar_id.is_some_and(|to| Some(to) != current.calendar_id);
                let change = (!leaves).then_some(&body);
                let who = sharing::organizers_of_calendar(&tx, current.calendar_id, &login, &writers);
                if let Err(e) = sharing::check_organizer(&current, change, &login, &who) {
                    return Ok(Err(Refused::Share(e)));
                }
            }
            let from = match calendar_id {
                Some(to) => match db::calendars::move_event(&tx, &id, to) {
                    Ok(Some(from)) => Some(from),
                    Ok(None) => return Ok(Ok(None)),
                    Err(e) => return Ok(Err(Refused::Calendars(e))),
                },
                None => None,
            };
            db::calendar::remember_time_zone(&tx, body.time_zone.as_deref())?;
            let Some(updated) = db::calendar_series::update_scoped(&tx, &id, &body, scope)? else { return Ok(Ok(None)) };
            db::calendar::mark_updated(&tx, &updated.id, &login)?;
            let mut updated: Vec<_> = db::calendar::get_event(&tx, &updated.id)?.into_iter().collect();
            db::calendars::fill_colors(&tx, &mut updated).map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(Ok(updated.pop().map(|e| (e, from))))
        }
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?
    .map_err(Refused::into_error)?;

    match updated {
        Some((event, from)) => {
            notify(services, &session.user_hash, event.calendar_id, from.filter(|f| Some(*f) != event.calendar_id)).await;
            Ok(event)
        }
        None => Err(AppError::NotFound(format!("Event '{id}' not found"))),
    }
}

/// A change to Rave's own calendars that was refused: by the calendars, or
/// by a shared calendar's rules (only its organizer moves an event with guests).
enum Refused {
    Calendars(CalendarsError),
    Share(ShareError),
}

impl Refused {
    fn into_error(self) -> AppError {
        match self {
            Refused::Calendars(e) => calendars_error(e),
            Refused::Share(e) => share_error(e),
        }
    }
}
