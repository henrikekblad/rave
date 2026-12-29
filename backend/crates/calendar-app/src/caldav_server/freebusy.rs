//! Free/busy (#20) and the scheduling inbox and outbox.

use super::*;

/// A free/busy answer (`text/calendar`).
fn calendar_response(body: String) -> Response {
    let mut res = (StatusCode::OK, body).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(ical_map::CONTENT_TYPE));
    res
}

/// The range asked about as instants (an open end: [`freebusy::MAX_RANGE_DAYS`]
/// from the other), cut to [`freebusy::MAX_RANGE_DAYS`].
///
/// [`freebusy::MAX_RANGE_DAYS`]: crate::calendar::freebusy::MAX_RANGE_DAYS
fn busy_range(
    start: Option<chrono::NaiveDateTime>,
    end: Option<chrono::NaiveDateTime>,
) -> Result<(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>), Fail> {
    use crate::calendar::freebusy::{MAX_RANGE_DAYS, clamp_range};
    let span = chrono::Duration::days(MAX_RANGE_DAYS);
    let (from, to) = match (start, end) {
        (Some(s), Some(e)) => (s, e),
        (Some(s), None) => (s, s + span),
        (None, Some(e)) => (e - span, e),
        (None, None) => return Err(Fail::new(StatusCode::BAD_REQUEST)),
    };
    clamp_range(from.and_utc(), to.and_utc()).ok_or_else(|| Fail::new(StatusCode::BAD_REQUEST))
}

impl Ctx {
    /// PROPFIND of the scheduling inbox or outbox (the collection only: the
    /// inbox never holds anything, as Rave schedules by mail itself).
    pub(super) async fn propfind_box(&self, b: SchedBox, req: Request) -> Res {
        if depth(req.headers())? == Depth::Infinity {
            return Err(Fail::cond(StatusCode::FORBIDDEN, false, "propfind-finite-depth", None));
        }
        let body = read_body(req.into_body(), MAX_XML).await?;
        let wanted = wx::propfind(&body).map_err(|_| Fail::new(StatusCode::BAD_REQUEST))?;
        Ok(multistatus(write_all(&[self.response(self.box_href(b), &Kind::Box(b), &wanted)], "")))
    }

    /// Any REPORT of the inbox or outbox: nothing in them.
    pub(super) async fn report_box(&self, name: &str) -> Res {
        Ok(multistatus(write_all(&[], &format!("<D:sync-token>{}</D:sync-token>", escape(&format!("{TOKEN_PREFIX}{name}/0"))))))
    }

    /// `free-busy-query` (RFC 4791 §7.10) on a calendar: one VFREEBUSY of
    /// its busy time. Own calendars and read/write shares through the
    /// collection; `fb-{share}` through `sharing::busy_of_share`, which lets
    /// nothing but busy periods out of the owner's database.
    pub(super) async fn free_busy(&self, name: &str, start: Option<chrono::NaiveDateTime>, end: Option<chrono::NaiveDateTime>) -> Res {
        let (from, to) = busy_range(start, end)?;
        let periods = match name.strip_prefix(FREEBUSY) {
            Some(share) => sharing::busy_of_share(&self.env(), &self.user_hash, share, from, to).await.map_err(share_fail)?,
            None => {
                self.with_coll(name, move |c, coll| crate::calendar::freebusy::busy_in(c, &[coll.cal_id], from, to).map_err(Fail::internal))
                    .await?
                    .1
            }
        };
        Ok(calendar_response(crate::calendar::freebusy::vfreebusy(&periods, from, to, None, &[])))
    }

    /// The user's own busy time: all their calendars.
    async fn own_busy(&self, from: chrono::DateTime<chrono::Utc>, to: chrono::DateTime<chrono::Utc>) -> Result<Vec<crate::calendar::freebusy::Period>, Fail> {
        crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, move |c| {
            let ids: Vec<i64> = crate::db::calendars::list(c)?.into_iter().map(|cal| cal.id).collect();
            crate::calendar::freebusy::busy_in(c, &ids, from, to)
        })
        .await
        .map_err(Fail::internal)
    }

    /// A VFREEBUSY REQUEST POSTed to the outbox (RFC 6638 §5; iOS asks this
    /// for *Availability* when adding guests). The ORGANIZER must be the
    /// user. Each ATTENDEE gets 2.0 with their busy time when it is the user
    /// or a login that shares at least one calendar with the user (all of
    /// those calendars, any role); anyone else 3.7, the same as an address
    /// that is not on this server. Other iTIP POSTs are refused: Rave
    /// schedules events itself (`calendar-auto-schedule`).
    pub(super) async fn outbox_post(&self, req: Request) -> Res {
        use crate::calendar::ical_edit::Ical;
        let invalid = || Fail::cond(StatusCode::FORBIDDEN, true, "valid-calendar-data", None);
        let body = read_body(req.into_body(), MAX_XML).await?;
        let text = String::from_utf8(body).map_err(|_| invalid())?;
        let cal = Ical::parse(&text).ok_or_else(invalid)?;
        let Some(fb) = cal.components().find(|c| c.kind() == "VFREEBUSY") else {
            return Err(Fail::cond(StatusCode::FORBIDDEN, true, "supported-calendar-component", None));
        };
        let request = text.lines().any(|l| l.trim().eq_ignore_ascii_case("METHOD:REQUEST"));
        if !request {
            return Err(invalid());
        }
        let organizer = fb.value("ORGANIZER").map(ical_map::address).unwrap_or_default();
        if !organizer.eq_ignore_ascii_case(self.login.trim()) {
            return Err(Fail::cond(StatusCode::FORBIDDEN, true, "organizer-allowed", None));
        }
        let at = |name: &str| fb.get(name).and_then(|l| cal.dt(l)).map(|d| d.dt.instant());
        let (from, to) = busy_range(Some(at("DTSTART").ok_or_else(invalid)?), Some(at("DTEND").ok_or_else(invalid)?))?;
        let mut attendees: Vec<String> = Vec::new();
        for a in fb.get_all("ATTENDEE").into_iter().map(|l| ical_map::address(l.value())) {
            if !a.is_empty() && !attendees.contains(&a) {
                attendees.push(a);
            }
        }
        if attendees.is_empty() {
            return Err(invalid());
        }
        if attendees.len() > MAX_FREEBUSY_ATTENDEES {
            return Err(Fail::new(StatusCode::FORBIDDEN));
        }
        let uid = fb.value("UID").map(|u| u.trim().to_string()).filter(|u| !u.is_empty() && !u.contains(['\r', '\n']));
        let mut out = format!("{}<C:schedule-response xmlns:D=\"DAV:\" xmlns:C=\"{CALDAV}\">", wx::HEAD);
        for a in attendees {
            let periods = if a.eq_ignore_ascii_case(self.login.trim()) {
                Some(self.own_busy(from, to).await?)
            } else {
                sharing::busy_of_owner(&self.env(), &self.user_hash, &a, from, to).await.map_err(share_fail)?
            };
            out.push_str(&format!("<C:response><C:recipient><D:href>{}</D:href></C:recipient>", escape(&format!("mailto:{a}"))));
            match periods {
                Some(p) => {
                    let mut extra = vec![format!("ORGANIZER:mailto:{}", self.login.trim()), format!("ATTENDEE:mailto:{a}")];
                    if let Some(u) = &uid {
                        extra.push(format!("UID:{u}"));
                    }
                    let reply = crate::calendar::freebusy::vfreebusy(&p, from, to, Some("REPLY"), &extra);
                    out.push_str(&format!("<C:request-status>2.0;Success</C:request-status><C:calendar-data>{}</C:calendar-data>", escape(&ical_map::xml_clean(&reply))));
                }
                None => out.push_str("<C:request-status>3.7;Invalid calendar user</C:request-status>"),
            }
            out.push_str("</C:response>");
        }
        out.push_str("</C:schedule-response>");
        let mut res = (StatusCode::OK, out).into_response();
        res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/xml; charset=utf-8"));
        Ok(res)
    }
}
