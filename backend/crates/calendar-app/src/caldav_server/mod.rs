//! Rave as a CalDAV server (#15) for phones and desktop calendar apps
//! (DAVx⁵, iOS/macOS Calendar, Thunderbird): the user's own calendars and
//! those shared with them, two-way, and their task lists as VTODO
//! collections (`tasks`, #319). Contacts are the server's CardDAV
//! server's (`carddav_server`), which shares the principal: it gets an
//! `addressbook-home-set` when the app password reaches contacts too.
//!
//! ```text
//! /.well-known/caldav                    301 -> {base}/dav/
//! /dav/principals/{login}/               principal (calendar-home-set, ...)
//! /dav/calendars/{login}/                calendar home (Depth 1: the collections)
//! /dav/calendars/{login}/{uid}/          an own calendar (`calendars.uid`)
//! /dav/calendars/{login}/s-{share}/      a calendar shared with the user
//! /dav/calendars/{login}/fb-{share}/     free/busy of a calendar shared with the
//!                                        user (hidden; free-busy-query only)
//! /dav/calendars/{login}/inbox/, outbox/ scheduling inbox (always empty) and
//!                                        outbox (POST a VFREEBUSY request)
//! /dav/calendars/{login}/tasks~{list}/   a task list (Rave's own, a shared board)
//! /dav/calendars/{login}/{coll}/{name}   one event (master + changed occurrences)
//!                                        or task
//! ```
//!
//! - **Auth**: HTTP Basic, the login and an app password with
//!   [`SCOPE_CALENDAR_DAV`] (Settings → Apps & access, *Calendars on my
//!   phone*), checked by the server's `/dav` dispatcher (`webdav`), which
//!   calls [`handle`], before this module is reached; the
//!   account password never works, so two-step verification and SSO-only
//!   accounts hold. `{login}` must be the token's login (else 404).
//! - **Shared calendars** are reached only through
//!   `calendar::sharing::on_shared_calendar`, which reads the share again on
//!   every request (a removed member gets 404 at once). Read members get a
//!   read-only collection (`current-user-privilege-set` = read; writes 403
//!   `need-privileges`); the organizer rule (`sharing::check_organizer`)
//!   holds for every writer of an event with guests, the owner too.
//! - **Sync**: ctag and `sync-token` come from `calendar_changes` (V155
//!   triggers, so web, MCP and phone changes all count); ETags hash the
//!   rows' revisions. `sync-collection` (RFC 6578), `calendar-multiget`,
//!   `calendar-query` with a VEVENT time-range or UID match.
//! - **Round trip**: the object a client PUT is kept (`raw_ical`) and served
//!   back unchanged until Rave changes the event ([`ical_map`]).
//! - **Scheduling**: `calendar-auto-schedule` is advertised; PUT/DELETE call
//!   [`sched::on_event_changed`].
//! - **Free/busy** (#20, [`crate::calendar::freebusy`]): `free-busy-query`
//!   on the user's own and read/write-shared calendars, and on `fb-{share}`
//!   for any share (a free/busy member's only way in: busy times, nothing
//!   else); a VFREEBUSY REQUEST POSTed to the outbox answers for the user
//!   and for logins that share a calendar with them (iOS *Availability*),
//!   anyone else 3.7 as an unknown address. Free/busy calendars are never
//!   listed as calendar collections.
//! - **Limits**: 300 requests per app password per 5 minutes and 4 at once
//!   ([`rate`]), objects ≤ 512 kB, XML bodies ≤ 256 kB, multiget ≤ 1000
//!   hrefs, 20 000 events and 50 MB of objects per calendar, 16 MB of
//!   calendar data per answer ([`MAX_RESPONSE_BYTES`]: sync-collection is cut
//!   with a token to go on from, other reports refused with 507). Off with
//!   `CALDAV_SERVER_ENABLED=false`; always off in the demo.
//!
//! [`SCOPE_CALENDAR_DAV`]: crate::auth::app_tokens::SCOPE_CALENDAR_DAV

/// iCalendar objects to and from Rave's events (rave-calendar, `crates/calendar`).
pub use rave_calendar::ical_map;
pub mod range;
pub mod rate;
pub mod sched;
pub mod store;
pub mod xml;
mod collections;
mod freebusy;
mod objects;
mod props;
mod report;
mod tasks;

use std::collections::HashMap;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::{Connection, OptionalExtension};

use crate::auth::app_tokens::VerifiedToken;
use crate::calendar::sharing::{self, ShareError};
use crate::dav::escape;
use rave_app::Services;
use crate::webdav::xml as wx;
use props::{Kind, SchedBox, wants_data, write_all};
use xml::CALDAV;

/// The DAV classes and CalDAV features this server offers (OPTIONS).
pub const DAV_HEADER: &str = "1, 3, calendar-access, calendar-auto-schedule, extended-mkcol";
pub const ALLOW: &str = "OPTIONS, GET, HEAD, PUT, DELETE, POST, PROPFIND, PROPPATCH, REPORT, MKCALENDAR, MKCOL";
/// Largest XML request body.
const MAX_XML: usize = 256 * 1024;
/// Prefix of a shared calendar's collection name.
const SHARED: &str = "s-";
/// Prefix of the hidden free/busy collection of a calendar shared with the user.
const FREEBUSY: &str = "fb-";
/// The scheduling inbox and outbox (RFC 6638) in the calendar home.
const INBOX: &str = "inbox";
const OUTBOX: &str = "outbox";
/// Most attendees asked about in one VFREEBUSY request.
const MAX_FREEBUSY_ATTENDEES: usize = 100;
/// Calendar data (bytes) in one answer: a REPORT or PROPFIND over it is
/// refused with 507 `number-of-matches-within-limits`, a sync-collection is
/// cut with a token to go on from. Clients fetch data in batches (DAVx⁵
/// multigets ten objects, iOS and Thunderbird a few dozen), far below it.
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
/// What sync tokens start with (then `<collection>/<change>`).
const TOKEN_PREFIX: &str = "https://rave/sync/";

/// Whether `path` (below `BASE_PATH`) is the CalDAV server's.
pub fn is_caldav_path(path: &str) -> bool {
    ["/dav/principals", "/dav/calendars"].iter().any(|p| path == *p || path.strip_prefix(p).is_some_and(|r| r.starts_with('/')))
}

/// OPTIONS: answered without credentials (clients probe first).
pub fn options() -> Response {
    let mut res = StatusCode::OK.into_response();
    let h = res.headers_mut();
    h.insert("dav", HeaderValue::from_static(DAV_HEADER));
    h.insert(header::ALLOW, HeaderValue::from_static(ALLOW));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
    res
}

/// `/.well-known/caldav` (RFC 6764): 301 to `{BASE_PATH}/dav/`, where a
/// calendar app finds the user's principal. Any method (clients PROPFIND it);
/// no credentials. 404 when the CalDAV server is off and in the demo.
pub async fn well_known(axum::Extension(config): axum::Extension<std::sync::Arc<crate::config::AppConfig>>) -> Response {
    if !config.caldav_server_on() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let base = config.base_path.as_deref().unwrap_or_default().trim_end_matches('/');
    let mut res = StatusCode::MOVED_PERMANENTLY.into_response();
    if let Ok(v) = HeaderValue::from_str(&format!("{base}/dav/")) {
        res.headers_mut().insert(header::LOCATION, v);
    }
    res
}

/// A path segment written into an href (`@` kept, as clients expect in principals).
fn enc(s: &str) -> String {
    crate::webdav::path::encode(s).replace("%40", "@")
}

/// The principal URL of a login.
pub fn principal_href(base: &str, login: &str) -> String {
    format!("{base}/dav/principals/{}/", enc(login))
}

/// The address-book home of a login: the CardDAV server's (in the server,
/// which takes its own from here), named on the principal.
pub fn addressbook_home_href(base: &str, login: &str) -> String {
    format!("{base}/dav/addressbooks/{}/", enc(login))
}

/// The address-book home for the principal: when the CardDAV server is on
/// and the app password reaches contacts.
fn addressbook_home_for(config: &crate::config::AppConfig, token: &VerifiedToken, base: &str) -> Option<String> {
    (config.carddav_server_on() && crate::auth::app_tokens::is_carddav(&token.scope)).then(|| addressbook_home_href(base, &token.login))
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// A refusal: a status and an optional XML `error` body.
#[derive(Debug)]
pub struct Fail {
    status: StatusCode,
    body: Option<String>,
}

impl Fail {
    fn new(status: StatusCode) -> Self {
        Fail { status, body: None }
    }

    /// 403 (or another status) with a precondition: `D:name` or `C:name`.
    fn cond(status: StatusCode, ns_caldav: bool, condition: &str, href: Option<&str>) -> Self {
        let prefix = if ns_caldav { "C" } else { "D" };
        let inner = href.map(|h| format!("<D:href>{}</D:href>", escape(h))).unwrap_or_default();
        let el = if inner.is_empty() { format!("<{prefix}:{condition}/>") } else { format!("<{prefix}:{condition}>{inner}</{prefix}:{condition}>") };
        Fail {
            status,
            body: Some(format!("{}<D:error xmlns:D=\"DAV:\" xmlns:C=\"{CALDAV}\">{el}</D:error>", wx::HEAD)),
        }
    }

    fn not_found() -> Self {
        Fail::new(StatusCode::NOT_FOUND)
    }

    fn read_only() -> Self {
        Fail::cond(StatusCode::FORBIDDEN, false, "need-privileges", None)
    }

    fn internal(e: impl std::fmt::Display) -> Self {
        tracing::warn!(error = %e, "CalDAV: database error");
        Fail::new(StatusCode::INTERNAL_SERVER_ERROR)
    }

    fn into_response(self) -> Response {
        match self.body {
            Some(b) => {
                let mut r = (self.status, b).into_response();
                r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/xml; charset=utf-8"));
                r
            }
            None => self.status.into_response(),
        }
    }
}

fn share_fail(e: ShareError) -> Fail {
    match e {
        ShareError::Db(e) => Fail::internal(e),
        _ => Fail::not_found(),
    }
}

type Res = Result<Response, Fail>;

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

/// What a path names.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    Principal,
    Home,
    Coll(String),
    Resource(String, String),
}

/// The target of a path below `/dav/` for `login` (`None`: 404).
fn target(path: &str, login: &str) -> Option<Target> {
    let rest = path.strip_prefix("/dav/")?;
    let segs: Vec<String> = rest.split('/').filter(|s| !s.is_empty()).map(crate::webdav::path::decode).collect::<Option<_>>()?;
    let mine = |l: &String| l.trim().eq_ignore_ascii_case(login.trim());
    match segs.as_slice() {
        [p, l] if p == "principals" && mine(l) => Some(Target::Principal),
        [c, l] if c == "calendars" && mine(l) => Some(Target::Home),
        [c, l, coll] if c == "calendars" && mine(l) => Some(Target::Coll(coll.clone())),
        [c, l, coll, name] if c == "calendars" && mine(l) => Some(Target::Resource(coll.clone(), name.clone())),
        _ => None,
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim)
}

/// The ETags an `If-Match` lists (`*` as is).
fn if_match(headers: &HeaderMap) -> Option<Vec<String>> {
    let raw = header(headers, "if-match")?;
    Some(raw.split(',').map(|t| t.trim().trim_start_matches("W/").trim_matches('"').to_string()).filter(|t| !t.is_empty()).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    Zero,
    One,
    Infinity,
}

fn depth(headers: &HeaderMap) -> Result<Depth, Fail> {
    match header(headers, "depth") {
        Some("0") => Ok(Depth::Zero),
        Some("1") => Ok(Depth::One),
        None => Ok(Depth::Infinity),
        Some(d) if d.eq_ignore_ascii_case("infinity") => Ok(Depth::Infinity),
        Some(_) => Err(Fail::new(StatusCode::BAD_REQUEST)),
    }
}

async fn read_body(body: Body, max: usize) -> Result<Vec<u8>, Fail> {
    axum::body::to_bytes(body, max).await.map(|b| b.to_vec()).map_err(|_| Fail::new(StatusCode::PAYLOAD_TOO_LARGE))
}

fn multistatus(body: String) -> Response {
    let mut res = (StatusCode::MULTI_STATUS, body).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/xml; charset=utf-8"));
    res
}

/// Calendar data put into one answer so far (see [`MAX_RESPONSE_BYTES`]).
#[derive(Default)]
struct Budget(usize);

impl Budget {
    /// Counts an object; `false`: the answer is over the limit with it.
    fn spend(&mut self, body: Option<&str>) -> bool {
        self.0 += body.map_or(0, str::len);
        self.0 <= MAX_RESPONSE_BYTES
    }
}

/// 507 for an answer that would carry more than [`MAX_RESPONSE_BYTES`].
fn too_much() -> Fail {
    Fail::cond(StatusCode::INSUFFICIENT_STORAGE, false, "number-of-matches-within-limits", None)
}

fn status_response(href: &str, status: &str) -> String {
    format!("<D:response><D:href>{}</D:href><D:status>HTTP/1.1 {status}</D:status></D:response>", escape(href))
}

// ---------------------------------------------------------------------------
// Collections
// ---------------------------------------------------------------------------

/// What the caller may do in a collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Own,
    Read,
    Write,
}

/// A calendar collection as reached for this request.
#[derive(Debug, Clone)]
struct Coll {
    /// The path segment.
    name: String,
    /// `calendars.id` in the database that holds it.
    cal_id: i64,
    display: String,
    color: String,
    order: i64,
    access: Access,
    owner_login: String,
    owner_hash: String,
    /// Who may organize its events now (`sharing::Organizers`).
    organizers: sharing::Organizers,
    is_default: bool,
    /// The calendar's newest change, and the highest pruned one.
    ctag: i64,
    pruned: i64,
}

impl Coll {
    fn writable(&self) -> bool {
        self.access != Access::Read
    }

    fn sync_token(&self) -> String {
        format!("{TOKEN_PREFIX}{}/{}", self.name, self.ctag.max(self.pruned))
    }
}

fn own_coll(c: &Connection, uid: &str, login: &str, user_hash: &str, writers: &HashMap<String, Vec<String>>) -> crate::db::DbResult<Option<Coll>> {
    let row: Option<(i64, String, String, i64, bool)> = c
        .query_row("SELECT id, name, color, position, is_default FROM calendars WHERE uid = ?1", [uid], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? != 0))
        })
        .optional()?;
    let Some((id, name, color, position, is_default)) = row else { return Ok(None) };
    let (ctag, pruned) = store::sync_state(c, id)?;
    Ok(Some(Coll {
        name: uid.to_string(),
        cal_id: id,
        display: if name.is_empty() { "Rave".to_string() } else { name },
        color,
        order: position,
        access: Access::Own,
        owner_login: login.to_string(),
        owner_hash: user_hash.to_string(),
        organizers: sharing::Organizers { owner: login.to_string(), members: writers.get(uid).cloned().unwrap_or_default() },
        is_default,
        ctag,
        pruned,
    }))
}

fn shared_coll(c: &Connection, s: &sharing::Shared) -> crate::db::DbResult<Coll> {
    let (ctag, pruned) = store::sync_state(c, s.calendar_id)?;
    let name = if s.name.is_empty() { "Rave" } else { &s.name };
    Ok(Coll {
        name: format!("{SHARED}{}", s.share.id),
        cal_id: s.calendar_id,
        display: format!("{name} ({})", s.owner_name),
        color: s.color(),
        order: 1000,
        access: if s.share.role == sharing::Role::Write { Access::Write } else { Access::Read },
        owner_login: s.share.owner_login.clone(),
        owner_hash: s.share.owner_hash.clone(),
        organizers: s.organizers.clone(),
        is_default: false,
        ctag,
        pruned,
    })
}


struct Ctx {
    services: Services,
    login: String,
    user_hash: String,
    base: String,
    /// The app password (scheduling sends as its user).
    token: VerifiedToken,
    /// The address-book home ([`addressbook_home_href`]), on the principal
    /// when the app password reaches contacts too.
    contacts_home: Option<String>,
}

impl Ctx {
    fn principal(&self) -> String {
        principal_href(&self.base, &self.login)
    }

    fn home(&self) -> String {
        format!("{}/dav/calendars/{}/", self.base, enc(&self.login))
    }

    fn box_href(&self, b: SchedBox) -> String {
        self.coll_href(match b {
            SchedBox::Inbox => INBOX,
            SchedBox::Outbox => OUTBOX,
        })
    }

    fn coll_href(&self, coll: &str) -> String {
        format!("{}{}/", self.home(), enc(coll))
    }

    fn res_href(&self, coll: &str, name: &str) -> String {
        format!("{}{}", self.coll_href(coll), enc(name))
    }

    /// Where a collection's events are, for scheduling.
    fn place(&self, coll: &Coll) -> sched::Place {
        match coll.name.strip_prefix(SHARED) {
            Some(share) if coll.access != Access::Own => sched::Place::Shared(share.to_string()),
            _ => sched::Place::Own,
        }
    }

    fn env(&self) -> sharing::Env {
        sharing::Env::of(&self.services)
    }
}

// ---------------------------------------------------------------------------
// Entry
// ---------------------------------------------------------------------------

/// A request below `/dav/principals/` or `/dav/calendars/`, its app
/// password checked (scope `calendar:dav`) by `crate::webdav`.
pub async fn handle(services: Services, token: VerifiedToken, req: Request) -> Response {
    let Some(_slot) = rate::in_flight().enter(&token.id) else {
        let mut res = StatusCode::TOO_MANY_REQUESTS.into_response();
        res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
        return res;
    };
    if !rate::global().take(&token.id) {
        let mut res = StatusCode::TOO_MANY_REQUESTS.into_response();
        res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
        return res;
    }
    let base = services.config.base_path.as_deref().unwrap_or_default().trim_end_matches('/').to_string();
    let path = req.uri().path().to_string();
    let Some(target) = target(&path, &token.login) else { return StatusCode::NOT_FOUND.into_response() };
    let contacts_home = addressbook_home_for(&services.config, &token, &base);
    let ctx = Ctx { services, login: token.login.clone(), user_hash: token.user_hash.clone(), base, token: token.clone(), contacts_home };
    let method = req.method().as_str().to_string();
    let sched_box = |c: &str| match c {
        INBOX => Some(SchedBox::Inbox),
        OUTBOX => Some(SchedBox::Outbox),
        _ => None,
    };
    let result = match (method.as_str(), &target) {
        ("POST", Target::Coll(c)) if c == OUTBOX => ctx.outbox_post(req).await,
        ("PROPFIND", Target::Coll(c) | Target::Resource(c, _)) if tasks::is_tasks(c) => ctx.tasks_propfind(&target, req).await,
        ("PROPPATCH", Target::Coll(c)) if tasks::is_tasks(c) => ctx.tasks_proppatch(c, req).await,
        ("REPORT", Target::Coll(c)) if tasks::is_tasks(c) => ctx.tasks_report(c, req).await,
        ("GET" | "HEAD", Target::Resource(c, n)) if tasks::is_tasks(c) => ctx.tasks_get(c, n, method == "HEAD").await,
        ("PUT", Target::Resource(c, n)) if tasks::is_tasks(c) => ctx.tasks_put(c, n, req).await,
        ("DELETE", Target::Resource(c, n)) if tasks::is_tasks(c) => ctx.tasks_delete(c, n, req.headers()).await,
        // A task list is removed in Rave, never by a phone's sync.
        ("DELETE", Target::Coll(c)) if tasks::is_tasks(c) => Err(Fail::new(StatusCode::FORBIDDEN)),
        ("PROPFIND", Target::Coll(c)) if sched_box(c).is_some() => ctx.propfind_box(sched_box(c).unwrap_or(SchedBox::Inbox), req).await,
        ("REPORT", Target::Coll(c)) if sched_box(c).is_some() => ctx.report_box(c).await,
        ("PROPFIND", _) => ctx.propfind(&target, req).await,
        ("PROPPATCH", Target::Coll(c)) => ctx.proppatch(c, req).await,
        ("REPORT", Target::Coll(c)) => ctx.report(c, req).await,
        ("REPORT", _) => Err(Fail::cond(StatusCode::FORBIDDEN, false, "supported-report", None)),
        ("GET" | "HEAD", Target::Resource(c, n)) => ctx.get(c, n, method == "HEAD").await,
        ("PUT", Target::Resource(c, n)) => ctx.put(c, n, req).await,
        ("DELETE", Target::Resource(c, n)) => ctx.delete(c, n, req.headers()).await,
        ("DELETE", Target::Coll(c)) => ctx.delete_coll(c).await,
        ("MKCALENDAR" | "MKCOL", Target::Coll(c)) => ctx.mkcalendar(c, method == "MKCOL", req).await,
        ("GET" | "HEAD" | "PROPPATCH" | "DELETE" | "PUT" | "MKCALENDAR" | "MKCOL", _) => Err(Fail::new(StatusCode::FORBIDDEN)),
        _ => {
            let mut r = StatusCode::METHOD_NOT_ALLOWED.into_response();
            r.headers_mut().insert(header::ALLOW, HeaderValue::from_static(ALLOW));
            Ok(r)
        }
    };
    result.unwrap_or_else(Fail::into_response)
}

impl Ctx {
    /// Runs `f` on the database holding collection `name` (the user's own,
    /// or the owner's of a calendar shared with them, read again now).
    async fn with_coll<T: Send + 'static>(
        &self,
        name: &str,
        f: impl FnOnce(&Connection, &Coll) -> Result<T, Fail> + Send + 'static,
    ) -> Result<(Coll, T), Fail> {
        if let Some(share) = name.strip_prefix(SHARED) {
            let (_, out) = sharing::on_shared_calendar(&self.env(), &self.user_hash, share, move |c, s| {
                let coll = shared_coll(c, s)?;
                Ok(f(c, &coll).map(|t| (coll, t)))
            })
            .await
            .map_err(share_fail)?;
            return out;
        }
        let writers = sharing::writers_of(&self.env(), &self.user_hash).await.map_err(share_fail)?;
        let (uid, login, hash) = (name.to_string(), self.login.clone(), self.user_hash.clone());
        crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, move |c| {
            let Some(coll) = own_coll(c, &uid, &login, &hash, &writers)? else { return Ok::<_, String>(Err(Fail::not_found())) };
            Ok(f(c, &coll).map(|t| (coll, t)))
        })
        .await
        .map_err(Fail::internal)?
    }

    /// Every collection of the home: own calendars, then shared ones.
    async fn collections(&self) -> Result<Vec<Coll>, Fail> {
        let writers = sharing::writers_of(&self.env(), &self.user_hash).await.map_err(share_fail)?;
        let (login, hash) = (self.login.clone(), self.user_hash.clone());
        let mut out = crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, move |c| {
            let uids: Vec<String> = crate::db::calendars::list(c).map_err(|e| e.to_string())?.into_iter().map(|cal| cal.uid).collect();
            let mut out = Vec::new();
            for uid in uids {
                out.extend(own_coll(c, &uid, &login, &hash, &writers)?);
            }
            Ok::<_, String>(out)
        })
        .await
        .map_err(Fail::internal)?;
        let shared = sharing::shared_for_dav(&self.env(), &self.user_hash).await.map_err(share_fail)?;
        for (i, s) in shared.into_iter().enumerate() {
            match self.with_coll(&format!("{SHARED}{}", s.share.id), |_, _| Ok(())).await {
                Ok((mut coll, ())) => {
                    coll.order = 1000 + i as i64;
                    out.push(coll);
                }
                Err(e) if e.status == StatusCode::NOT_FOUND => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Tell open Rave windows (the owner's and members') that a calendar changed.
    async fn changed(&self, coll: &Coll, removed: bool) {
        let (changed, gone) = if removed { (vec![], vec![coll.cal_id]) } else { (vec![coll.cal_id], vec![]) };
        sharing::changed(&self.env(), &self.services.event_bus, &coll.owner_hash, &changed, &gone).await;
    }

    // -----------------------------------------------------------------------
    // PROPFIND
    // -----------------------------------------------------------------------

    async fn propfind(&self, target: &Target, req: Request) -> Res {
        let d = depth(req.headers())?;
        let body = read_body(req.into_body(), MAX_XML).await?;
        let wanted = wx::propfind(&body).map_err(|_| Fail::new(StatusCode::BAD_REQUEST))?;
        let finite = || {
            if d == Depth::Infinity { Err(Fail::cond(StatusCode::FORBIDDEN, false, "propfind-finite-depth", None)) } else { Ok(()) }
        };
        let mut responses = Vec::new();
        match target {
            Target::Principal => responses.push(self.response(self.principal(), &Kind::Principal, &wanted)),
            Target::Home => {
                finite()?;
                responses.push(self.response(self.home(), &Kind::Home, &wanted));
                if d == Depth::One {
                    for c in self.collections().await? {
                        responses.push(self.response(self.coll_href(&c.name), &Kind::Coll(&c), &wanted));
                    }
                    for t in self.task_colls().await? {
                        responses.push(self.response(self.coll_href(&t.name), &Kind::Tasks(&t), &wanted));
                    }
                }
            }
            Target::Coll(name) => {
                finite()?;
                let one = d == Depth::One;
                let data = wants_data(&wanted);
                let (coll, items) = self
                    .with_coll(name, move |c, coll| {
                        if !one {
                            return Ok(Vec::new());
                        }
                        let list = store::list(c, coll.cal_id).map_err(Fail::internal)?;
                        let mut budget = Budget::default();
                        list.into_iter()
                            .map(|r| {
                                let body = if data { render(c, coll, &r.master_id)? } else { None };
                                if !budget.spend(body.as_deref()) {
                                    return Err(too_much());
                                }
                                Ok((r, body))
                            })
                            .collect::<Result<Vec<_>, Fail>>()
                    })
                    .await?;
                responses.push(self.response(self.coll_href(&coll.name), &Kind::Coll(&coll), &wanted));
                for (r, body) in &items {
                    let kind = Kind::Resource { etag: &r.etag, data: body.as_deref() };
                    responses.push(self.response(self.res_href(&coll.name, &r.name), &kind, &wanted));
                }
            }
            Target::Resource(coll, name) => {
                let (n, data) = (name.clone(), wants_data(&wanted));
                let (coll, (r, body)) = self
                    .with_coll(coll, move |c, coll| {
                        let r = store::find(c, coll.cal_id, &n).map_err(Fail::internal)?.ok_or_else(Fail::not_found)?;
                        let body = if data { render(c, coll, &r.master_id)? } else { None };
                        Ok((r, body))
                    })
                    .await?;
                let kind = Kind::Resource { etag: &r.etag, data: body.as_deref() };
                responses.push(self.response(self.res_href(&coll.name, &r.name), &kind, &wanted));
            }
        }
        Ok(multistatus(write_all(&responses, "")))
    }
}

/// A resource as a client gets it.
fn render(c: &Connection, coll: &Coll, master_id: &str) -> Result<Option<String>, Fail> {
    let Some(l) = store::load(c, coll.cal_id, master_id).map_err(Fail::internal)? else { return Ok(None) };
    Ok(l.render(&coll.organizers))
}

/// `If-Match` / `If-None-Match: *` against the resource's current ETag (`None`: not there).
fn check_preconditions(current: Option<&str>, if_match: Option<&[String]>, if_none_match_any: bool) -> Result<(), Fail> {
    let failed = Fail::new(StatusCode::PRECONDITION_FAILED);
    if if_none_match_any && current.is_some() {
        return Err(failed);
    }
    if let Some(tags) = if_match {
        match current {
            None => return Err(failed),
            Some(cur) if !tags.iter().any(|t| t == "*" || t == cur) => return Err(failed),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::collections::{hex_color, new_coll_name_ok, palette_color};

    #[test]
    fn paths_name_targets_of_the_login() {
        let l = "alice@example.com";
        assert_eq!(target("/dav/principals/alice@example.com/", l), Some(Target::Principal));
        assert_eq!(target("/dav/principals/ALICE%40example.com", l), Some(Target::Principal));
        assert_eq!(target("/dav/calendars/alice@example.com/", l), Some(Target::Home));
        assert_eq!(target("/dav/calendars/alice@example.com/abc/", l), Some(Target::Coll("abc".into())));
        assert_eq!(target("/dav/calendars/alice@example.com/abc/x%20y.ics", l), Some(Target::Resource("abc".into(), "x y.ics".into())));
        assert_eq!(target("/dav/calendars/bob@example.com/", l), None);
        assert_eq!(target("/dav/calendars/", l), None);
        assert_eq!(target("/dav/calendars/alice@example.com/a/b/c", l), None);
        assert!(is_caldav_path("/dav/calendars/x") && is_caldav_path("/dav/principals") && !is_caldav_path("/dav/calendarsx") && !is_caldav_path("/dav/files/"));
    }

    #[test]
    fn collection_names_and_colours() {
        assert!(new_coll_name_ok("4F1C2D7E-AAAA-BBBB-CCCC-123456789ABC"));
        assert!(!new_coll_name_ok("s-abc") && !new_coll_name_ok("S-abc") && !new_coll_name_ok("a/b") && !new_coll_name_ok("inbox") && !new_coll_name_ok(""));
        assert_eq!(hex_color("red"), "#EF4444FF");
        assert_eq!(palette_color("#EF4444FF"), Some("red"));
        assert_eq!(palette_color("#ef4444"), Some("red"));
        assert_eq!(palette_color("red"), None);
        assert_eq!(enc("alice@example.com"), "alice@example.com");
    }

    #[test]
    fn preconditions() {
        assert!(check_preconditions(None, None, true).is_ok());
        assert!(check_preconditions(Some("a"), None, true).is_err());
        assert!(check_preconditions(Some("a"), Some(&["a".into()]), false).is_ok());
        assert!(check_preconditions(Some("a"), Some(&["b".into()]), false).is_err());
        assert!(check_preconditions(None, Some(&["*".into()]), false).is_err());
        assert!(check_preconditions(Some("a"), Some(&["*".into()]), false).is_ok());
    }
}
