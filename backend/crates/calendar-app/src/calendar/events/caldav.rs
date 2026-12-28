//! Events of a CalDAV server's calendars: written on the server. A server
//! that schedules (`calendar-auto-schedule`: Nextcloud, iCloud, Fastmail)
//! tells the guests itself; for one that does not (Radicale, Baïkal) Rave
//! mails the invitations and the answers.

use serde_json::{Value, json};

use super::{Change, changed_input, current, edit_input, form_zone, invitations_json, my_addresses, saved};
use crate::auth::session::SessionState;
use crate::calendar::caldav_accounts::edit;
use crate::calendar::invite::PartStat;
use crate::calendar::scheduling::{self, deliver::Outcome};
use crate::db;
use crate::db::calendar::CreateEvent;
use crate::db::calendar_series::Scope;
use crate::error::AppError;
use rave_app::Services;
use crate::calendar::errors::{caldav_refusal, caldav_service};
use crate::calendar::events::MailGate;

pub(super) async fn create(services: &Services, session: &SessionState, calendar: i64, body: &CreateEvent, time_zone: Option<String>, quiet: bool) -> Result<Value, AppError> {
    let pool = &services.db_pool_manager;
    let svc = caldav_service()?;
    let me = my_addresses(pool, session).await;
    let zone = form_zone(pool, &session.user_hash, time_zone.as_deref()).await;
    let input = edit_input(body, zone);
    let id = svc.create_event(&session.user_hash, calendar, &input, &me).await.map_err(caldav_refusal)?;
    // A server that does not send invitations: Rave does.
    let invitations = match (&id, quiet) {
        (Some(id), false) => {
            let after = object(pool, &session.user_hash, id).await.map(|(_, _, raw)| raw);
            invitations(services, session, calendar, None, after, id, &me).await
        }
        _ => None,
    };
    let v = saved(pool, &session.user_hash, id).await?;
    Ok(with_invitations(v, invitations))
}

pub(super) async fn update(services: &Services, session: &SessionState, id: &str, change: Change) -> Result<Value, AppError> {
    let Change { event: mut body, time_zone, scope, quiet, .. } = change;
    let pool = &services.db_pool_manager;
    // The object before the change, for the invitations Rave sends.
    let before = object(pool, &session.user_hash, id).await;
    // Refused before anything is read where the calendar cannot be written.
    caldav_service()?;
    let current = current(pool, &session.user_hash, id).await?;
    let zone = form_zone(pool, &session.user_hash, time_zone.as_deref()).await;
    let meeting_url = body.meeting_url.take();
    let input = changed_input(body, current, zone, meeting_url);
    let svc = caldav_service()?;
    let me = my_addresses(pool, session).await;
    let new_id = svc.update_event(&session.user_hash, id, &input, scope, &me).await.map_err(caldav_refusal)?;
    let (Some((cal, href, raw)), false) = (before, quiet) else { return saved(pool, &session.user_hash, new_id).await };
    let after = db::pool::with_user_db(pool, &session.user_hash, move |c| edit::object_at(c, cal, &href)).await.ok().flatten();
    let invitations = invitations(services, session, cal, Some(raw), after, id, &me).await;
    let v = saved(pool, &session.user_hash, new_id).await?;
    Ok(with_invitations(v, invitations))
}

pub(super) async fn delete(services: &Services, session: &SessionState, id: &str, scope: Scope, quiet: bool) -> Result<Value, AppError> {
    let pool = &services.db_pool_manager;
    let me = my_addresses(pool, session).await;
    let before = object(pool, &session.user_hash, id).await;
    caldav_service()?.delete_event(&session.user_hash, id, scope, &me).await.map_err(caldav_refusal)?;
    // A removed occurrence leaves the object changed (EXDATE), a whole event gone.
    let invitations = match (before, quiet) {
        (Some((cal, href, raw)), false) => {
            let after = db::pool::with_user_db(pool, &session.user_hash, move |c| edit::object_at(c, cal, &href)).await.ok().flatten();
            invitations(services, session, cal, Some(raw), after, id, &me).await
        }
        _ => None,
    };
    Ok(super::deleted(invitations))
}

/// The user's PARTSTAT in their copy; a server that does not schedule gets
/// the REPLY to the organizer by mail (an agent's passes `gate` first).
pub(super) async fn respond(services: &Services, session: &SessionState, gate: Option<&MailGate>, id: &str, response: &str) -> Result<Value, AppError> {
    let answer = match response {
        "accepted" => PartStat::Accepted,
        "tentative" => PartStat::Tentative,
        "declined" => PartStat::Declined,
        _ => return Err(AppError::BadRequest("Unknown response".to_string())),
    };
    let me = my_addresses(&services.db_pool_manager, session).await;
    let done = caldav_service()?.respond(&session.user_hash, id, answer.as_str(), &me).await.map_err(caldav_refusal)?;
    let (via, organizer) = if done.scheduled {
        ("caldav", None)
    } else {
        let organizer = crate::host::host().mail_reply(services, session, &done.ics, &done.attendee, answer, gate).await?;
        ("mail", Some(organizer))
    };
    Ok(json!({ "status": "ok", "response": response, "via": via, "organizer": organizer }))
}

/// A saved event's answer with what became of its invitations.
fn with_invitations(v: Value, invitations: Option<Outcome>) -> Value {
    match invitations {
        Some(_) => invitations_json(&v, invitations),
        None => v,
    }
}

/// A CalDAV event's stored object: (calendar, href, object).
async fn object(pool: &db::pool::DbPoolManager, user: &str, id: &str) -> Option<(i64, String, String)> {
    let id = id.to_string();
    db::pool::with_user_db(pool, user, move |c| edit::object_of(c, &id)).await.ok().flatten()
}

/// Invitations for a change in a CalDAV calendar, sent by Rave when the
/// server does not send them itself (no `calendar-auto-schedule`: Radicale,
/// Baïkal). A server that schedules (Nextcloud, iCloud, Fastmail), or one
/// Rave could not ask, is left to it: never two invitations.
async fn invitations(
    services: &Services,
    session: &SessionState,
    calendar: i64,
    before: Option<String>,
    after: Option<String>,
    target: &str,
    me: &[String],
) -> Option<Outcome> {
    let has_guests = |o: &Option<String>| o.as_deref().is_some_and(|t| t.to_ascii_uppercase().contains("ATTENDEE"));
    if !has_guests(&before) && !has_guests(&after) {
        return None;
    }
    let svc = crate::calendar::caldav_accounts::global()?;
    match svc.schedules(&session.user_hash, calendar).await {
        Ok(false) => scheduling::schedule_object(services, session, before.as_deref(), after.as_deref(), target, me, &scheduling::deliver::Mode::Now).await,
        _ => None,
    }
}
