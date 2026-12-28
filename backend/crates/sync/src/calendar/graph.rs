//! Microsoft Graph (v1.0) calendar API for Outlook.com and Microsoft 365
//! calendars: the requests Rave makes and how Graph's JSON becomes Rave's
//! events. The accounts, sync and writes are in `graph_accounts`.
//!
//! - Every request asks for UTC times (`Prefer: outlook.timezone="UTC"`),
//!   immutable ids (`Prefer: IdType="ImmutableId"`, so ids survive moves
//!   between folders) and plain-text bodies.
//! - Server-supplied links (`@odata.nextLink`, `@odata.deltaLink`) are
//!   followed only on the API's own origin and path ([`GraphClient::pinned`]):
//!   the bearer token never goes anywhere else. No redirects are followed.
//! - 429 and 503 carry `Retry-After`, kept for the scheduler; 410 and the
//!   `syncStateNotFound` family mean "start the delta round again".
//! - Answers are read up to [`MAX_BODY`].
//! - Recurrence: Graph's `patternedRecurrence` ↔ the RRULE subset Rave's
//!   form makes. Rules Graph cannot express are refused with the reason.

use std::time::Duration;

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Utc};
use chrono_tz::Tz;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// Where the API lives.
pub const GRAPH_BASE: &str = "https://graph.microsoft.com/v1.0";
/// Largest answer read.
pub const MAX_BODY: usize = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);
/// Pages asked for at once.
const PAGE_SIZE: u32 = 200;

/// Why a Graph request failed.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphError {
    /// 401: the token was refused.
    Auth,
    /// The delta round is no longer known (410, `syncStateNotFound`, ...).
    Gone,
    /// 429 / 503, with the seconds Graph asked to wait.
    RateLimited(Option<u64>),
    NotFound,
    /// 403, with Graph's error code.
    Forbidden(String),
    /// 400 and the like, with Graph's message.
    BadRequest(String),
    /// A link to somewhere else than the API.
    Origin,
    TooLarge,
    /// Anything else (network, 5xx, unreadable answer).
    Transient(String),
}

impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GraphError::Auth => write!(f, "token refused"),
            GraphError::Gone => write!(f, "sync state gone"),
            GraphError::RateLimited(s) => write!(f, "rate limited ({s:?} s)"),
            GraphError::NotFound => write!(f, "not found"),
            GraphError::Forbidden(c) => write!(f, "forbidden ({c})"),
            GraphError::BadRequest(m) => write!(f, "refused ({m})"),
            GraphError::Origin => write!(f, "link to another origin"),
            GraphError::TooLarge => write!(f, "answer too large"),
            GraphError::Transient(m) => write!(f, "{m}"),
        }
    }
}

/// A calendar from `/me/calendars`.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteCalendar {
    pub id: String,
    pub name: String,
    pub hex_color: Option<String>,
    pub can_edit: bool,
    pub is_default: bool,
    pub owner: Option<String>,
}

/// One page of a list or delta round.
#[derive(Debug, Default)]
pub struct Page {
    pub items: Vec<Value>,
    pub next: Option<String>,
    pub delta: Option<String>,
}

/// The client: one HTTP client and the API's base URL (another one in tests).
pub struct GraphClient {
    http: reqwest::Client,
    base: url::Url,
}

impl GraphClient {
    pub fn new(base: &str) -> Result<Self, String> {
        let base = url::Url::parse(base.trim_end_matches('/')).map_err(|e| e.to_string())?;
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(GraphClient { http, base })
    }

    /// `<base>/<segments...>`, each segment percent-encoded (ids hold `/`, `+`, `=`).
    pub fn url(&self, segments: &[&str]) -> url::Url {
        let mut u = self.base.clone();
        if let Ok(mut p) = u.path_segments_mut() {
            p.pop_if_empty();
            for s in segments {
                p.push(s);
            }
        }
        u
    }

    /// A link Graph handed out, if it points at the API itself (same scheme,
    /// host, port and version path); anything else is refused unfetched.
    pub fn pinned(&self, link: &str) -> Result<url::Url, GraphError> {
        let u = url::Url::parse(link).map_err(|_| GraphError::Origin)?;
        let same = u.scheme() == self.base.scheme()
            && u.host_str().map(str::to_ascii_lowercase) == self.base.host_str().map(str::to_ascii_lowercase)
            && u.port_or_known_default() == self.base.port_or_known_default()
            && u.username().is_empty()
            && u.password().is_none()
            && u.path().starts_with(&format!("{}/", self.base.path().trim_end_matches('/')));
        if same { Ok(u) } else { Err(GraphError::Origin) }
    }

    /// The calendarView delta round of a calendar (`None`: the default
    /// calendar, `/me/calendarView/delta`, the documented path) over `[start, end)`.
    pub fn delta_url(&self, calendar: Option<&str>, start: DateTime<Utc>, end: DateTime<Utc>) -> url::Url {
        let mut u = match calendar {
            None => self.url(&["me", "calendarView", "delta"]),
            Some(id) => self.url(&["me", "calendars", id, "calendarView", "delta"]),
        };
        u.query_pairs_mut().append_pair("startDateTime", &iso(start)).append_pair("endDateTime", &iso(end));
        u
    }

    /// A calendar's events over `[start, end)` in full (no delta).
    pub fn view_url(&self, calendar: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> url::Url {
        let mut u = self.url(&["me", "calendars", calendar, "calendarView"]);
        u.query_pairs_mut()
            .append_pair("startDateTime", &iso(start))
            .append_pair("endDateTime", &iso(end))
            .append_pair("$top", &PAGE_SIZE.to_string());
        u
    }

    async fn request(&self, token: &str, method: reqwest::Method, url: url::Url, body: Option<&Value>) -> Result<Option<Value>, GraphError> {
        let mut req = self
            .http
            .request(method, url)
            .bearer_auth(token)
            .header("Prefer", "outlook.timezone=\"UTC\"")
            .header("Prefer", "IdType=\"ImmutableId\"")
            .header("Prefer", "outlook.body-content-type=\"text\"")
            .header("Prefer", format!("odata.maxpagesize={PAGE_SIZE}"))
            .header("Accept", "application/json");
        if let Some(b) = body {
            req = req.header("Content-Type", "application/json").body(b.to_string());
        }
        let mut resp = req.send().await.map_err(|e| GraphError::Transient(e.without_url().to_string()))?;
        let status = resp.status();
        let retry_after = resp.headers().get("Retry-After").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| GraphError::Transient(e.without_url().to_string()))? {
            if bytes.len() + chunk.len() > MAX_BODY {
                return Err(GraphError::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        let json: Option<Value> = if bytes.is_empty() { None } else { serde_json::from_slice(&bytes).ok() };
        if status.is_success() {
            if !bytes.is_empty() && json.is_none() {
                return Err(GraphError::Transient("unreadable answer".into()));
            }
            return Ok(json);
        }
        let err = |k: &str| json.as_ref().and_then(|j| j.pointer(&format!("/error/{k}"))).and_then(Value::as_str).unwrap_or_default().to_string();
        let code = err("code");
        let lower = code.to_ascii_lowercase();
        Err(match status.as_u16() {
            401 => GraphError::Auth,
            410 => GraphError::Gone,
            _ if lower.contains("syncstate") || lower.contains("resyncrequired") => GraphError::Gone,
            403 => GraphError::Forbidden(code),
            404 => GraphError::NotFound,
            429 | 503 => GraphError::RateLimited(retry_after),
            400..=499 => GraphError::BadRequest(clip(&format!("{code}: {}", err("message")), 300)),
            s => GraphError::Transient(format!("HTTP {s}")),
        })
    }

    /// One page at `url` (a pinned link or one built here).
    pub async fn page(&self, token: &str, url: url::Url) -> Result<Page, GraphError> {
        let v = self.request(token, reqwest::Method::GET, url, None).await?.unwrap_or(Value::Null);
        let items = v.get("value").and_then(Value::as_array).cloned().unwrap_or_default();
        let link = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Ok(Page { items, next: link("@odata.nextLink"), delta: link("@odata.deltaLink") })
    }

    /// The user's calendars.
    pub async fn list_calendars(&self, token: &str) -> Result<Vec<RemoteCalendar>, GraphError> {
        let mut url = self.url(&["me", "calendars"]);
        let mut out = Vec::new();
        for _ in 0..20 {
            let page = self.page(token, url).await?;
            out.extend(page.items.iter().filter_map(calendar_of));
            match page.next {
                Some(n) => url = self.pinned(&n)?,
                None => return Ok(out),
            }
        }
        Ok(out)
    }

    pub async fn get_event(&self, token: &str, id: &str) -> Result<Option<Value>, GraphError> {
        match self.request(token, reqwest::Method::GET, self.url(&["me", "events", id]), None).await {
            Ok(v) => Ok(v),
            Err(GraphError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn create_event(&self, token: &str, calendar: &str, body: &Value) -> Result<Value, GraphError> {
        self.request(token, reqwest::Method::POST, self.url(&["me", "calendars", calendar, "events"]), Some(body))
            .await
            .map(|v| v.unwrap_or(Value::Null))
    }

    /// PATCH with exactly the fields given.
    pub async fn patch_event(&self, token: &str, id: &str, body: &Value) -> Result<Value, GraphError> {
        self.request(token, reqwest::Method::PATCH, self.url(&["me", "events", id]), Some(body)).await.map(|v| v.unwrap_or(Value::Null))
    }

    /// Delete; already gone counts as done.
    pub async fn delete_event(&self, token: &str, id: &str) -> Result<(), GraphError> {
        match self.request(token, reqwest::Method::DELETE, self.url(&["me", "events", id]), None).await {
            Ok(_) | Err(GraphError::NotFound) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Answer an invitation (`accept`, `tentativelyAccept`, `decline`), the organizer told.
    pub async fn respond(&self, token: &str, id: &str, action: &str) -> Result<(), GraphError> {
        self.request(token, reqwest::Method::POST, self.url(&["me", "events", id, action]), Some(&json!({ "sendResponse": true })))
            .await
            .map(|_| ())
    }
}

fn iso(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn clip(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn calendar_of(v: &Value) -> Option<RemoteCalendar> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Some(RemoteCalendar {
        id: s("id")?,
        name: clip(&s("name").unwrap_or_default(), 200),
        hex_color: s("hexColor").filter(|c| c.len() == 7 && c.starts_with('#')),
        can_edit: v.get("canEdit").and_then(Value::as_bool).unwrap_or(false),
        is_default: v.get("isDefaultCalendar").and_then(Value::as_bool).unwrap_or(false),
        owner: v.pointer("/owner/address").and_then(Value::as_str).map(|a| a.to_lowercase()),
    })
}

/// The `cal_events.event_id` of a Graph event: a hash of its id (Graph ids
/// are long and hold `/`, `+` and `=`, which do not belong in Rave's URLs).
pub fn event_key(graph_id: &str) -> String {
    let h: String = Sha256::digest(graph_id.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("g{h}")
}

// ---------------------------------------------------------------------------
// Graph event → row
// ---------------------------------------------------------------------------

/// A Graph event as Rave stores it (`cal_events`).
#[derive(Debug, Clone, PartialEq)]
pub struct Mapped {
    pub graph_id: String,
    pub key: String,
    pub ical_uid: Option<String>,
    pub summary: String,
    pub description: String,
    pub location: String,
    /// RFC 3339 UTC, or `YYYY-MM-DD` for all-day events (end: the day after).
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub status: String,
    pub organizer: String,
    pub attendees: Vec<String>,
    pub meeting_url: Option<String>,
    pub html_link: Option<String>,
    /// JSON minutes: `[15]`, or `[]` when the reminder is off.
    pub reminders: String,
    pub guest_copy: bool,
    pub my_response: Option<String>,
    pub series_master_id: Option<String>,
    pub event_type: String,
    /// The occurrence's original start (UTC), for occurrences and exceptions.
    pub recurrence_id: Option<String>,
    pub rrule: Option<String>,
}

/// Fields an occurrence may come without in a delta round: taken from its master.
const NOT_INHERITED: [&str; 8] = ["id", "type", "start", "end", "seriesMasterId", "originalStart", "recurrence", "@removed"];

/// An occurrence with what it lacks taken from its series master.
pub fn inherit(occurrence: &Value, master: Option<&Value>) -> Value {
    let (Some(Value::Object(m)), Value::Object(o)) = (master, occurrence) else { return occurrence.clone() };
    let mut out: Map<String, Value> = o.clone();
    for (k, v) in m {
        if NOT_INHERITED.contains(&k.as_str()) || k.starts_with("@odata") {
            continue;
        }
        if out.get(k).is_none_or(Value::is_null) {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

/// A Graph `dateTimeTimeZone` as a UTC instant (UTC is what Rave asks for;
/// another zone is read through the Windows/IANA table).
pub fn instant_of(v: &Value) -> Option<DateTime<Utc>> {
    let dt = v.get("dateTime")?.as_str()?;
    let wall = NaiveDateTime::parse_from_str(dt.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    let zone = v.get("timeZone").and_then(Value::as_str).unwrap_or("UTC");
    if zone.eq_ignore_ascii_case("UTC") || zone.is_empty() {
        return Some(wall.and_utc());
    }
    super::tz::to_utc(super::tz::resolve_tzid(zone).unwrap_or(chrono_tz::UTC), wall)
}

fn date_of(v: &Value) -> Option<NaiveDate> {
    let dt = v.get("dateTime")?.as_str()?;
    NaiveDate::parse_from_str(dt.get(..10)?, "%Y-%m-%d").ok()
}

fn https_link(v: Option<&str>) -> Option<String> {
    v.and_then(|u| super::safe_link(u, false)).filter(|u| u.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")))
}

/// The user's answer in Graph's words → Rave's.
fn response_of(r: &str) -> &'static str {
    match r {
        "accepted" => "accepted",
        "tentativelyAccepted" => "tentative",
        "declined" => "declined",
        _ => "needsAction",
    }
}

/// Map an event (already merged with its master by [`inherit`]); `rule` is
/// its series' RRULE when known. `None` for what is not an event (no id or
/// times) and for series masters (stored apart).
pub fn map_event(v: &Value, rule: Option<&str>) -> Option<Mapped> {
    let s = |p: &str| v.pointer(p).and_then(Value::as_str).map(str::to_string);
    let graph_id = s("/id")?;
    let event_type = s("/type").unwrap_or_else(|| "singleInstance".into());
    if event_type == "seriesMaster" {
        return None;
    }
    let all_day = v.get("isAllDay").and_then(Value::as_bool).unwrap_or(false);
    let (start, end) = if all_day {
        let a = date_of(v.get("start")?)?;
        let b = date_of(v.get("end")?).unwrap_or(a).max(a.succ_opt()?);
        (a.format("%Y-%m-%d").to_string(), b.format("%Y-%m-%d").to_string())
    } else {
        let a = instant_of(v.get("start")?)?;
        let b = instant_of(v.get("end")?).unwrap_or(a).max(a);
        (iso(a), iso(b))
    };
    let status = if v.get("isCancelled").and_then(Value::as_bool).unwrap_or(false) {
        "cancelled"
    } else if s("/showAs").as_deref() == Some("tentative") {
        "tentative"
    } else {
        "confirmed"
    };
    let attendees: Vec<String> = v
        .get("attendees")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.pointer("/emailAddress/address").and_then(Value::as_str))
                .filter(|a| a.contains('@'))
                .map(|a| a.trim().to_lowercase())
                .take(500)
                .collect()
        })
        .unwrap_or_default();
    let organizer = s("/organizer/emailAddress/address").unwrap_or_default().to_lowercase();
    let is_organizer = v.get("isOrganizer").and_then(Value::as_bool).unwrap_or(true);
    let reminders = if v.get("isReminderOn").and_then(Value::as_bool).unwrap_or(false) {
        let m = v.get("reminderMinutesBeforeStart").and_then(Value::as_i64).unwrap_or(15).clamp(0, 28 * 24 * 60);
        format!("[{m}]")
    } else {
        "[]".to_string()
    };
    let description = s("/body/content").filter(|_| s("/body/contentType").as_deref() != Some("html")).or_else(|| s("/bodyPreview")).unwrap_or_default();
    let recurrence_id = s("/originalStart").and_then(|o| DateTime::parse_from_rfc3339(&o).ok()).map(|t| iso(t.with_timezone(&Utc)));
    let series = s("/seriesMasterId").filter(|_| event_type == "occurrence" || event_type == "exception");
    Some(Mapped {
        key: event_key(&graph_id),
        graph_id,
        ical_uid: s("/iCalUId").filter(|u| !u.is_empty()),
        summary: clip(&s("/subject").unwrap_or_default(), 1000),
        description: description.chars().take(100_000).collect(),
        location: clip(&s("/location/displayName").unwrap_or_default(), 1000),
        start,
        end,
        all_day,
        status: status.into(),
        organizer,
        meeting_url: https_link(v.pointer("/onlineMeeting/joinUrl").and_then(Value::as_str))
            .or_else(|| https_link(v.get("onlineMeetingUrl").and_then(Value::as_str))),
        html_link: https_link(v.get("webLink").and_then(Value::as_str)),
        reminders,
        guest_copy: !is_organizer,
        my_response: (!is_organizer).then(|| response_of(&s("/responseStatus/response").unwrap_or_default()).to_string()),
        rrule: series.as_ref().and(rule.map(str::to_string)),
        series_master_id: series,
        recurrence_id: recurrence_id.filter(|_| event_type != "singleInstance"),
        event_type,
        attendees,
    })
}

// ---------------------------------------------------------------------------
// Recurrence
// ---------------------------------------------------------------------------

const DAYS: [(&str, &str); 7] =
    [("MO", "monday"), ("TU", "tuesday"), ("WE", "wednesday"), ("TH", "thursday"), ("FR", "friday"), ("SA", "saturday"), ("SU", "sunday")];
const INDEXES: [(i32, &str); 5] = [(1, "first"), (2, "second"), (3, "third"), (4, "fourth"), (-1, "last")];

fn graph_day(ical: &str) -> Option<&'static str> {
    DAYS.iter().find(|(i, _)| *i == ical).map(|(_, g)| *g)
}

fn ical_day(graph: &str) -> Option<&'static str> {
    DAYS.iter().find(|(_, g)| g.eq_ignore_ascii_case(graph)).map(|(i, _)| *i)
}

/// The weekday of a date as Graph names it.
pub fn weekday_name(d: NaiveDate) -> &'static str {
    DAYS[d.weekday().num_days_from_monday() as usize].1
}

/// A Graph `patternedRecurrence` as an RRULE value, or `None` when it is
/// none or reads as nothing Rave's form makes.
pub fn recurrence_to_rule(rec: &Value) -> Option<String> {
    let p = rec.get("pattern")?;
    let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or_default();
    let n = |k: &str| p.get(k).and_then(Value::as_i64).unwrap_or(0);
    let days: Vec<&str> = p.get("daysOfWeek").and_then(Value::as_array).map(|a| a.iter().filter_map(|d| d.as_str().and_then(ical_day)).collect()).unwrap_or_default();
    let index = INDEXES.iter().find(|(_, name)| *name == s("index")).map_or(1, |(i, _)| *i);
    let mut parts: Vec<String> = Vec::new();
    match s("type") {
        "daily" => parts.push("FREQ=DAILY".into()),
        "weekly" => {
            parts.push("FREQ=WEEKLY".into());
            if !days.is_empty() {
                parts.push(format!("BYDAY={}", days.join(",")));
            }
            if let Some(w) = ical_day(s("firstDayOfWeek")).filter(|w| *w != "MO") {
                parts.push(format!("WKST={w}"));
            }
        }
        "absoluteMonthly" => parts.extend(["FREQ=MONTHLY".to_string(), format!("BYMONTHDAY={}", n("dayOfMonth"))]),
        "relativeMonthly" => {
            parts.push("FREQ=MONTHLY".into());
            match days.as_slice() {
                [one] => parts.push(format!("BYDAY={index}{one}")),
                [] => return None,
                many => parts.extend([format!("BYDAY={}", many.join(",")), format!("BYSETPOS={index}")]),
            }
        }
        "absoluteYearly" => parts.extend(["FREQ=YEARLY".to_string(), format!("BYMONTH={}", n("month")), format!("BYMONTHDAY={}", n("dayOfMonth"))]),
        "relativeYearly" => {
            parts.extend(["FREQ=YEARLY".to_string(), format!("BYMONTH={}", n("month"))]);
            match days.as_slice() {
                [one] => parts.push(format!("BYDAY={index}{one}")),
                [] => return None,
                many => parts.extend([format!("BYDAY={}", many.join(",")), format!("BYSETPOS={index}")]),
            }
        }
        _ => return None,
    }
    if n("interval") > 1 {
        parts.push(format!("INTERVAL={}", n("interval")));
    }
    let r = rec.get("range");
    let rs = |k: &str| r.and_then(|r| r.get(k)).and_then(Value::as_str).unwrap_or_default();
    match rs("type") {
        "endDate" => {
            let d = NaiveDate::parse_from_str(rs("endDate"), "%Y-%m-%d").ok()?;
            parts.push(format!("UNTIL={}", d.format("%Y%m%d")));
        }
        "numbered" => {
            let c = r.and_then(|r| r.get("numberOfOccurrences")).and_then(Value::as_i64).unwrap_or(0);
            if c > 0 {
                parts.push(format!("COUNT={c}"));
            }
        }
        _ => {}
    }
    crate::db::calendar_series::validate_rule(&parts.join(";")).ok()
}

/// The `range` part of a recurrence from a rule's COUNT / UNTIL.
fn range_of(rule: &str, start: NaiveDate, zone_name: &str, zone: Tz) -> Result<Value, String> {
    use crate::db::calendar_series::rule_part;
    if let Some(c) = rule_part(rule, "COUNT") {
        let c: u32 = c.parse().map_err(|_| "COUNT is not a number".to_string())?;
        return Ok(json!({ "type": "numbered", "startDate": start.to_string(), "numberOfOccurrences": c, "recurrenceTimeZone": zone_name }));
    }
    if let Some(u) = rule_part(rule, "UNTIL") {
        let day = NaiveDate::parse_from_str(u.get(..8).unwrap_or_default(), "%Y%m%d").map_err(|_| format!("UNTIL is not a date: {u}"))?;
        // A UTC UNTIL ends on the user's day of that instant.
        let day = match (u.len(), NaiveDateTime::parse_from_str(u.trim_end_matches('Z'), "%Y%m%dT%H%M%S")) {
            (16, Ok(t)) => t.and_utc().with_timezone(&zone).date_naive(),
            _ => day,
        };
        return Ok(json!({ "type": "endDate", "startDate": start.to_string(), "endDate": day.to_string(), "recurrenceTimeZone": zone_name }));
    }
    Ok(json!({ "type": "noEnd", "startDate": start.to_string(), "recurrenceTimeZone": zone_name }))
}

/// An RRULE value (checked with `validate_rule`) as a Graph
/// `patternedRecurrence` starting on `start` (the first occurrence's day in
/// `zone`). Rules Graph cannot express are refused with the reason.
pub fn rule_to_recurrence(rule: &str, start: NaiveDate, zone_name: &str, zone: Tz) -> Result<Value, String> {
    use crate::db::calendar_series::rule_part;
    let rule = crate::db::calendar_series::validate_rule(rule)?;
    let known = ["FREQ", "INTERVAL", "COUNT", "UNTIL", "BYDAY", "BYMONTHDAY", "BYMONTH", "BYSETPOS", "WKST"];
    if let Some(k) = rule.split(';').filter_map(|p| p.split_once('=')).map(|(k, _)| k).find(|k| !known.contains(k)) {
        return Err(format!("Outlook calendars cannot repeat by {k}"));
    }
    let interval: u32 = rule_part(&rule, "INTERVAL").and_then(|i| i.parse().ok()).unwrap_or(1);
    let byday: Vec<&str> = rule_part(&rule, "BYDAY").map(|d| d.split(',').collect()).unwrap_or_default();
    let monthdays: Vec<&str> = rule_part(&rule, "BYMONTHDAY").map(|d| d.split(',').collect()).unwrap_or_default();
    let months: Vec<&str> = rule_part(&rule, "BYMONTH").map(|d| d.split(',').collect()).unwrap_or_default();
    let setpos: Option<i32> = rule_part(&rule, "BYSETPOS").and_then(|p| p.parse().ok());
    let wkst = rule_part(&rule, "WKST").and_then(graph_day).unwrap_or("monday");
    // (ordinal, day) of each BYDAY entry.
    let split_day = |d: &str| -> (Option<i32>, String) {
        let day = d.trim_start_matches(['+', '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']).to_string();
        let n = &d[..d.len() - day.len()];
        (if n.is_empty() { None } else { n.trim_start_matches('+').parse().ok() }, day)
    };
    let days = || -> Result<Vec<&'static str>, String> {
        byday
            .iter()
            .map(|d| {
                let (n, day) = split_day(d);
                if n.is_some() {
                    return Err("Outlook calendars cannot mix numbered weekdays here".to_string());
                }
                graph_day(&day).ok_or_else(|| format!("Not a weekday: {d}"))
            })
            .collect()
    };
    let index_name = |n: i32| INDEXES.iter().find(|(i, _)| *i == n).map(|(_, s)| *s).ok_or_else(|| format!("Outlook calendars cannot repeat on the {n}. weekday"));
    // A relative pattern: (index, days) from BYDAY=2TU or BYDAY=TU,WE;BYSETPOS=2.
    let relative = || -> Result<Option<(&'static str, Vec<&'static str>)>, String> {
        if byday.is_empty() {
            return Ok(None);
        }
        if let [one] = byday.as_slice()
            && let (Some(n), day) = split_day(one)
        {
            if setpos.is_some() {
                return Err("Outlook calendars cannot combine BYSETPOS with a numbered weekday".into());
            }
            return Ok(Some((index_name(n)?, vec![graph_day(&day).ok_or_else(|| format!("Not a weekday: {one}"))?])));
        }
        let n = setpos.ok_or("Outlook calendars cannot repeat on several weekdays of a month without a position")?;
        Ok(Some((index_name(n)?, days()?)))
    };
    let single_monthday = || -> Result<u32, String> {
        match monthdays.as_slice() {
            [] => Ok(start.day()),
            [d] => d.parse::<u32>().ok().filter(|d| (1..=31).contains(d)).ok_or_else(|| "Outlook calendars cannot repeat on days counted from the end of the month".to_string()),
            _ => Err("Outlook calendars repeat on one day of the month only".to_string()),
        }
    };
    let freq = rule_part(&rule, "FREQ").unwrap_or_default();
    let pattern = match freq {
        "DAILY" => {
            if !byday.is_empty() || !monthdays.is_empty() || !months.is_empty() || setpos.is_some() {
                return Err("Outlook calendars cannot limit a daily repetition".into());
            }
            json!({ "type": "daily", "interval": interval })
        }
        "WEEKLY" => {
            if !monthdays.is_empty() || !months.is_empty() || setpos.is_some() {
                return Err("Outlook calendars cannot limit a weekly repetition that way".into());
            }
            let mut d = days()?;
            if d.is_empty() {
                d.push(weekday_name(start));
            }
            json!({ "type": "weekly", "interval": interval, "daysOfWeek": d, "firstDayOfWeek": wkst })
        }
        "MONTHLY" => {
            if !months.is_empty() {
                return Err("Outlook calendars cannot limit a monthly repetition to some months".into());
            }
            match relative()? {
                Some((index, d)) if monthdays.is_empty() => json!({ "type": "relativeMonthly", "interval": interval, "daysOfWeek": d, "index": index }),
                Some(_) => return Err("Outlook calendars cannot combine weekdays and days of the month".into()),
                None => json!({ "type": "absoluteMonthly", "interval": interval, "dayOfMonth": single_monthday()? }),
            }
        }
        "YEARLY" => {
            let month: u32 = match months.as_slice() {
                [] => start.month(),
                [m] => m.parse().map_err(|_| format!("Not a month: {m}"))?,
                _ => return Err("Outlook calendars repeat yearly in one month only".into()),
            };
            match relative()? {
                Some((index, d)) if monthdays.is_empty() => {
                    json!({ "type": "relativeYearly", "interval": interval, "daysOfWeek": d, "index": index, "month": month })
                }
                Some(_) => return Err("Outlook calendars cannot combine weekdays and days of the month".into()),
                None => json!({ "type": "absoluteYearly", "interval": interval, "dayOfMonth": single_monthday()?, "month": month }),
            }
        }
        other => return Err(format!("Outlook calendars cannot repeat {other}")),
    };
    Ok(json!({ "pattern": pattern, "range": range_of(&rule, start, zone_name, zone)? }))
}

/// A time as Graph takes it: wall clock in `zone` named by its Windows name,
/// or UTC when the zone has none.
pub fn time_json(t: DateTime<Utc>, zone: Tz, windows: Option<&str>) -> Value {
    match windows {
        Some(w) => json!({ "dateTime": t.with_timezone(&zone).naive_local().format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": w }),
        None => json!({ "dateTime": t.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC" }),
    }
}

/// Midnight of a day, for all-day events.
pub fn date_json(d: NaiveDate, windows: Option<&str>) -> Value {
    json!({ "dateTime": format!("{d}T00:00:00"), "timeZone": windows.unwrap_or("UTC") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn rules_become_patterns_and_back() {
        let z = chrono_tz::Europe::Stockholm;
        let w = "W. Europe Standard Time";
        let cases: [(&str, Value); 9] = [
            ("FREQ=DAILY;INTERVAL=2;COUNT=5", json!({"type":"daily","interval":2})),
            ("FREQ=WEEKLY;BYDAY=MO,WE", json!({"type":"weekly","interval":1,"daysOfWeek":["monday","wednesday"],"firstDayOfWeek":"monday"})),
            ("FREQ=WEEKLY", json!({"type":"weekly","interval":1,"daysOfWeek":["thursday"],"firstDayOfWeek":"monday"})),
            ("FREQ=MONTHLY;BYMONTHDAY=15", json!({"type":"absoluteMonthly","interval":1,"dayOfMonth":15})),
            ("FREQ=MONTHLY", json!({"type":"absoluteMonthly","interval":1,"dayOfMonth":4})),
            ("FREQ=MONTHLY;BYDAY=2TU", json!({"type":"relativeMonthly","interval":1,"daysOfWeek":["tuesday"],"index":"second"})),
            ("FREQ=MONTHLY;BYDAY=-1FR", json!({"type":"relativeMonthly","interval":1,"daysOfWeek":["friday"],"index":"last"})),
            ("FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=4", json!({"type":"absoluteYearly","interval":1,"dayOfMonth":4,"month":3})),
            ("FREQ=YEARLY;BYMONTH=5;BYDAY=1SU", json!({"type":"relativeYearly","interval":1,"daysOfWeek":["sunday"],"index":"first","month":5})),
        ];
        for (rule, pattern) in cases {
            let r = rule_to_recurrence(rule, d("2027-03-04"), w, z).unwrap();
            assert_eq!(r["pattern"], pattern, "{rule}");
            assert_eq!(r["range"]["recurrenceTimeZone"], w);
            assert_eq!(r["range"]["startDate"], "2027-03-04");
            let back = recurrence_to_rule(&r).unwrap();
            let again = rule_to_recurrence(&back, d("2027-03-04"), w, z).unwrap();
            assert_eq!(again, r, "{rule} → {back}");
        }
        let numbered = rule_to_recurrence("FREQ=DAILY;COUNT=5", d("2027-03-04"), w, z).unwrap();
        assert_eq!(numbered["range"], json!({"type":"numbered","startDate":"2027-03-04","numberOfOccurrences":5,"recurrenceTimeZone":w}));
        let until = rule_to_recurrence("FREQ=DAILY;UNTIL=20270331", d("2027-03-04"), w, z).unwrap();
        assert_eq!(until["range"]["type"], "endDate");
        assert_eq!(until["range"]["endDate"], "2027-03-31");
        // 22:30Z on the 31st is already 1 April in Stockholm.
        let utc = rule_to_recurrence("FREQ=DAILY;UNTIL=20270331T223000Z", d("2027-03-04"), w, z).unwrap();
        assert_eq!(utc["range"]["endDate"], "2027-04-01");
        assert_eq!(rule_to_recurrence("FREQ=WEEKLY;BYDAY=MO", d("2027-03-04"), w, z).unwrap()["range"]["type"], "noEnd");
        assert_eq!(recurrence_to_rule(&until).as_deref(), Some("FREQ=DAILY;UNTIL=20270331"));
        assert_eq!(recurrence_to_rule(&numbered).as_deref(), Some("FREQ=DAILY;COUNT=5"));
    }

    #[test]
    fn rules_graph_cannot_express_are_refused() {
        let z = chrono_tz::UTC;
        for rule in [
            "FREQ=DAILY;BYDAY=MO,TU",
            "FREQ=MONTHLY;BYMONTHDAY=-1",
            "FREQ=MONTHLY;BYMONTHDAY=1,15",
            "FREQ=MONTHLY;BYDAY=5MO",
            "FREQ=MONTHLY;BYDAY=MO,TU",
            "FREQ=YEARLY;BYMONTH=1,7",
            "FREQ=MONTHLY;BYMONTH=2;BYMONTHDAY=3",
            "FREQ=HOURLY",
        ] {
            assert!(rule_to_recurrence(rule, d("2027-03-04"), "UTC", z).is_err(), "{rule}");
        }
    }

    #[test]
    fn links_are_pinned_to_the_api() {
        let c = GraphClient::new(GRAPH_BASE).unwrap();
        assert!(c.pinned("https://graph.microsoft.com/v1.0/me/calendarView/delta?$skiptoken=x").is_ok());
        assert!(c.pinned("https://GRAPH.microsoft.com:443/v1.0/me/events").is_ok());
        for bad in [
            "https://evil.example/v1.0/me/events",
            "http://graph.microsoft.com/v1.0/me/events",
            "https://graph.microsoft.com:8443/v1.0/me/events",
            "https://graph.microsoft.com/beta/me/events",
            "https://user:pw@graph.microsoft.com/v1.0/me",
            "https://graph.microsoft.com.evil.example/v1.0/me",
            "/v1.0/me/events",
        ] {
            assert_eq!(c.pinned(bad).unwrap_err(), GraphError::Origin, "{bad}");
        }
        let u = c.url(&["me", "events", "AAMk/a+b="]);
        assert_eq!(u.as_str(), "https://graph.microsoft.com/v1.0/me/events/AAMk%2Fa+b=");
    }

    #[test]
    fn events_map_to_rows_and_occurrences_inherit_from_their_master() {
        let master = json!({
            "id": "M1", "type": "seriesMaster", "subject": "Planning", "iCalUId": "uid-1",
            "location": {"displayName": "Room 2"}, "isOrganizer": false, "responseStatus": {"response": "tentativelyAccepted"},
            "organizer": {"emailAddress": {"address": "Boss@Example.com"}},
            "attendees": [{"emailAddress": {"address": "me@example.com"}, "type": "required"}],
            "onlineMeeting": {"joinUrl": "https://teams.example.com/l/meetup-join/1"},
            "isReminderOn": true, "reminderMinutesBeforeStart": 10,
            "recurrence": {"pattern": {"type": "weekly", "interval": 1, "daysOfWeek": ["monday"], "firstDayOfWeek": "monday"},
                           "range": {"type": "noEnd", "startDate": "2027-03-01"}}
        });
        assert!(map_event(&master, None).is_none(), "masters are stored apart");
        let occ = json!({"id": "O1", "type": "occurrence", "seriesMasterId": "M1",
            "start": {"dateTime": "2027-03-08T08:00:00.0000000", "timeZone": "UTC"},
            "end": {"dateTime": "2027-03-08T09:00:00.0000000", "timeZone": "UTC"},
            "originalStart": "2027-03-08T08:00:00Z"});
        let rule = recurrence_to_rule(&master["recurrence"]);
        let m = map_event(&inherit(&occ, Some(&master)), rule.as_deref()).unwrap();
        assert_eq!(m.summary, "Planning");
        assert_eq!(m.location, "Room 2");
        assert_eq!((m.start.as_str(), m.end.as_str()), ("2027-03-08T08:00:00Z", "2027-03-08T09:00:00Z"));
        assert_eq!(m.series_master_id.as_deref(), Some("M1"));
        assert_eq!(m.recurrence_id.as_deref(), Some("2027-03-08T08:00:00Z"));
        assert_eq!(m.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO"));
        assert_eq!((m.guest_copy, m.my_response.as_deref()), (true, Some("tentative")));
        assert_eq!(m.organizer, "boss@example.com");
        assert_eq!(m.meeting_url.as_deref(), Some("https://teams.example.com/l/meetup-join/1"));
        assert_eq!(m.reminders, "[10]");
        assert_eq!(m.ical_uid.as_deref(), Some("uid-1"));
        assert_eq!(m.key, event_key("O1"));
        // An exception keeps its own subject and time.
        let exc = json!({"id": "E1", "type": "exception", "seriesMasterId": "M1", "subject": "Planning (moved)",
            "start": {"dateTime": "2027-03-15T10:00:00", "timeZone": "UTC"}, "end": {"dateTime": "2027-03-15T11:00:00", "timeZone": "UTC"},
            "originalStart": "2027-03-15T08:00:00Z", "isOrganizer": true});
        let e = map_event(&inherit(&exc, Some(&master)), rule.as_deref()).unwrap();
        assert_eq!((e.summary.as_str(), e.event_type.as_str(), e.guest_copy), ("Planning (moved)", "exception", false));
        // All day, cancelled, reminder off, a plain http link dropped.
        let single = json!({"id": "S1", "subject": "Holiday", "isAllDay": true, "isCancelled": true,
            "start": {"dateTime": "2027-12-24T00:00:00.0000000", "timeZone": "UTC"}, "end": {"dateTime": "2027-12-26T00:00:00.0000000", "timeZone": "UTC"},
            "isReminderOn": false, "onlineMeeting": {"joinUrl": "http://meet.example.com/x"}, "webLink": "javascript:alert(1)"});
        let s = map_event(&single, None).unwrap();
        assert_eq!((s.start.as_str(), s.end.as_str(), s.all_day, s.status.as_str()), ("2027-12-24", "2027-12-26", true, "cancelled"));
        assert_eq!((s.reminders.as_str(), s.meeting_url.clone(), s.html_link.clone(), s.my_response.clone()), ("[]", None, None, None));
        assert_eq!((s.series_master_id.clone(), s.recurrence_id.clone(), s.rrule.clone()), (None, None, None));
        // Another zone than UTC is converted.
        let zoned = json!({"id": "Z1", "start": {"dateTime": "2027-06-01T09:00:00", "timeZone": "W. Europe Standard Time"},
            "end": {"dateTime": "2027-06-01T10:00:00", "timeZone": "W. Europe Standard Time"}});
        assert_eq!(map_event(&zoned, None).unwrap().start, "2027-06-01T07:00:00Z");
    }
}
