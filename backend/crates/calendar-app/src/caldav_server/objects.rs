//! One calendar object: GET, PUT and DELETE with ETags and preconditions,
//! the organizer rule for a change over an existing event.

use super::*;
use crate::db::calendar::UpdateEvent;
use super::ical_map::{Fields, Projected, Refusal};

impl Ctx {
    pub(super) async fn get(&self, coll: &str, name: &str, head: bool) -> Res {
        let n = name.to_string();
        let (_, (etag, body)) = self
            .with_coll(coll, move |c, coll| {
                let r = store::find(c, coll.cal_id, &n).map_err(Fail::internal)?.ok_or_else(Fail::not_found)?;
                let body = render(c, coll, &r.master_id)?.ok_or_else(|| Fail::internal("an event could not be written as iCalendar"))?;
                Ok((r.etag, body))
            })
            .await?;
        let len = body.len();
        let mut res = if head { StatusCode::OK.into_response() } else { (StatusCode::OK, body).into_response() };
        let h = res.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ical_map::CONTENT_TYPE));
        if head {
            h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
        }
        if let Ok(v) = HeaderValue::from_str(&format!("\"{etag}\"")) {
            h.insert(header::ETAG, v);
        }
        Ok(res)
    }

    pub(super) async fn put(&self, coll: &str, name: &str, req: Request) -> Res {
        // A name is written into the href of every multistatus: no control characters.
        if name.len() > 255 || name.starts_with('.') || name.chars().any(|c| c.is_control() || !ical_map::xml_char(c)) {
            return Err(Fail::new(StatusCode::FORBIDDEN));
        }
        let headers = req.headers().clone();
        let body = read_body(req.into_body(), ical_map::MAX_OBJECT_BYTES).await?;
        let sent = String::from_utf8(body).map_err(|_| Fail::cond(StatusCode::FORBIDDEN, true, Refusal::NotCalendar.condition(), None))?;
        // Control characters (text pasted from a word processor) would break
        // the XML of every REPORT carrying the object: kept as spaces. The
        // client gets no ETag then, so it fetches what was stored.
        let text = ical_map::xml_clean(&sent).into_owned();
        let (_, projected) = ical_map::project(&text).map_err(|r| Fail::cond(StatusCode::FORBIDDEN, true, r.condition(), None))?;
        let matches = if_match(&headers);
        let none_match = header(&headers, "if-none-match").is_some_and(|v| v == "*");
        let (n, actor, me) = (name.to_string(), self.login.clone(), self.coll_href(coll));
        let raw = text.clone();
        let (coll, done) = self
            .with_coll(coll, move |c, coll| {
                if !coll.writable() {
                    return Err(Fail::read_only());
                }
                // One write transaction from the precondition check to the
                // write: two PUTs with the same If-Match cannot both succeed.
                let tx = crate::db::write_tx(c).map_err(Fail::internal)?;
                let c: &Connection = &tx;
                let existing = store::find(c, coll.cal_id, &n).map_err(Fail::internal)?;
                check_preconditions(existing.as_ref().map(|r| r.etag.as_str()), matches.as_deref(), none_match)?;
                if let Some(other) = store::name_of_uid(c, coll.cal_id, &projected.uid).map_err(Fail::internal)?
                    && other != n
                {
                    return Err(Fail::cond(StatusCode::FORBIDDEN, true, "no-uid-conflict", Some(&format!("{me}{}", enc(&other)))));
                }
                let before_event = match (&existing, coll.access) {
                    (Some(r), Access::Read | Access::Write) => crate::calendar::scheduling::own::load_master(c, &r.master_id).map_err(Fail::internal)?,
                    _ => None,
                };
                let before = match &existing {
                    Some(r) => {
                        let loaded = store::load(c, coll.cal_id, &r.master_id).map_err(Fail::internal)?.ok_or_else(Fail::not_found)?;
                        if loaded.master.uid.as_deref() != Some(projected.uid.as_str()) {
                            return Err(Fail::cond(StatusCode::FORBIDDEN, true, "no-uid-conflict", Some(&format!("{me}{}", enc(&n)))));
                        }
                        organizer_check(&loaded, &projected, &actor, &coll.organizers)?;
                        loaded.render(&coll.organizers)
                    }
                    None => {
                        if store::count(c, coll.cal_id).map_err(Fail::internal)? >= store::MAX_RESOURCES {
                            return Err(Fail::new(StatusCode::INSUFFICIENT_STORAGE));
                        }
                        None
                    }
                };
                // The calendar's objects stay within their budget (a change that does not grow one always goes).
                let held = match &existing {
                    Some(r) => store::object_bytes(c, &r.master_id).map_err(Fail::internal)?,
                    None => 0,
                };
                let grows = raw.len() as i64 - held;
                if grows > 0 && store::stored_bytes(c, coll.cal_id).map_err(Fail::internal)? + grows > store::MAX_CALENDAR_BYTES {
                    return Err(Fail::cond(StatusCode::INSUFFICIENT_STORAGE, false, "quota-not-exceeded", None));
                }
                let colors = match &existing {
                    Some(r) => store::override_colors(c, &r.master_id).map_err(Fail::internal)?,
                    None => Vec::new(),
                };
                let id = store::put(c, coll.cal_id, existing.as_ref().map(|r| r.master_id.as_str()), &n, &projected, &raw, &actor).map_err(Fail::internal)?;
                store::restore_override_colors(c, &id, &colors).map_err(Fail::internal)?;
                if let Some(b) = before.as_deref() {
                    store::keep_answers(c, &id, b, &raw).map_err(Fail::internal)?;
                }
                let after = render(c, coll, &id)?;
                let etag = store::find(c, coll.cal_id, &n).map_err(Fail::internal)?.map(|r| r.etag).unwrap_or_default();
                tx.commit().map_err(Fail::internal)?;
                Ok((existing.is_none(), etag, before, after, id, before_event))
            })
            .await?;
        let (created, etag, before, after, id, before_event) = done;
        let same = after.as_deref() == Some(sent.as_str());
        let rewritten = sched::on_event_changed(
            &self.services,
            &self.token,
            sched::Change { place: self.place(&coll), owner_hash: coll.owner_hash.clone(), master_id: id, before, after, before_event, quiet: false },
        )
        .await;
        self.changed(&coll, false).await;
        let mut res = if created { StatusCode::CREATED } else { StatusCode::NO_CONTENT }.into_response();
        // A strong ETag only when the stored object is what was sent (else the client fetches it).
        if same
            && !rewritten
            && let Ok(v) = HeaderValue::from_str(&format!("\"{etag}\""))
        {
            res.headers_mut().insert(header::ETAG, v);
        }
        Ok(res)
    }

    pub(super) async fn delete(&self, coll: &str, name: &str, headers: &HeaderMap) -> Res {
        let matches = if_match(headers);
        let quiet = header(headers, "schedule-reply").is_some_and(|v| v.eq_ignore_ascii_case("F"));
        let (n, actor) = (name.to_string(), self.login.clone());
        let (coll, before) = self
            .with_coll(coll, move |c, coll| {
                if !coll.writable() {
                    return Err(Fail::read_only());
                }
                // The precondition is checked in the transaction that deletes.
                let tx = crate::db::write_tx(c).map_err(Fail::internal)?;
                let c: &Connection = &tx;
                let r = store::find(c, coll.cal_id, &n).map_err(Fail::internal)?.ok_or_else(Fail::not_found)?;
                check_preconditions(Some(&r.etag), matches.as_deref(), false)?;
                let loaded = store::load(c, coll.cal_id, &r.master_id).map_err(Fail::internal)?.ok_or_else(Fail::not_found)?;
                sharing::check_organizer(&loaded.master, None, &actor, &coll.organizers).map_err(organizer_fail)?;
                let before = loaded.render(&coll.organizers);
                let before_event = match coll.access {
                    Access::Own => None,
                    Access::Read | Access::Write => crate::calendar::scheduling::own::load_master(c, &r.master_id).map_err(Fail::internal)?,
                };
                store::delete(c, coll.cal_id, &r.master_id).map_err(Fail::internal)?;
                tx.commit().map_err(Fail::internal)?;
                Ok((before, r.master_id, before_event))
            })
            .await?;
        let (before, id, before_event) = before;
        self.changed(&coll, false).await;
        sched::on_event_changed(
            &self.services,
            &self.token,
            sched::Change { place: self.place(&coll), owner_hash: coll.owner_hash.clone(), master_id: id, before, after: None, before_event, quiet },
        )
        .await;
        Ok(StatusCode::NO_CONTENT.into_response())
    }
}

fn organizer_fail(e: ShareError) -> Fail {
    match e {
        ShareError::NotOrganizer => Fail::cond(StatusCode::FORBIDDEN, true, "allowed-attendee-scheduling-object-change", None),
        e => share_fail(e),
    }
}

/// The scheduling part of an occurrence: start, end, all-day and the sorted
/// guests (what only the organizer changes).
type TimingKey = (String, String, bool, Vec<String>);

/// [`TimingKey`] of an occurrence's fields.
fn timing_key(f: &Fields) -> TimingKey {
    let mut g = f.attendees.clone();
    g.sort();
    (f.start.clone(), f.end.clone(), f.all_day, g)
}

/// The organizer rule for a PUT over an existing event: someone who does not
/// organize an event with guests may change its title, place and notes, not
/// its times, guests, repetition or changed occurrences.
fn organizer_check(current: &store::Loaded, new: &Projected, actor: &str, who: &sharing::Organizers) -> Result<(), Fail> {
    let m = &new.master;
    let change = UpdateEvent {
        start_time: Some(m.start.clone()),
        end_time: Some(m.end.clone()),
        all_day: Some(m.all_day),
        attendees: Some(serde_json::to_string(&m.attendees).unwrap_or_else(|_| "[]".into())),
        recurrence_rule: Some(m.rule.clone().unwrap_or_default()),
        ..Default::default()
    };
    sharing::check_organizer(&current.master, Some(&change), actor, who).map_err(organizer_fail)?;
    let Some(organizer) = sharing::organizer_of(&current.master, who) else { return Ok(()) };
    if organizer.eq_ignore_ascii_case(actor) {
        return Ok(());
    }
    let old_master = ical_map::fields_of_row(&current.master, true);
    let mut old: Vec<(String, TimingKey)> =
        current.overrides.iter().filter_map(|o| Some((o.recurrence_id.clone()?, timing_key(&ical_map::fields_of_row(o, false))))).collect();
    let mut now: Vec<(String, TimingKey)> = new.overrides.iter().map(|(rid, f)| (rid.clone(), timing_key(f))).collect();
    old.sort();
    now.sort();
    let mut ex_old = old_master.exdates.clone();
    let mut ex_new = m.exdates.clone();
    ex_old.sort();
    ex_new.sort();
    if old != now || ex_old != ex_new {
        return Err(organizer_fail(ShareError::NotOrganizer));
    }
    Ok(())
}
