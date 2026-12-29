//! The REPORTs of a calendar collection: calendar-multiget, calendar-query,
//! sync-collection (and free-busy-query, answered by the free/busy module).

use std::collections::HashSet;

use super::*;
use crate::webdav::xml::Propfind;

impl Ctx {
    pub(super) async fn report(&self, name: &str, req: Request) -> Res {
        let body = read_body(req.into_body(), MAX_XML).await?;
        let report = xml::report(&body).map_err(|e| match e {
            xml::BadXml::Invalid => Fail::new(StatusCode::BAD_REQUEST),
            xml::BadXml::UnsupportedFilter => Fail::cond(StatusCode::FORBIDDEN, true, "supported-filter", None),
        })?;
        // The hidden free/busy collection answers this one report only.
        if name.starts_with(FREEBUSY) && !matches!(report, xml::Report::FreeBusy { .. }) {
            return Err(Fail::cond(StatusCode::FORBIDDEN, false, "supported-report", None));
        }
        match report {
            xml::Report::FreeBusy { start, end } => self.free_busy(name, start, end).await,
            xml::Report::Multiget { props, hrefs } => self.multiget(name, props, hrefs).await,
            xml::Report::Query { props, filter } => self.query(name, props, filter).await,
            xml::Report::Sync { props, token, limit } => self.sync(name, props, token, limit).await,
            xml::Report::Other => Err(Fail::cond(StatusCode::FORBIDDEN, false, "supported-report", None)),
        }
    }

    fn resource_responses(&self, coll: &Coll, items: &[(store::Resource, Option<String>)], props: &Propfind) -> Vec<wx::Response> {
        items
            .iter()
            .map(|(r, body)| self.response(self.res_href(&coll.name, &r.name), &Kind::Resource { etag: &r.etag, data: body.as_deref() }, props))
            .collect()
    }

    async fn multiget(&self, name: &str, props: Propfind, hrefs: Vec<String>) -> Res {
        // Each href as the resource name it names in this collection (else 404).
        let mine = |h: &str| -> Option<String> {
            let path = crate::webdav::path::local_path(h, &self.base)?;
            match target(path, &self.login)? {
                Target::Resource(c, n) if c == name => Some(n),
                _ => None,
            }
        };
        let wanted: Vec<(String, Option<String>)> = hrefs.iter().map(|h| (h.clone(), mine(h))).collect();
        let names: Vec<String> = wanted.iter().filter_map(|(_, n)| n.clone()).collect();
        let data = wants_data(&props);
        let (coll, found) = self
            .with_coll(name, move |c, coll| {
                let by_name: HashMap<String, store::Resource> = store::list(c, coll.cal_id).map_err(Fail::internal)?.into_iter().map(|r| (r.name.clone(), r)).collect();
                let mut out = HashMap::new();
                let mut budget = Budget::default();
                for n in names {
                    if let Some(r) = by_name.get(&n)
                        && !out.contains_key(&n)
                    {
                        let body = if data { render(c, coll, &r.master_id)? } else { None };
                        if !budget.spend(body.as_deref()) {
                            return Err(too_much());
                        }
                        out.insert(n, (r.clone(), body));
                    }
                }
                Ok(out)
            })
            .await?;
        let mut responses = Vec::new();
        let mut missing = String::new();
        let mut done: HashSet<String> = HashSet::new();
        for (href, n) in wanted {
            match n.as_ref().and_then(|n| found.get(n)) {
                Some((r, body)) if done.insert(r.name.clone()) => {
                    responses.push(self.response(self.res_href(&coll.name, &r.name), &Kind::Resource { etag: &r.etag, data: body.as_deref() }, &props));
                }
                Some(_) => {}
                None => missing.push_str(&status_response(&href, "404 Not Found")),
            }
        }
        Ok(multistatus(write_all(&responses, &missing)))
    }

    async fn query(&self, name: &str, props: Propfind, filter: xml::Filter) -> Res {
        let data = wants_data(&props);
        let (coll, items) = self
            .with_coll(name, move |c, coll| {
                // Tasks are in the task lists' collections.
                if filter.nothing || filter.comp == xml::Comp::Todo {
                    return Ok(Vec::new());
                }
                let in_range = match filter.range {
                    None => None,
                    Some((start, end)) => {
                        let (lo, hi) = query_window(start, end);
                        let deadline = std::time::Instant::now() + range::MAX_QUERY_TIME;
                        Some(range::masters_in(c, coll.cal_id, &lo, &hi, deadline).map_err(Fail::internal)?)
                    }
                };
                let mut out = Vec::new();
                let mut budget = Budget::default();
                for r in store::list(c, coll.cal_id).map_err(Fail::internal)? {
                    if in_range.as_ref().is_some_and(|s| !s.contains(&r.master_id)) || filter.uid.as_ref().is_some_and(|u| !u.matches(&r.uid)) {
                        continue;
                    }
                    let body = if data { render(c, coll, &r.master_id)? } else { None };
                    if !budget.spend(body.as_deref()) {
                        return Err(too_much());
                    }
                    out.push((r, body));
                }
                Ok(out)
            })
            .await?;
        Ok(multistatus(write_all(&self.resource_responses(&coll, &items, &props), "")))
    }

    async fn sync(&self, name: &str, props: Propfind, token: String, limit: Option<usize>) -> Res {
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
            .with_coll(name, move |c, coll| {
                let top = coll.ctag.max(coll.pruned);
                let all = store::list(c, coll.cal_id).map_err(Fail::internal)?;
                let mut budget = Budget::default();
                let Some(since) = given else {
                    if limit.is_some_and(|l| l < all.len()) {
                        return Err(Fail::cond(StatusCode::INSUFFICIENT_STORAGE, false, "number-of-matches-within-limits", None));
                    }
                    if !data {
                        return Ok((all.into_iter().map(|r| (r, None)).collect(), Vec::new(), top, false));
                    }
                    return first_sync(c, coll, all, top).map(|(items, next)| (items, Vec::new(), next, next != top));
                };
                if since < coll.pruned || since > top {
                    return Err(Fail::cond(StatusCode::FORBIDDEN, false, "valid-sync-token", None));
                }
                let mut changes = store::changes_since(c, coll.cal_id, since).map_err(Fail::internal)?;
                let mut next = top;
                let mut truncated = false;
                if let Some(l) = limit.filter(|l| *l < changes.len()) {
                    changes.truncate(l.max(1));
                    next = changes.last().map_or(since, |(_, s)| *s);
                    truncated = true;
                }
                let by_name: HashMap<String, store::Resource> = all.into_iter().map(|r| (r.name.clone(), r)).collect();
                let (mut items, mut gone) = (Vec::new(), Vec::new());
                let mut last = since;
                for (href, seq) in changes {
                    match by_name.get(&href) {
                        Some(r) => {
                            let body = if data { render(c, coll, &r.master_id)? } else { None };
                            // Past the budget: cut here, the rest from the next request (one object at least).
                            if !budget.spend(body.as_deref()) && !(items.is_empty() && gone.is_empty()) {
                                next = last;
                                truncated = true;
                                break;
                            }
                            items.push((r.clone(), body));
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
        Ok(multistatus(write_all(&self.resource_responses(&coll, &items, &props), &extra)))
    }
}

/// The stored-time strings a query's time-range is looked for in. Stored
/// times are compared as text, floating ones on the owner's clock: a day
/// either side, never too few. An open end is the last year an event may
/// be stored in (the search stops at a series' first occurrence, so a wide
/// range costs no more than a narrow one); an open start the first.
fn query_window(start: Option<chrono::NaiveDateTime>, end: Option<chrono::NaiveDateTime>) -> (String, String) {
    let fmt = |t: chrono::NaiveDateTime| t.format("%Y-%m-%dT%H:%M:%S").to_string();
    let (first, last) = ("1900-01-01T00:00:00", "2200-12-31T23:59:59");
    let lo = start.map_or(first.to_string(), |s| fmt(s - chrono::Duration::days(1)).max(first.to_string()));
    let hi = end.map_or(last.to_string(), |e| fmt(e + chrono::Duration::days(1)).min(last.to_string()));
    (lo, hi)
}

/// Resources with their objects (`None`: not asked for).
type Items = Vec<(store::Resource, Option<String>)>;

/// The first sync-collection of a calendar with calendar data: everything,
/// or, past [`MAX_RESPONSE_BYTES`], the resources in the order of their last
/// change up to a change to go on from (a token there gives the rest as
/// changes after it). Resources whose changes were pruned from the log
/// share the oldest token and come whole, or the answer is refused (507;
/// the client lists ETags and fetches with multiget instead). Returns the
/// resources and the token's change.
fn first_sync(c: &Connection, coll: &Coll, all: Vec<store::Resource>, top: i64) -> Result<(Items, i64), Fail> {
    let logged: HashMap<String, i64> = store::changes_since(c, coll.cal_id, coll.pruned).map_err(Fail::internal)?.into_iter().collect();
    let mut keyed: Vec<(i64, store::Resource)> = all.into_iter().map(|r| (logged.get(&r.name).copied().unwrap_or(coll.pruned), r)).collect();
    keyed.sort_by_key(|(k, _)| *k);
    let mut budget = Budget::default();
    let mut items = Vec::with_capacity(keyed.len());
    // Where the last run of resources with the same change starts: a cut can only go there.
    let mut boundary = 0;
    for (i, (key, r)) in keyed.iter().enumerate() {
        if i > 0 && *key != keyed[i - 1].0 {
            boundary = i;
        }
        let body = render(c, coll, &r.master_id)?;
        if !budget.spend(body.as_deref()) {
            if boundary == 0 {
                return Err(too_much());
            }
            items.truncate(boundary);
            return Ok((items, keyed[boundary - 1].0));
        }
        items.push((r.clone(), body));
    }
    Ok((items, top))
}
