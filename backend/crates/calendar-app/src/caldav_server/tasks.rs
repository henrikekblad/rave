//! The user's task lists as VTODO collections (#319), next to the calendars:
//! `{home}/tasks~{list}/` for each of Rave's own lists and shared boards.
//! Which lists, who may write and how a client's object is stored are
//! rave-tasks' (`rave_tasks::dav`); this is the HTTP side, as for the
//! calendars: PROPFIND, GET, PUT and DELETE with ETags (a hash of the
//! object) and preconditions, PROPPATCH (name and colour), and the REPORTs
//! calendar-multiget, calendar-query (VTODO: time-range on the due time,
//! COMPLETED defined or not, UID and STATUS matches) and sync-collection,
//! whose log is `calendar_changes` under the negative list id (V177).

use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};

use super::*;
use crate::webdav::xml::Propfind;
use rave_tasks::dav::{self, DavList, Refused};
use rave_tasks::vtodo;

/// What a task list's collection name starts with (then its id). `~` is
/// never in a calendar's name (`collections::new_coll_name_ok`).
pub(super) const TASKS: &str = "tasks~";
/// Bumped when objects are served differently, so clients fetch them again.
const ETAG_VERSION: &str = "1";

pub(super) fn is_tasks(name: &str) -> bool {
    name.starts_with(TASKS)
}

fn list_id(name: &str) -> Option<i64> {
    name.strip_prefix(TASKS)?.parse::<i64>().ok().filter(|i| *i > 0)
}

/// A task list's collection as reached for this request.
pub(super) struct TaskColl {
    pub(super) name: String,
    pub(super) list: DavList,
    pub(super) order: i64,
    /// The list's newest change, and the highest pruned one.
    ctag: i64,
    pruned: i64,
}

impl TaskColl {
    pub(super) fn top(&self) -> i64 {
        self.ctag.max(self.pruned)
    }

    pub(super) fn sync_token(&self) -> String {
        format!("{TOKEN_PREFIX}{}/{}", self.name, self.top())
    }
}

fn coll_of(c: &Connection, list: DavList, order: i64) -> crate::db::DbResult<TaskColl> {
    let (ctag, pruned) = store::sync_state(c, dav::log_key(list.id))?;
    Ok(TaskColl { name: format!("{TASKS}{}", list.id), list, order, ctag, pruned })
}

/// A task's ETag: a hash of the object served.
fn etag_of(raw: &str) -> String {
    let mut h = Sha256::new();
    h.update(ETAG_VERSION.as_bytes());
    h.update(raw.as_bytes());
    h.finalize().iter().take(10).map(|b| format!("{b:02x}")).collect()
}

/// A resource as answered: its name, ETag and (when asked for) object.
type Item = (String, String, Option<String>);

fn item(o: dav::Object, data: bool) -> Item {
    let tag = etag_of(&o.raw);
    (o.name, tag, data.then_some(o.raw))
}

/// Whether a task matches a calendar-query (see the module's list). An
/// open end of the range, or a task without a due time, matches.
fn matches(f: &xml::Filter, o: &dav::Object, zone: chrono_tz::Tz) -> bool {
    if f.nothing || f.comp == xml::Comp::Event || f.uid.as_ref().is_some_and(|u| !u.matches(&o.uid)) {
        return false;
    }
    if f.range.is_none() && f.completed.is_none() && f.status.is_none() {
        return true;
    }
    let Some(t) = vtodo::parse(&o.raw, zone) else { return false };
    if f.completed.is_some_and(|want| want != t.completed_at.is_some()) {
        return false;
    }
    if let Some(m) = &f.status
        && !t.status.as_deref().is_some_and(|s| m.matches(s))
    {
        return false;
    }
    if let (Some((start, end)), Some(due)) = (f.range, t.due.as_ref().and_then(|d| vtodo::due_instant(d, zone))) {
        let due = due.naive_utc();
        return start.is_none_or(|s| due >= s) && end.is_none_or(|e| due < e);
    }
    true
}

impl Ctx {
    /// Runs `f` on the user's database with task list `name` read now.
    async fn with_tasks<T: Send + 'static>(
        &self,
        name: &str,
        f: impl FnOnce(&Connection, &TaskColl) -> Result<T, Fail> + Send + 'static,
    ) -> Result<(TaskColl, T), Fail> {
        let id = list_id(name).ok_or_else(Fail::not_found)?;
        crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, move |c| {
            let Some(list) = dav::list(c, id)? else { return Ok::<_, crate::db::DbError>(Err(Fail::not_found())) };
            let coll = coll_of(c, list, 0)?;
            Ok(f(c, &coll).map(|t| (coll, t)))
        })
        .await
        .map_err(Fail::internal)?
    }

    /// The task lists' collections, after the calendars in clients.
    pub(super) async fn task_colls(&self) -> Result<Vec<TaskColl>, Fail> {
        crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, |c| {
            dav::lists(c)?.into_iter().enumerate().map(|(i, l)| coll_of(c, l, 2000 + i as i64)).collect::<crate::db::DbResult<Vec<_>>>()
        })
        .await
        .map_err(Fail::internal)
    }

    fn item_responses(&self, coll: &TaskColl, items: &[Item], props: &Propfind) -> Vec<wx::Response> {
        items
            .iter()
            .map(|(name, etag, body)| self.response(self.res_href(&coll.name, name), &Kind::Resource { etag, data: body.as_deref() }, props))
            .collect()
    }

    pub(super) async fn tasks_propfind(&self, target: &Target, req: Request) -> Res {
        let d = depth(req.headers())?;
        let body = read_body(req.into_body(), MAX_XML).await?;
        let wanted = wx::propfind(&body).map_err(|_| Fail::new(StatusCode::BAD_REQUEST))?;
        let data = wants_data(&wanted);
        let mut responses = Vec::new();
        match target {
            Target::Coll(name) => {
                if d == Depth::Infinity {
                    return Err(Fail::cond(StatusCode::FORBIDDEN, false, "propfind-finite-depth", None));
                }
                let one = d == Depth::One;
                let (coll, items) = self
                    .with_tasks(name, move |c, coll| {
                        if !one {
                            return Ok(Vec::new());
                        }
                        let mut budget = Budget::default();
                        let mut out = Vec::new();
                        for o in dav::objects(c, coll.list.id).map_err(Fail::internal)? {
                            let it = item(o, data);
                            if !budget.spend(it.2.as_deref()) {
                                return Err(too_much());
                            }
                            out.push(it);
                        }
                        Ok(out)
                    })
                    .await?;
                responses.push(self.response(self.coll_href(&coll.name), &Kind::Tasks(&coll), &wanted));
                responses.extend(self.item_responses(&coll, &items, &wanted));
            }
            Target::Resource(coll, name) => {
                let n = name.clone();
                let (coll, it) = self
                    .with_tasks(coll, move |c, coll| {
                        let o = dav::find(c, coll.list.id, &n).map_err(Fail::internal)?.ok_or_else(Fail::not_found)?;
                        Ok(item(o, data))
                    })
                    .await?;
                responses.extend(self.item_responses(&coll, &[it], &wanted));
            }
            _ => return Err(Fail::not_found()),
        }
        Ok(multistatus(write_all(&responses, "")))
    }

    pub(super) async fn tasks_get(&self, coll: &str, name: &str, head: bool) -> Res {
        let n = name.to_string();
        let (_, o) = self.with_tasks(coll, move |c, coll| dav::find(c, coll.list.id, &n).map_err(Fail::internal)?.ok_or_else(Fail::not_found)).await?;
        let (len, etag) = (o.raw.len(), etag_of(&o.raw));
        let mut res = if head { StatusCode::OK.into_response() } else { (StatusCode::OK, o.raw).into_response() };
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

    /// A refusal of `rave_tasks::dav` as an answer (`coll`: for the href of
    /// the resource holding a UID).
    fn task_refusal(&self, coll: &str, r: Refused) -> Fail {
        match r {
            Refused::NotFound => Fail::not_found(),
            Refused::ReadOnly => Fail::read_only(),
            Refused::Precondition => Fail::new(StatusCode::PRECONDITION_FAILED),
            Refused::UidConflict(other) => Fail::cond(StatusCode::FORBIDDEN, true, "no-uid-conflict", Some(&self.res_href(coll, &other))),
            Refused::NotTodo => Fail::cond(StatusCode::FORBIDDEN, true, "supported-calendar-component", None),
            Refused::Invalid(_) => Fail::cond(StatusCode::FORBIDDEN, true, "valid-calendar-object-resource", None),
            Refused::Limit => Fail::new(StatusCode::INSUFFICIENT_STORAGE),
            Refused::Quota => Fail::cond(StatusCode::INSUFFICIENT_STORAGE, false, "quota-not-exceeded", None),
            Refused::Failed(e) => Fail::internal(e),
        }
    }

    pub(super) async fn tasks_put(&self, coll: &str, name: &str, req: Request) -> Res {
        // A name is written into the href of every multistatus: no control characters.
        if name.len() > 255 || name.starts_with('.') || name.chars().any(|c| c.is_control() || !ical_map::xml_char(c)) {
            return Err(Fail::new(StatusCode::FORBIDDEN));
        }
        let headers = req.headers().clone();
        let body = read_body(req.into_body(), ical_map::MAX_OBJECT_BYTES).await?;
        let invalid = || Fail::cond(StatusCode::FORBIDDEN, true, "valid-calendar-data", None);
        let sent = String::from_utf8(body).map_err(|_| invalid())?;
        // As for events: control characters would break the XML of every REPORT.
        let text = ical_map::xml_clean(&sent).into_owned();
        if crate::calendar::ical_edit::Ical::parse(&text).is_none() {
            return Err(invalid());
        }
        let matches = if_match(&headers);
        let none_match = header(&headers, "if-none-match").is_some_and(|v| v == "*");
        let n = name.to_string();
        let (_, written) = self
            .with_tasks(coll, move |c, coll| {
                let zone = vtodo::zone_or_utc(crate::db::calendar::saved_time_zone(c).as_deref());
                let ok = |cur: Option<&str>| check_preconditions(cur.map(etag_of).as_deref(), matches.as_deref(), none_match).is_ok();
                dav::put(c, &coll.list, &n, &text, zone, &ok).map_err(Fail::internal)
            })
            .await?;
        let w = written.map_err(|r| self.task_refusal(coll, r))?;
        self.after_task_write(w.wake, w.created, w.completed);
        let mut res = if w.created { StatusCode::CREATED } else { StatusCode::NO_CONTENT }.into_response();
        // A strong ETag only when the stored object is what was sent (else the client fetches it).
        if w.raw == sent
            && let Ok(v) = HeaderValue::from_str(&format!("\"{}\"", etag_of(&w.raw)))
        {
            res.headers_mut().insert(header::ETAG, v);
        }
        Ok(res)
    }

    pub(super) async fn tasks_delete(&self, coll: &str, name: &str, headers: &HeaderMap) -> Res {
        let matches = if_match(headers);
        let n = name.to_string();
        let (_, done) = self
            .with_tasks(coll, move |c, coll| {
                let ok = |cur: Option<&str>| check_preconditions(cur.map(etag_of).as_deref(), matches.as_deref(), false).is_ok();
                dav::delete(c, &coll.list, &n, &ok).map_err(Fail::internal)
            })
            .await?;
        let wake = done.map_err(|r| self.task_refusal(coll, r))?;
        self.after_task_write(wake, false, false);
        Ok(StatusCode::NO_CONTENT.into_response())
    }

    /// What a write from a client sets off besides the row: a shared board's
    /// writer woken, the usage counters the web's writes count too.
    fn after_task_write(&self, wake: bool, created: bool, completed: bool) {
        if wake {
            rave_tasks::shared::wake(&self.user_hash);
        }
        let stats = self.services.db_pool_manager.stats();
        if created {
            stats.bump(&self.user_hash, rave_db::internal_stats::Key::TasksCreated);
        }
        if completed {
            stats.bump(&self.user_hash, rave_db::internal_stats::Key::TasksCompleted);
        }
    }

    /// PROPPATCH of a task list: the name (Rave's own lists) and colour are
    /// kept, the order and other properties accepted without being kept.
    pub(super) async fn tasks_proppatch(&self, name: &str, req: Request) -> Res {
        let body = read_body(req.into_body(), MAX_XML).await?;
        let props = xml::proppatch(&body).map_err(|_| Fail::new(StatusCode::BAD_REQUEST))?;
        let (coll, ()) = self.with_tasks(name, |_, _| Ok(())).await?;
        let mut rename: Option<String> = None;
        let mut color: Option<&'static str> = None;
        let (mut ok, mut refused) = (Vec::new(), Vec::new());
        for p in &props {
            let n = &p.name;
            let verdict = match (n.ns.as_str(), n.local.as_str(), &p.value) {
                _ if !coll.list.can_write => false,
                ("DAV:", "displayname", Some(v)) if !coll.list.shared && !v.trim().is_empty() => {
                    rename = Some(v.clone());
                    true
                }
                (xml::APPLE, "calendar-color", Some(v)) => match super::collections::palette_color(v) {
                    Some(c) => {
                        color = Some(c);
                        true
                    }
                    None => false,
                },
                ("DAV:", _, _) => false,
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
        if rename.is_some() || color.is_some() {
            let list = coll.list.clone();
            crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, move |c| dav::set_list(c, &list, rename.as_deref(), color))
                .await
                .map_err(Fail::internal)?;
        }
        r.other.push(("HTTP/1.1 200 OK", ok));
        Ok(multistatus(write_all(&[r], "")))
    }

    pub(super) async fn tasks_report(&self, name: &str, req: Request) -> Res {
        let body = read_body(req.into_body(), MAX_XML).await?;
        let report = xml::report(&body).map_err(|e| match e {
            xml::BadXml::Invalid => Fail::new(StatusCode::BAD_REQUEST),
            xml::BadXml::UnsupportedFilter => Fail::cond(StatusCode::FORBIDDEN, true, "supported-filter", None),
        })?;
        match report {
            xml::Report::Multiget { props, hrefs } => self.tasks_multiget(name, props, hrefs).await,
            xml::Report::Query { props, filter } => self.tasks_query(name, props, filter).await,
            xml::Report::Sync { props, token, limit } => self.tasks_sync(name, props, token, limit).await,
            xml::Report::FreeBusy { .. } | xml::Report::Other => Err(Fail::cond(StatusCode::FORBIDDEN, false, "supported-report", None)),
        }
    }

    async fn tasks_multiget(&self, name: &str, props: Propfind, hrefs: Vec<String>) -> Res {
        let mine = |h: &str| -> Option<String> {
            let path = crate::webdav::path::local_path(h, &self.base)?;
            match target(path, &self.login)? {
                Target::Resource(c, n) if c == name => Some(n),
                _ => None,
            }
        };
        let wanted: Vec<(String, Option<String>)> = hrefs.iter().map(|h| (h.clone(), mine(h))).collect();
        let names: HashSet<String> = wanted.iter().filter_map(|(_, n)| n.clone()).collect();
        let data = wants_data(&props);
        let (coll, found) = self
            .with_tasks(name, move |c, coll| {
                let mut out: HashMap<String, Item> = HashMap::new();
                let mut budget = Budget::default();
                for o in dav::objects(c, coll.list.id).map_err(Fail::internal)?.into_iter().filter(|o| names.contains(&o.name)) {
                    let it = item(o, data);
                    if !budget.spend(it.2.as_deref()) {
                        return Err(too_much());
                    }
                    out.insert(it.0.clone(), it);
                }
                Ok(out)
            })
            .await?;
        let (mut items, mut missing, mut done) = (Vec::new(), String::new(), HashSet::new());
        for (href, n) in wanted {
            match n.as_ref().and_then(|n| found.get(n)) {
                Some(it) if done.insert(it.0.clone()) => items.push(it.clone()),
                Some(_) => {}
                None => missing.push_str(&status_response(&href, "404 Not Found")),
            }
        }
        Ok(multistatus(write_all(&self.item_responses(&coll, &items, &props), &missing)))
    }

    async fn tasks_query(&self, name: &str, props: Propfind, filter: xml::Filter) -> Res {
        let data = wants_data(&props);
        let (coll, items) = self
            .with_tasks(name, move |c, coll| {
                let zone = vtodo::zone_or_utc(crate::db::calendar::saved_time_zone(c).as_deref());
                let mut budget = Budget::default();
                let mut out = Vec::new();
                for o in dav::objects(c, coll.list.id).map_err(Fail::internal)? {
                    if !matches(&filter, &o, zone) {
                        continue;
                    }
                    let it = item(o, data);
                    if !budget.spend(it.2.as_deref()) {
                        return Err(too_much());
                    }
                    out.push(it);
                }
                Ok(out)
            })
            .await?;
        Ok(multistatus(write_all(&self.item_responses(&coll, &items, &props), "")))
    }

    /// sync-collection (RFC 6578) as for a calendar; a first sync with the
    /// objects over [`MAX_RESPONSE_BYTES`] is refused (the client lists
    /// ETags and fetches with multiget instead), a later one is cut with a
    /// token to go on from.
    async fn tasks_sync(&self, name: &str, props: Propfind, token: String, limit: Option<usize>) -> Res {
        let data = wants_data(&props);
        let given: Option<i64> = if token.is_empty() {
            None
        } else {
            let seq = token
                .strip_prefix(TOKEN_PREFIX)
                .and_then(|t| t.split_once('/'))
                .filter(|(c, _)| *c == name)
                .and_then(|(_, n)| n.parse::<i64>().ok())
                .filter(|n| *n >= 0);
            Some(seq.ok_or_else(|| Fail::cond(StatusCode::FORBIDDEN, false, "valid-sync-token", None))?)
        };
        let (coll, (items, gone, next, truncated)) = self
            .with_tasks(name, move |c, coll| {
                let top = coll.top();
                let all = dav::objects(c, coll.list.id).map_err(Fail::internal)?;
                let mut budget = Budget::default();
                let Some(since) = given else {
                    if limit.is_some_and(|l| l < all.len()) {
                        return Err(too_much());
                    }
                    let mut items = Vec::with_capacity(all.len());
                    for o in all {
                        let it = item(o, data);
                        if !budget.spend(it.2.as_deref()) {
                            return Err(too_much());
                        }
                        items.push(it);
                    }
                    return Ok((items, Vec::new(), top, false));
                };
                if since < coll.pruned || since > top {
                    return Err(Fail::cond(StatusCode::FORBIDDEN, false, "valid-sync-token", None));
                }
                let mut changes = store::changes_since(c, dav::log_key(coll.list.id), since).map_err(Fail::internal)?;
                let (mut next, mut truncated) = (top, false);
                if let Some(l) = limit.filter(|l| *l < changes.len()) {
                    changes.truncate(l.max(1));
                    next = changes.last().map_or(since, |(_, s)| *s);
                    truncated = true;
                }
                let mut by_name: HashMap<String, dav::Object> = all.into_iter().map(|o| (o.name.clone(), o)).collect();
                let (mut items, mut gone) = (Vec::new(), Vec::new());
                let mut last = since;
                for (href, seq) in changes {
                    match by_name.remove(&href) {
                        Some(o) => {
                            let it = item(o, data);
                            // Past the budget: cut here, the rest from the next request (one object at least).
                            if !budget.spend(it.2.as_deref()) && !(items.is_empty() && gone.is_empty()) {
                                next = last;
                                truncated = true;
                                break;
                            }
                            items.push(it);
                        }
                        None => gone.push(href),
                    }
                    last = seq;
                }
                Ok((items, gone, next, truncated))
            })
            .await?;
        let mut extra = String::new();
        for g in gone {
            extra.push_str(&status_response(&self.res_href(&coll.name, &g), "404 Not Found"));
        }
        if truncated {
            extra.push_str(&format!(
                "<D:response><D:href>{}</D:href><D:status>HTTP/1.1 507 Insufficient Storage</D:status><D:error><D:number-of-matches-within-limits/></D:error></D:response>",
                escape(&self.coll_href(&coll.name))
            ));
        }
        extra.push_str(&format!("<D:sync-token>{}</D:sync-token>", escape(&format!("{TOKEN_PREFIX}{}/{next}", coll.name))));
        Ok(multistatus(write_all(&self.item_responses(&coll, &items, &props), &extra)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_list_names() {
        assert_eq!(list_id("tasks~12"), Some(12));
        assert_eq!((list_id("tasks~0"), list_id("tasks~x"), list_id("tasks~-1"), list_id("12")), (None, None, None, None));
        assert!(is_tasks("tasks~3") && !is_tasks("abc"));
        assert!(!super::super::collections::new_coll_name_ok("tasks~3"), "no calendar is named like a task list");
        assert_eq!(etag_of("a"), etag_of("a"));
        assert_ne!(etag_of("a"), etag_of("b"));
    }
}
