//! The calendar collections a client makes, deletes and changes (MKCALENDAR,
//! extended MKCOL, DELETE, PROPPATCH), and their names and colours.

use super::*;
use crate::webdav::xml::Name;
use super::xml::APPLE;

/// `#rrggbbFF` of a palette colour.
pub(super) fn hex_color(name: &str) -> String {
    let (r, g, b) = crate::calendar::store::PALETTE.iter().find(|(n, _)| *n == name).map_or((0x3b, 0x82, 0xf6), |(_, c)| *c);
    format!("#{r:02X}{g:02X}{b:02X}FF")
}

/// The palette colour nearest to a client's `#rrggbb[aa]`.
pub(super) fn palette_color(v: &str) -> Option<&'static str> {
    let v = v.trim();
    let hex = v.strip_prefix('#')?;
    if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(crate::calendar::store::nearest_color(&v[..7]))
}

/// Whether a client may name a new calendar `name` (MKCALENDAR).
pub(super) fn new_coll_name_ok(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !name.to_ascii_lowercase().starts_with(SHARED)
        && !name.to_ascii_lowercase().starts_with(FREEBUSY)
        && !matches!(name.to_ascii_lowercase().as_str(), "." | ".." | "inbox" | "outbox" | "notifications")
}

impl Ctx {
    pub(super) async fn mkcalendar(&self, name: &str, mkcol: bool, req: Request) -> Res {
        let body = read_body(req.into_body(), MAX_XML).await?;
        let (props, calendar) = xml::mkcalendar(&body).map_err(|_| Fail::new(StatusCode::BAD_REQUEST))?;
        if mkcol && !calendar {
            // Only calendars can be made here (RFC 5689 valid-resourcetype).
            return Err(Fail::cond(StatusCode::FORBIDDEN, false, "valid-resourcetype", None));
        }
        // A task list (Apple Reminders and Tasks.org make one so): this would be a calendar.
        let set = xml::name(CALDAV, "supported-calendar-component-set");
        if props.iter().any(|p| p.name == set && !p.comps.is_empty() && !p.comps.iter().any(|c| c == "VEVENT")) {
            return Err(Fail::cond(StatusCode::FORBIDDEN, true, "supported-calendar-component", None));
        }
        if name.to_ascii_lowercase().starts_with(SHARED) && self.with_coll(name, |_, _| Ok(())).await.is_ok() {
            return Err(Fail::new(StatusCode::METHOD_NOT_ALLOWED));
        }
        if !new_coll_name_ok(name) {
            return Err(Fail::new(StatusCode::FORBIDDEN));
        }
        let value = |n: &Name| props.iter().find(|p| p.name == *n).and_then(|p| p.value.clone());
        let display = value(&Name::dav("displayname")).map(|d| ical_map_clip(&d)).filter(|d| !d.is_empty()).unwrap_or_else(|| "Calendar".to_string());
        let color = value(&xml::name(APPLE, "calendar-color")).and_then(|c| palette_color(&c)).unwrap_or("blue");
        let uid = name.to_string();
        let made = crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, move |c| {
            Ok::<_, crate::db::DbError>(crate::db::calendars::create_as(c, Some(&uid), &display, color))
        })
        .await
        .map_err(Fail::internal)?;
        let cal = match made {
            Ok(cal) => cal,
            Err(crate::db::calendars::CalendarsError::Exists) => return Err(Fail::new(StatusCode::METHOD_NOT_ALLOWED)),
            Err(crate::db::calendars::CalendarsError::Limit) => return Err(Fail::new(StatusCode::INSUFFICIENT_STORAGE)),
            Err(e) => return Err(Fail::internal(e)),
        };
        sharing::changed(&self.env(), &self.services.event_bus, &self.user_hash, &[cal.id], &[]).await;
        let mut res = StatusCode::CREATED.into_response();
        if let Ok(v) = HeaderValue::from_str(&self.coll_href(name)) {
            res.headers_mut().insert(header::LOCATION, v);
        }
        Ok(res)
    }

    pub(super) async fn delete_coll(&self, name: &str) -> Res {
        let (coll, ()) = self.with_coll(name, |_, _| Ok(())).await?;
        if coll.access != Access::Own || coll.is_default {
            return Err(Fail::new(StatusCode::FORBIDDEN));
        }
        let env = self.env();
        sharing::calendar_deleted(&env, &self.services.event_bus, &self.user_hash, &self.login, coll.cal_id).await.map_err(share_fail)?;
        let id = coll.cal_id;
        crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, move |c| Ok::<_, crate::db::DbError>(crate::db::calendars::delete(c, id)))
            .await
            .map_err(Fail::internal)?
            .map_err(|e| match e {
                crate::db::calendars::CalendarsError::NotFound => Fail::not_found(),
                crate::db::calendars::CalendarsError::IsDefault => Fail::new(StatusCode::FORBIDDEN),
                e => Fail::internal(e),
            })?;
        self.changed(&coll, true).await;
        Ok(StatusCode::NO_CONTENT.into_response())
    }

    pub(super) async fn proppatch(&self, name: &str, req: Request) -> Res {
        let body = read_body(req.into_body(), MAX_XML).await?;
        let props = xml::proppatch(&body).map_err(|_| Fail::new(StatusCode::BAD_REQUEST))?;
        let (coll, ()) = self.with_coll(name, |_, _| Ok(())).await?;
        let own = coll.access == Access::Own;
        // What each property does: stored, accepted without being kept, or refused.
        let mut change = crate::db::calendars::CalendarChange::default();
        let mut member_color: Option<Option<String>> = None;
        let (mut ok, mut refused) = (Vec::new(), Vec::new());
        for p in &props {
            let n = &p.name;
            let verdict = match (n.ns.as_str(), n.local.as_str(), &p.value) {
                ("DAV:", "displayname", Some(v)) if own && !v.trim().is_empty() => {
                    change.name = Some(ical_map_clip(v));
                    true
                }
                (APPLE, "calendar-color", Some(v)) => match palette_color(v) {
                    Some(c) if own => {
                        change.color = Some(c.to_string());
                        true
                    }
                    Some(c) => {
                        member_color = Some(Some(c.to_string()));
                        true
                    }
                    None => false,
                },
                (APPLE, "calendar-color", None) => {
                    if !own {
                        member_color = Some(None);
                    }
                    true
                }
                (APPLE, "calendar-order", Some(v)) => match v.trim().parse::<i64>() {
                    Ok(o) => {
                        if own {
                            change.position = Some(o);
                        }
                        true
                    }
                    Err(_) => false,
                },
                ("DAV:", _, _) => false,
                // Other properties (descriptions, time zones, clients' own) are not kept.
                _ => true,
            };
            if verdict { ok.push(n.clone()) } else { refused.push(n.clone()) }
        }
        let mut r = wx::Response { href: self.coll_href(&coll.name), found: Vec::new(), missing: Vec::new(), other: Vec::new() };
        if !refused.is_empty() {
            r.other.push(("HTTP/1.1 403 Forbidden", refused));
            if !ok.is_empty() {
                r.other.push(("HTTP/1.1 424 Failed Dependency", ok));
            }
            return Ok(multistatus(write_all(&[r], "")));
        }
        if own && (change.name.is_some() || change.color.is_some() || change.position.is_some()) {
            let id = coll.cal_id;
            crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, move |c| Ok::<_, crate::db::DbError>(crate::db::calendars::update(c, id, &change)))
                .await
                .map_err(Fail::internal)?
                .map_err(|e| match e {
                    crate::db::calendars::CalendarsError::NotFound => Fail::not_found(),
                    e => Fail::internal(e),
                })?;
            self.changed(&coll, false).await;
        }
        if let (Some(color), Some(share)) = (member_color, coll.name.strip_prefix(SHARED)) {
            let view = sharing::ViewChange { color: Some(color), reminder: None };
            sharing::set_member_view(&self.env(), &self.user_hash, share, view).await.map_err(share_fail)?;
            self.services
                .event_bus
                .publish(&self.user_hash, rave_core::events::MailEvent::CalendarChanged { calendars: vec![sharing::quick_key(share)], removed: Vec::new() })
                .await;
        }
        r.other.push(("HTTP/1.1 200 OK", ok));
        Ok(multistatus(write_all(&[r], "")))
    }
}

/// A display name for a calendar (the calendars table's limit).
fn ical_map_clip(s: &str) -> String {
    crate::calendar::ics::clip_chars(s.trim(), crate::db::calendars::MAX_NAME)
}
