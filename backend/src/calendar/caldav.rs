//! CalDAV, the protocol side (RFC 4791, 6578, 6764): finding an account's
//! calendars and what changed in them. Storage and scheduling are in
//! `caldav_accounts`.
//!
//! - **Discovery** from the server URL the user typed (or a preset): the
//!   URL as a context path, and `/.well-known/caldav` on the same host;
//!   `current-user-principal` → `calendar-home-set` → the home's collections
//!   (`PROPFIND Depth: 1`): calendars that hold events (VEVENT in
//!   `supported-calendar-component-set`, or no set given), with name, colour,
//!   ctag, sync token and privileges. A calendar URL given directly works
//!   too. Credentials go only to the origins of [`dav::DavSession`].
//! - **From an email address** only an unauthenticated [`probe`]: a known
//!   provider, DNS SRV `_caldavs._tcp`, or where `https://<domain>/.well-known/caldav`
//!   points. The result is shown for the user to confirm; nothing is sent
//!   with credentials to a host the user has not seen.
//! - **Changes:** `sync-collection` with the stored token (truncated answers
//!   continued; a refused token starts over), else a `getetag` listing to
//!   diff when the ctag moved; bodies by `calendar-multiget` in batches,
//!   halved when an answer is too large. Hrefs on another origin than the
//!   calendar's are ignored, and compared percent-decoded ([`dav::path_key`]).

use std::collections::HashSet;

use super::dav::{self, bodies, AuthState, DavSession, Item, Req, NS_APPLE, NS_CALDAV, NS_CS, NS_DAV};
use super::http::{codes, status_fail_of, CalendarHttp, FetchFail};

/// Largest iCalendar object kept (inline attachments make the big ones).
pub const MAX_OBJECT_BYTES: usize = 1024 * 1024;
/// Hrefs per calendar-multiget at first.
pub const MULTIGET_BATCH: usize = 50;
/// sync-collection rounds for one sync (a server that truncates its answers).
const MAX_SYNC_ROUNDS: usize = 50;
/// Calendars kept per account.
pub const MAX_CALENDARS: usize = 100;
/// Longest calendar name.
const MAX_NAME_CHARS: usize = 200;

/// A calendar collection on the server.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteCalendar {
    pub url: url::Url,
    pub name: String,
    /// `#rrggbb` (an alpha part dropped).
    pub color: Option<String>,
    pub ctag: Option<String>,
    /// The server offered `sync-token` (sync-collection supported).
    pub sync_supported: bool,
    /// The current user may write (`write`, `write-content` or `all` in
    /// `current-user-privilege-set`): events can be changed from Rave.
    pub can_write: bool,
}

/// What discovery found.
#[derive(Debug)]
pub struct Discovered {
    pub home: url::Url,
    pub calendars: Vec<RemoteCalendar>,
    pub origins: Vec<String>,
    pub auth: AuthState,
}

fn first_207(answer: &super::http::Answer) -> Result<dav::Multistatus, FetchFail> {
    if answer.status != 207 {
        return Err(status_fail_of(answer.status, &answer.headers));
    }
    dav::parse_multistatus(&answer.body)
}

/// Find the calendars of an account from the URL the user gave.
pub async fn discover(http: &CalendarHttp, start: &str, user: &str, pass: &str) -> Result<Discovered, FetchFail> {
    let start = http.check_url(start)?;
    let session = DavSession::new(http, user, pass, vec![dav::origin_of(&start)], AuthState::Unknown);
    let well_known = start.join("/.well-known/caldav").map_err(|_| FetchFail::new(codes::BAD_URL))?;
    let candidates = if start.path() == "/" || start.path().is_empty() { vec![well_known, start.clone()] } else { vec![start.clone(), well_known] };

    let mut home: Option<url::Url> = None;
    let mut last_fail = FetchFail::new(codes::NO_CALDAV);
    for candidate in candidates {
        let req = Req { method: "PROPFIND", url: candidate, depth: Some("0"), body: Some(bodies::PRINCIPAL), max: dav::MAX_DISCOVERY_BYTES };
        let (answer, at) = match session.send_following(req).await {
            Ok(r) => r,
            Err(f) if f.code == codes::AUTH || f.code == codes::CROSS_ORIGIN => return Err(f),
            Err(f) => {
                last_fail = f;
                continue;
            }
        };
        let ms = match first_207(&answer) {
            Ok(ms) => ms,
            Err(f) => {
                last_fail = if f.code == codes::BAD_RESPONSE || f.code == codes::NOT_FOUND { FetchFail::new(codes::NO_CALDAV) } else { f };
                continue;
            }
        };
        let Some(item) = ms.items.first() else { continue };
        // A calendar URL given directly: that calendar alone.
        if item.prop(NS_DAV, "resourcetype").is_some_and(|r| r.has(NS_CALDAV, "calendar")) {
            home = Some(at);
            break;
        }
        if let Some(h) = item.prop(NS_CALDAV, "calendar-home-set").and_then(|p| p.hrefs.first()).and_then(|h| dav::resolve(&at, h)) {
            session.admit(&h)?;
            home = Some(h);
            break;
        }
        let Some(principal) = item.prop(NS_DAV, "current-user-principal").and_then(|p| p.hrefs.first()).and_then(|h| dav::resolve(&at, h)) else {
            continue;
        };
        session.admit(&principal)?;
        let req = Req { method: "PROPFIND", url: principal, depth: Some("0"), body: Some(bodies::HOME_SET), max: dav::MAX_DISCOVERY_BYTES };
        let (answer, at) = session.send_following(req).await?;
        let ms = first_207(&answer)?;
        if let Some(h) = ms
            .items
            .first()
            .and_then(|i| i.prop(NS_CALDAV, "calendar-home-set"))
            .and_then(|p| p.hrefs.first())
            .and_then(|h| dav::resolve(&at, h))
        {
            session.admit(&h)?;
            home = Some(h);
            break;
        }
    }
    let Some(home) = home else { return Err(last_fail) };
    let calendars = list_calendars(&session, &home, true).await?;
    Ok(Discovered { home, calendars, origins: session.origins(), auth: session.auth() })
}

/// The event calendars under a home set (or the calendar itself, when the
/// home is one). `discovering`: redirects may be followed.
pub async fn list_calendars(session: &DavSession<'_>, home: &url::Url, discovering: bool) -> Result<Vec<RemoteCalendar>, FetchFail> {
    let req = Req { method: "PROPFIND", url: home.clone(), depth: Some("1"), body: Some(bodies::CALENDARS), max: dav::MAX_LISTING_BYTES };
    let (answer, at) = if discovering { session.send_following(req).await? } else { (session.send(&req).await?, home.clone()) };
    let ms = first_207(&answer)?;
    let origin = dav::origin_of(&at);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in &ms.items {
        let Some(url) = dav::resolve(&at, &item.href) else { continue };
        // Pinned: a collection elsewhere is not followed.
        if dav::origin_of(&url) != origin || !seen.insert(dav::path_key(url.path())) {
            continue;
        }
        if let Some(cal) = calendar_of(item, url) {
            out.push(cal);
        }
        if out.len() >= MAX_CALENDARS {
            break;
        }
    }
    Ok(out)
}

fn calendar_of(item: &Item, url: url::Url) -> Option<RemoteCalendar> {
    if !item.prop(NS_DAV, "resourcetype")?.has(NS_CALDAV, "calendar") {
        return None;
    }
    // Task lists, iCloud's reminders: no events.
    if let Some(set) = item.prop(NS_CALDAV, "supported-calendar-component-set")
        && !set.comps.is_empty()
        && !set.comps.iter().any(|c| c == "VEVENT")
    {
        return None;
    }
    let fallback = url.path_segments().and_then(|mut s| s.rfind(|p| !p.is_empty()).map(|p| p.to_string())).unwrap_or_default();
    let name = item.text(NS_DAV, "displayname").map(str::to_string).unwrap_or_else(|| dav::path_key(&fallback));
    let name = super::ics::clip_chars(name.trim(), MAX_NAME_CHARS);
    let color = item
        .text(NS_APPLE, "calendar-color")
        .filter(|c| c.starts_with('#') && c.len() >= 7)
        .and_then(|c| c.get(..7))
        .map(|c| c.to_ascii_lowercase());
    let can_write = item
        .prop(NS_DAV, "current-user-privilege-set")
        .is_some_and(|p| p.has(NS_DAV, "write") || p.has(NS_DAV, "write-content") || p.has(NS_DAV, "all"));
    Some(RemoteCalendar {
        url,
        name: if name.is_empty() { "Calendar".into() } else { name },
        color,
        ctag: item.text(NS_CS, "getctag").map(str::to_string),
        sync_supported: item.text(NS_DAV, "sync-token").is_some(),
        can_write,
    })
}

/// A member of a calendar as a listing names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    /// Compared form of the path ([`dav::path_key`]).
    pub key: String,
    pub url: url::Url,
    pub etag: Option<String>,
}

/// The members of a calendar under `cal` from a multistatus: same origin
/// only, the collection itself and sub-collections left out. Returns
/// (present, deleted keys).
pub(crate) fn members(cal: &url::Url, ms: &dav::Multistatus) -> (Vec<Member>, Vec<String>) {
    let origin = dav::origin_of(cal);
    let own = dav::path_key(cal.path());
    let mut present = Vec::new();
    let mut deleted = Vec::new();
    for item in &ms.items {
        let Some(url) = dav::resolve(cal, &item.href) else { continue };
        let key = dav::path_key(url.path());
        let under = own == "/" || key.starts_with(&format!("{own}/"));
        if dav::origin_of(&url) != origin || key == own || !under {
            continue;
        }
        if item.status == Some(404) {
            deleted.push(key);
            continue;
        }
        if item.prop(NS_DAV, "resourcetype").is_some_and(|r| r.has(NS_DAV, "collection")) {
            continue;
        }
        present.push(Member { key, url, etag: item.text(NS_DAV, "getetag").map(str::to_string) });
    }
    (present, deleted)
}

/// What changed since a sync token.
#[derive(Debug, Default)]
pub struct Changes {
    pub changed: Vec<Member>,
    pub deleted: Vec<String>,
    pub token: Option<String>,
    /// From the start (no token, or the token was refused): members not
    /// listed are gone.
    pub full: bool,
}

/// `REPORT sync-collection` from `token` (none: everything).
pub async fn sync_collection(session: &DavSession<'_>, cal: &url::Url, token: Option<&str>) -> Result<Changes, FetchFail> {
    let mut out = Changes { full: token.is_none(), ..Changes::default() };
    let mut token = token.map(str::to_string);
    let mut restarted = false;
    for _ in 0..MAX_SYNC_ROUNDS {
        let body = bodies::sync_collection(token.as_deref());
        let req = Req { method: "REPORT", url: cal.clone(), depth: Some("0"), body: Some(&body), max: dav::MAX_LISTING_BYTES };
        let answer = session.send(&req).await?;
        // A token the server no longer knows (403/409 valid-sync-token, or
        // another 4xx on some servers): from the start, once.
        if token.is_some() && (400..500).contains(&answer.status) && answer.status != 401 && answer.status != 429 && !restarted {
            restarted = true;
            token = None;
            out = Changes { full: true, ..Changes::default() };
            continue;
        }
        let ms = first_207(&answer)?;
        let own = dav::path_key(cal.path());
        let truncated = ms
            .items
            .iter()
            .any(|i| i.status == Some(507) && dav::resolve(cal, &i.href).is_some_and(|u| dav::path_key(u.path()) == own));
        let (present, deleted) = members(cal, &ms);
        out.changed.extend(present);
        out.deleted.extend(deleted);
        out.token = ms.sync_token.clone().or(token.clone());
        if !truncated || ms.sync_token.is_none() || ms.sync_token == token {
            return Ok(out);
        }
        token = ms.sync_token;
    }
    Ok(out)
}

/// Every member and its etag (`PROPFIND Depth: 1`), for servers without
/// sync-collection.
pub async fn list_etags(session: &DavSession<'_>, cal: &url::Url) -> Result<Vec<Member>, FetchFail> {
    let req = Req { method: "PROPFIND", url: cal.clone(), depth: Some("1"), body: Some(bodies::ETAGS), max: dav::MAX_LISTING_BYTES };
    let answer = session.send(&req).await?;
    Ok(members(cal, &first_207(&answer)?).0)
}

/// One object as fetched.
#[derive(Debug, Clone, PartialEq)]
pub enum Fetched {
    Object { etag: Option<String>, data: String },
    /// Not there any more.
    Gone,
    /// Over [`MAX_OBJECT_BYTES`], or not readable: left out.
    Skipped,
}

/// The bodies of `wanted` members (`calendar-multiget`), keyed like them.
pub async fn multiget(session: &DavSession<'_>, cal: &url::Url, wanted: &[Member]) -> Result<Vec<(String, Fetched)>, FetchFail> {
    multiget_data(session, cal, wanted, bodies::multiget, (NS_CALDAV, "calendar-data")).await
}

/// A multiget REPORT (`body` from the hrefs) whose answers carry each
/// member's data in the property `data` (CalDAV's `calendar-data`, CardDAV's
/// `address-data`), in batches halved when an answer is too large.
pub(crate) async fn multiget_data(
    session: &DavSession<'_>,
    cal: &url::Url,
    wanted: &[Member],
    body_of: fn(&[String]) -> String,
    data: (&str, &str),
) -> Result<Vec<(String, Fetched)>, FetchFail> {
    let mut out = Vec::new();
    let mut rest: &[Member] = wanted;
    let mut batch = MULTIGET_BATCH;
    while !rest.is_empty() {
        let take = batch.min(rest.len());
        let chunk = &rest[..take];
        let hrefs: Vec<String> = chunk.iter().map(|m| m.url.path().to_string()).collect();
        let body = body_of(&hrefs);
        let req = Req { method: "REPORT", url: cal.clone(), depth: None, body: Some(&body), max: dav::MAX_LISTING_BYTES };
        let ms = match session.send(&req).await {
            Ok(answer) => first_207(&answer)?,
            Err(f) if f.code == codes::TOO_LARGE && take > 1 => {
                batch = (take / 2).max(1);
                continue;
            }
            Err(f) if f.code == codes::TOO_LARGE => {
                out.push((chunk[0].key.clone(), Fetched::Skipped));
                rest = &rest[1..];
                continue;
            }
            Err(f) => return Err(f),
        };
        let mut answered = HashSet::new();
        for item in &ms.items {
            let Some(url) = dav::resolve(cal, &item.href) else { continue };
            let key = dav::path_key(url.path());
            if dav::origin_of(&url) != dav::origin_of(cal) || !chunk.iter().any(|m| m.key == key) || !answered.insert(key.clone()) {
                continue;
            }
            let fetched = match (item.status, item.text(data.0, data.1)) {
                (Some(404), _) => Fetched::Gone,
                (_, Some(data)) if data.len() > MAX_OBJECT_BYTES => Fetched::Skipped,
                (_, Some(data)) => Fetched::Object { etag: item.text(NS_DAV, "getetag").map(str::to_string), data: data.to_string() },
                (_, None) => Fetched::Gone,
            };
            out.push((key, fetched));
        }
        // Not in the answer at all: gone.
        for m in chunk.iter().filter(|m| !answered.contains(&m.key)) {
            out.push((m.key.clone(), Fetched::Gone));
        }
        rest = &rest[take..];
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Writing (RFC 4791 5.3.2, RFC 7232): conditional PUT and DELETE, never
// redirected
// ---------------------------------------------------------------------------

/// Largest answer to a write or a single GET kept.
const MAX_WRITE_ANSWER_BYTES: usize = 64 * 1024;

/// What a write is conditional on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Precondition<'a> {
    /// A new object: `If-None-Match: *` (nothing may exist at the href).
    Create,
    /// The copy Rave has: `If-Match: <etag>`.
    Match(&'a str),
}

/// How a write went.
#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    /// Stored. With an etag the server holds exactly what was sent
    /// (RFC 4791 5.3.4); without one it may have changed it: fetch it.
    Done { etag: Option<String> },
    /// 412: changed on the server since (or, for a create, already there).
    Conflict,
    /// 404/410: the object is not there any more.
    Gone,
}

fn written(answer: &super::http::Answer) -> Result<Written, FetchFail> {
    match answer.status {
        200..=299 => {
            let etag = answer
                .headers
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|e| !e.is_empty() && e.len() <= 256 && !e.starts_with("W/"))
                .map(str::to_string);
            Ok(Written::Done { etag })
        }
        412 => Ok(Written::Conflict),
        404 | 410 => Ok(Written::Gone),
        // A write is never sent on to another address.
        300..=399 => Err(FetchFail::new(codes::REDIRECTS).detail("write redirected")),
        s => Err(status_fail_of(s, &answer.headers)),
    }
}

/// `PUT` an iCalendar object.
pub async fn put(session: &DavSession<'_>, url: &url::Url, body: &str, pre: Precondition<'_>) -> Result<Written, FetchFail> {
    put_as(session, url, body, pre, "text/calendar; charset=utf-8").await
}

/// `PUT` an object of `content_type` (a vCard: `text/vcard`).
pub(crate) async fn put_as(session: &DavSession<'_>, url: &url::Url, body: &str, pre: Precondition<'_>, content_type: &str) -> Result<Written, FetchFail> {
    let mut headers = vec![("content-type", content_type.to_string())];
    match pre {
        Precondition::Create => headers.push(("if-none-match", "*".to_string())),
        Precondition::Match(etag) => headers.push(("if-match", etag.to_string())),
    }
    let req = Req { method: "PUT", url: url.clone(), depth: None, body: Some(body), max: MAX_WRITE_ANSWER_BYTES };
    written(&session.send_with(&req, &headers).await?)
}

/// `DELETE` an object, if it is still the copy with `etag`.
pub async fn delete(session: &DavSession<'_>, url: &url::Url, etag: &str) -> Result<Written, FetchFail> {
    let req = Req { method: "DELETE", url: url.clone(), depth: None, body: None, max: MAX_WRITE_ANSWER_BYTES };
    written(&session.send_with(&req, &[("if-match", etag.to_string())]).await?)
}

/// `GET` one object as the server has it now.
pub async fn get(session: &DavSession<'_>, url: &url::Url) -> Result<Fetched, FetchFail> {
    get_as(session, url, "text/calendar", super::feed::looks_like_calendar).await
}

/// `GET` one object, accepted when `valid` says it is what it should be.
pub(crate) async fn get_as(session: &DavSession<'_>, url: &url::Url, accept: &str, valid: fn(&str) -> bool) -> Result<Fetched, FetchFail> {
    let req = Req { method: "GET", url: url.clone(), depth: None, body: None, max: MAX_OBJECT_BYTES };
    let answer = match session.send_with(&req, &[("accept", accept.to_string())]).await {
        Err(f) if f.code == codes::TOO_LARGE => return Ok(Fetched::Skipped),
        other => other?,
    };
    match answer.status {
        200 => {
            let data = String::from_utf8(answer.body).map_err(|_| FetchFail::new(codes::NOT_CALENDAR))?;
            if !valid(&data) {
                return Err(FetchFail::new(codes::NOT_CALENDAR));
            }
            let etag = answer.headers.get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).map(|e| e.trim().to_string()).filter(|e| !e.is_empty());
            Ok(Fetched::Object { etag, data })
        }
        404 | 410 => Ok(Fetched::Gone),
        s => Err(status_fail_of(s, &answer.headers)),
    }
}

/// Whether the server schedules for the user (RFC 6638 `calendar-auto-schedule`
/// in the `DAV` header of the calendar): it then tells organizers and
/// attendees itself, and Rave must not mail them too.
pub async fn auto_schedule(session: &DavSession<'_>, cal: &url::Url) -> Result<bool, FetchFail> {
    let req = Req { method: "OPTIONS", url: cal.clone(), depth: None, body: None, max: MAX_WRITE_ANSWER_BYTES };
    let answer = session.send(&req).await?;
    Ok(answer
        .headers
        .get_all("dav")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|v| v.trim().eq_ignore_ascii_case("calendar-auto-schedule")))
}

/// Known providers by mail domain: their CalDAV address.
pub fn provider_for_domain(domain: &str) -> Option<&'static str> {
    match domain {
        "icloud.com" | "me.com" | "mac.com" => Some("https://caldav.icloud.com"),
        "fastmail.com" | "fastmail.fm" | "fastmail.net" | "fastmail.org" | "fastmail.to" | "messagingengine.com" => {
            Some("https://caldav.fastmail.com/dav/")
        }
        _ => None,
    }
}

/// From an email address, where its calendar server may be, found without
/// credentials (shown to the user to confirm): a known provider, DNS SRV
/// `_caldavs._tcp`, or the target of `https://<domain>/.well-known/caldav`.
pub async fn probe(http: &CalendarHttp, email: &str) -> Option<(String, &'static str)> {
    let domain = email.trim().rsplit_once('@')?.1.trim().trim_end_matches('.').to_ascii_lowercase();
    if domain.is_empty() || domain.len() > 253 || !domain.contains('.') || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') {
        return None;
    }
    if let Some(url) = provider_for_domain(&domain) {
        return Some((url.to_string(), "provider"));
    }
    if let Some((host, port)) = crate::fetch::autoconfig::srv::lookup(&format!("_caldavs._tcp.{domain}")).await {
        let url = if port == 443 { format!("https://{host}/") } else { format!("https://{host}:{port}/") };
        if http.check_url(&url).is_ok() {
            return Some((url, "srv"));
        }
    }
    let well_known = http.check_url(&format!("https://{domain}/.well-known/caldav")).ok()?;
    let answer = http.send_once("GET", &well_known, &[], None, 64 * 1024).await.ok()?;
    match answer.status {
        300..=399 => {
            let loc = answer.headers.get(reqwest::header::LOCATION)?.to_str().ok()?;
            let next = well_known.join(loc).ok()?;
            (next.scheme() == "https" && http.check_url(next.as_str()).is_ok()).then(|| (next.to_string(), "well-known"))
        }
        // Something answers there (it wants a login, or lists).
        200 | 207 | 401 => Some((format!("https://{domain}/"), "well-known")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendars_hold_events_and_keep_their_colour() {
        let base = url::Url::parse("https://dav.example.com/cal/user/").unwrap();
        let ms = dav::parse_multistatus(
            br##"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:a="http://apple.com/ns/ical/">
<d:response><d:href>/cal/user/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
<d:response><d:href>/cal/user/work/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
  <d:displayname>Work</d:displayname><a:calendar-color>#1BADF8FF</a:calendar-color><cs:getctag>c1</cs:getctag><d:sync-token>s1</d:sync-token>
  <d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:write/></d:privilege></d:current-user-privilege-set>
</d:prop></d:propstat></d:response>
<d:response><d:href>/cal/user/tasks/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
  <c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set></d:prop></d:propstat></d:response>
<d:response><d:href>/cal/user/inbox/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:schedule-inbox/></d:resourcetype></d:prop></d:propstat></d:response>
</d:multistatus>"##,
        )
        .unwrap();
        let cals: Vec<RemoteCalendar> =
            ms.items.iter().filter_map(|i| calendar_of(i, dav::resolve(&base, &i.href).unwrap())).collect();
        assert_eq!(cals.len(), 1);
        let w = &cals[0];
        assert_eq!((w.name.as_str(), w.color.as_deref(), w.ctag.as_deref(), w.sync_supported, w.can_write), ("Work", Some("#1badf8"), Some("c1"), true, true));
    }

    #[test]
    fn members_stay_under_the_calendar_and_its_origin() {
        let cal = url::Url::parse("https://dav.example.com/cal/user/work/").unwrap();
        let ms = dav::parse_multistatus(
            br#"<d:multistatus xmlns:d="DAV:">
<d:response><d:href>/cal/user/work/</d:href><d:propstat><d:prop><d:getetag>"c"</d:getetag></d:prop></d:propstat></d:response>
<d:response><d:href>/cal/user/work/a%40b.ics</d:href><d:propstat><d:prop><d:getetag>"1"</d:getetag></d:prop></d:propstat></d:response>
<d:response><d:href>https://elsewhere.example.net/cal/user/work/x.ics</d:href><d:propstat><d:prop><d:getetag>"2"</d:getetag></d:prop></d:propstat></d:response>
<d:response><d:href>/cal/user/other/y.ics</d:href><d:propstat><d:prop><d:getetag>"3"</d:getetag></d:prop></d:propstat></d:response>
<d:response><d:href>/cal/user/work/gone.ics</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>
</d:multistatus>"#,
        )
        .unwrap();
        let (present, deleted) = members(&cal, &ms);
        assert_eq!(present.iter().map(|m| (m.key.as_str(), m.etag.as_deref())).collect::<Vec<_>>(), [("/cal/user/work/a@b.ics", Some("\"1\""))]);
        assert_eq!(deleted, ["/cal/user/work/gone.ics"]);
    }

    #[test]
    fn known_providers() {
        assert_eq!(provider_for_domain("icloud.com"), Some("https://caldav.icloud.com"));
        assert_eq!(provider_for_domain("fastmail.com"), Some("https://caldav.fastmail.com/dav/"));
        assert_eq!(provider_for_domain("example.com"), None);
    }
}
