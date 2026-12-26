//! Rave as a CardDAV server (#15) for phones and desktop address books
//! (DAVx⁵, iOS/macOS Contacts, Thunderbird): the user's contacts, two-way.
//!
//! ```text
//! /.well-known/carddav                    301 -> {base}/dav/
//! /dav/principals/{login}/                principal (addressbook-home-set; the
//!                                         CalDAV server's when the app
//!                                         password reaches calendars too)
//! /dav/addressbooks/{login}/              address-book home (Depth 1: the books)
//! /dav/addressbooks/{login}/contacts/     Rave's own contacts and groups
//! /dav/addressbooks/{login}/book-{id}/    an address book of a calendar &
//!                                         contacts account or a Google account
//! /dav/addressbooks/{login}/{book}/{id}.vcf  one contact (or group)
//! ```
//!
//! - **Auth**: HTTP Basic, the login and an app password with
//!   [`SCOPE_CONTACTS_DAV`] (Settings → Apps & access), checked by
//!   `crate::webdav` before this module is reached; the account password
//!   never works. `{login}` must be the token's login (else 404).
//! - **Address books** ([`store`]): Rave's own contacts (`contacts`, first,
//!   so a client that shows one book shows these), then one per address book
//!   Rave syncs (the Contacts list's books), read-only when its server does
//!   not let the user write or Rave cannot reach that kind of account here.
//!   A contact is in one book only (one an address book's card took over is
//!   in that book).
//! - **Writes** go through `contacts::write` as the contact form's do: an
//!   address book's contact is written to its server first (CardDAV: only
//!   what changed, the rest of its card stays; Google: its fields), a
//!   refusal there is the client's (412 for a change made there meanwhile).
//!   What Rave does not read of a card (nicknames, URLs, IM handles, ...) is
//!   kept for CardDAV books (the lines a client added or removed are added
//!   to or taken out of the card at its server) and for Rave's own contacts
//!   (`own_cards`, with a `UID` other than the card's name; see [`store`]),
//!   not for Google's. Another contact with the main address: 409. A
//!   group card (Apple's or vCard 4.0's) in `contacts` is a Rave group; its
//!   members of Rave's own are set from it.
//! - **Sync** ([`sync`]): ETags hash what is served; tokens are numbers in a
//!   change log per book in the user's database, so they outlive restarts;
//!   one the log no longer answers (pruned) gets `valid-sync-token` and the
//!   client syncs again from the start.
//! - **Limits**: the CalDAV server's per app password (shared:
//!   `caldav_server::rate`), cards ≤ 2 MB, XML bodies ≤ 256 kB, multiget
//!   ≤ 1000 hrefs, 16 MB of cards per answer (sync-collection is cut with a
//!   token to go on from, other reports 507). Off with
//!   `CARDDAV_SERVER_ENABLED=false`; always off in the demo.
//!
//! [`SCOPE_CONTACTS_DAV`]: crate::auth::app_tokens::SCOPE_CONTACTS_DAV

pub mod store;
pub mod sync;
pub mod xml;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::app::AppServices;
use crate::auth::app_tokens::VerifiedToken;
use crate::contacts::vcard;
use crate::dav::escape;
use crate::error::AppError;
use crate::webdav::xml::{self as wx, Name, Propfind};
use store::{Coll, Item, Source};
use xml::{CARDDAV, CS};

/// The DAV classes and CardDAV features this server offers (OPTIONS).
pub const DAV_HEADER: &str = "1, 3, addressbook, extended-mkcol";
pub const ALLOW: &str = "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, PROPPATCH, REPORT";
/// The same with the CalDAV server's, for `/dav/` and the principal when both are on.
const DAV_HEADER_BOTH: &str = "1, 3, calendar-access, calendar-auto-schedule, addressbook, extended-mkcol";
const ALLOW_BOTH: &str = "OPTIONS, GET, HEAD, PUT, DELETE, POST, PROPFIND, PROPPATCH, REPORT, MKCALENDAR, MKCOL";
/// Largest XML request body.
const MAX_XML: usize = 256 * 1024;
/// Largest card a client may write (a photo of a megabyte as base64, and the rest).
pub const MAX_CARD_BYTES: usize = 2 * 1024 * 1024;
/// Card data in one answer: a REPORT or PROPFIND over it is refused with
/// 507, a sync-collection is cut with a token to go on from.
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const CONTENT_TYPE: &str = "text/vcard; charset=utf-8";

/// Whether `path` (below `BASE_PATH`) is the CardDAV server's own.
pub fn is_carddav_path(path: &str) -> bool {
    path == "/dav/addressbooks" || path.starts_with("/dav/addressbooks/")
}

/// Whether `path` is below `/dav/principals` (the CalDAV and CardDAV servers' both).
pub fn is_principal_path(path: &str) -> bool {
    path == "/dav/principals" || path.starts_with("/dav/principals/")
}

/// OPTIONS: answered without credentials (clients probe first). With the
/// CalDAV server's features too when it is on (`/dav/`, the principal).
pub fn options(calendars: bool) -> Response {
    let mut res = StatusCode::OK.into_response();
    let h = res.headers_mut();
    h.insert("dav", HeaderValue::from_static(if calendars { DAV_HEADER_BOTH } else { DAV_HEADER }));
    h.insert(header::ALLOW, HeaderValue::from_static(if calendars { ALLOW_BOTH } else { ALLOW }));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
    res
}

/// `/.well-known/carddav` (RFC 6764): 301 to `{BASE_PATH}/dav/`. Any
/// method; no credentials. 404 when the CardDAV server is off and in the demo.
pub async fn well_known(axum::Extension(config): axum::Extension<Arc<crate::config::AppConfig>>) -> Response {
    if !config.carddav_server_on() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let base = config.base_path.as_deref().unwrap_or_default().trim_end_matches('/');
    let mut res = StatusCode::MOVED_PERMANENTLY.into_response();
    if let Ok(v) = HeaderValue::from_str(&format!("{base}/dav/")) {
        res.headers_mut().insert(header::LOCATION, v);
    }
    res
}

/// A path segment written into an href (`@` kept, as clients expect).
fn enc(s: &str) -> String {
    crate::webdav::path::encode(s).replace("%40", "@")
}

fn home_href(base: &str, login: &str) -> String {
    format!("{base}/dav/addressbooks/{}/", enc(login))
}

/// The address-book home for the principal: when the CardDAV server is on
/// and the app password reaches contacts.
pub fn home_for(config: &crate::config::AppConfig, token: &VerifiedToken, base: &str) -> Option<String> {
    (config.carddav_server_on() && crate::auth::app_tokens::is_carddav(&token.scope)).then(|| home_href(base, &token.login))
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

    /// A precondition: `D:name` or `C:name` (CardDAV).
    fn cond(status: StatusCode, carddav: bool, condition: &str) -> Self {
        let prefix = if carddav { "C" } else { "D" };
        Fail { status, body: Some(format!("{}<D:error xmlns:D=\"DAV:\" xmlns:C=\"{CARDDAV}\"><{prefix}:{condition}/></D:error>", wx::HEAD)) }
    }

    fn not_found() -> Self {
        Fail::new(StatusCode::NOT_FOUND)
    }

    fn read_only() -> Self {
        Fail::cond(StatusCode::FORBIDDEN, false, "need-privileges")
    }

    fn invalid_card() -> Self {
        Fail::cond(StatusCode::FORBIDDEN, true, "valid-address-data")
    }

    fn internal(e: impl std::fmt::Display) -> Self {
        tracing::warn!(error = %e, "CardDAV: database error");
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

/// A refused contact write (`contacts::write`) as the client's answer.
fn write_fail(e: AppError) -> Fail {
    use crate::error::codes;
    match (e.status_code(), e.error_code()) {
        (_, codes::CONTACT_CONFLICT) => Fail::new(StatusCode::PRECONDITION_FAILED),
        (StatusCode::BAD_REQUEST, _) => Fail::invalid_card(),
        (StatusCode::CONFLICT, _) => Fail::new(StatusCode::CONFLICT),
        (StatusCode::NOT_FOUND, _) => Fail::not_found(),
        (StatusCode::FORBIDDEN, _) => Fail::read_only(),
        (StatusCode::SERVICE_UNAVAILABLE | StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT, _) => {
            tracing::info!(error = %e.message(), "CardDAV: an address book's server refused a write");
            Fail::new(StatusCode::BAD_GATEWAY)
        }
        (status, _) if status.is_server_error() => Fail::internal(e.message()),
        (status, _) => Fail::new(status),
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
        [c, l] if c == "addressbooks" && mine(l) => Some(Target::Home),
        [c, l, coll] if c == "addressbooks" && mine(l) => Some(Target::Coll(coll.clone())),
        [c, l, coll, name] if c == "addressbooks" && mine(l) => Some(Target::Resource(coll.clone(), name.clone())),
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

fn too_much() -> Fail {
    Fail::cond(StatusCode::INSUFFICIENT_STORAGE, false, "number-of-matches-within-limits")
}

fn status_response(href: &str, status: &str) -> String {
    format!("<D:response><D:href>{}</D:href><D:status>HTTP/1.1 {status}</D:status></D:response>", escape(href))
}

fn write_all(responses: &[wx::Response], extra: &str) -> String {
    let mut out = String::from(xml::MULTISTATUS_OPEN);
    for r in responses {
        wx::write_response(&mut out, r);
    }
    out.push_str(extra);
    out.push_str(wx::MULTISTATUS_CLOSE);
    out
}

/// Card data put into one answer so far (see [`MAX_RESPONSE_BYTES`]).
#[derive(Default)]
struct Budget(usize);

impl Budget {
    /// Counts a card; `false`: the answer is over the limit with it.
    fn spend(&mut self, body: Option<&str>) -> bool {
        self.0 += body.map_or(0, str::len);
        self.0 <= MAX_RESPONSE_BYTES
    }
}

fn wants_data(p: &Propfind) -> bool {
    matches!(p, Propfind::Props(n) | Propfind::All(n) if n.iter().any(|n| n.ns == CARDDAV && n.local == "address-data"))
}

// ---------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------

/// What a property is asked of.
enum Kind<'a> {
    Principal,
    Home,
    Coll(&'a Coll, &'a sync::Pos),
    Resource { etag: &'a str, data: Option<&'a str> },
}

const PRIV_READ: &str = "<D:privilege><D:read/></D:privilege><D:privilege><D:read-current-user-privilege-set/></D:privilege>";
const PRIV_WRITE: &str = "<D:privilege><D:write/></D:privilege><D:privilege><D:write-content/></D:privilege><D:privilege><D:write-properties/></D:privilege><D:privilege><D:bind/></D:privilege><D:privilege><D:unbind/></D:privilege>";

struct Ctx {
    services: AppServices,
    login: String,
    user_hash: String,
    base: String,
}

impl Ctx {
    fn principal(&self) -> String {
        crate::caldav_server::principal_href(&self.base, &self.login)
    }

    fn home(&self) -> String {
        home_href(&self.base, &self.login)
    }

    fn coll_href(&self, coll: &str) -> String {
        format!("{}{}/", self.home(), enc(coll))
    }

    fn res_href(&self, coll: &str, name: &str) -> String {
        format!("{}{}", self.coll_href(coll), enc(name))
    }

    fn live(kind: &Kind) -> Vec<Name> {
        let d = |l: &str| Name::dav(l);
        let c = |l: &str| xml::name(CARDDAV, l);
        match kind {
            Kind::Principal => vec![d("resourcetype"), d("displayname"), d("current-user-principal"), d("principal-URL"), d("owner"), c("addressbook-home-set")],
            Kind::Home => vec![d("resourcetype"), d("displayname"), d("owner"), d("current-user-principal"), d("current-user-privilege-set")],
            Kind::Coll(..) => vec![
                d("resourcetype"),
                d("displayname"),
                d("owner"),
                d("current-user-principal"),
                d("current-user-privilege-set"),
                d("supported-report-set"),
                d("sync-token"),
                xml::name(CS, "getctag"),
                c("addressbook-description"),
                c("supported-address-data"),
                c("max-resource-size"),
            ],
            Kind::Resource { .. } => vec![d("resourcetype"), d("getetag"), d("getcontenttype")],
        }
    }

    fn href_el(h: &str) -> String {
        format!("<D:href>{}</D:href>", escape(h))
    }

    /// One property's XML, `None`: not there.
    fn prop(&self, kind: &Kind, n: &Name) -> Option<String> {
        let me = self.principal();
        let p = |inner: String, tag: &str| Some(format!("<{tag}>{inner}</{tag}>"));
        match (n.ns.as_str(), n.local.as_str(), kind) {
            ("DAV:", "current-user-principal", _) => p(Self::href_el(&me), "D:current-user-principal"),
            ("DAV:", "resourcetype", Kind::Principal) => Some("<D:resourcetype><D:collection/><D:principal/></D:resourcetype>".into()),
            ("DAV:", "resourcetype", Kind::Home) => Some("<D:resourcetype><D:collection/></D:resourcetype>".into()),
            ("DAV:", "resourcetype", Kind::Coll(..)) => Some("<D:resourcetype><D:collection/><C:addressbook/></D:resourcetype>".into()),
            ("DAV:", "resourcetype", Kind::Resource { .. }) => Some("<D:resourcetype/>".into()),
            ("DAV:", "displayname", Kind::Principal | Kind::Home) => p(escape(&self.login), "D:displayname"),
            ("DAV:", "displayname", Kind::Coll(c, _)) => p(escape(&clean(&c.display)), "D:displayname"),
            ("DAV:", "principal-URL", Kind::Principal) => p(Self::href_el(&me), "D:principal-URL"),
            ("DAV:", "owner", Kind::Principal | Kind::Home | Kind::Coll(..)) => p(Self::href_el(&me), "D:owner"),
            ("DAV:", "current-user-privilege-set", Kind::Home) => p(PRIV_READ.into(), "D:current-user-privilege-set"),
            ("DAV:", "current-user-privilege-set", Kind::Coll(c, _)) => {
                p(if c.writable { format!("{PRIV_READ}{PRIV_WRITE}") } else { PRIV_READ.to_string() }, "D:current-user-privilege-set")
            }
            ("DAV:", "supported-report-set", Kind::Coll(..)) => p(
                ["<C:addressbook-multiget/>", "<C:addressbook-query/>", "<D:sync-collection/>"]
                    .iter()
                    .map(|r| format!("<D:supported-report><D:report>{r}</D:report></D:supported-report>"))
                    .collect(),
                "D:supported-report-set",
            ),
            ("DAV:", "sync-token", Kind::Coll(c, pos)) => p(escape(&sync::token(&c.name, &pos.epoch, pos.seq)), "D:sync-token"),
            ("DAV:", "getetag", Kind::Resource { etag, .. }) => p(format!("\"{}\"", escape(etag)), "D:getetag"),
            ("DAV:", "getcontenttype", Kind::Resource { .. }) => p(CONTENT_TYPE.into(), "D:getcontenttype"),
            (CARDDAV, "addressbook-home-set", Kind::Principal) => p(Self::href_el(&self.home()), "C:addressbook-home-set"),
            (CARDDAV, "addressbook-description", Kind::Coll(c, _)) => p(escape(&clean(&c.description)), "C:addressbook-description"),
            (CARDDAV, "supported-address-data", Kind::Coll(..)) => {
                p("<C:address-data-type content-type=\"text/vcard\" version=\"3.0\"/>".into(), "C:supported-address-data")
            }
            (CARDDAV, "max-resource-size", Kind::Coll(..)) => p(MAX_CARD_BYTES.to_string(), "C:max-resource-size"),
            (CARDDAV, "address-data", Kind::Resource { data: Some(d), .. }) => p(escape(&clean(d)), "C:address-data"),
            (CS, "getctag", Kind::Coll(_, pos)) => p(escape(&pos.tag()), "CS:getctag"),
            _ => None,
        }
    }

    fn response(&self, href: String, kind: &Kind, wanted: &Propfind) -> wx::Response {
        let mut r = wx::Response { href, found: Vec::new(), missing: Vec::new(), other: Vec::new() };
        match wanted {
            Propfind::Names => r.found = Self::live(kind).iter().map(Name::empty).collect(),
            Propfind::All(include) => {
                for n in Self::live(kind).iter().chain(include.iter()) {
                    match self.prop(kind, n) {
                        Some(x) if !r.found.contains(&x) => r.found.push(x),
                        Some(_) => {}
                        None => r.missing.push(n.clone()),
                    }
                }
            }
            Propfind::Props(names) => {
                for n in names {
                    match self.prop(kind, n) {
                        Some(x) => r.found.push(x),
                        None => r.missing.push(n.clone()),
                    }
                }
            }
        }
        r
    }

    fn item_response(&self, coll: &Coll, item: &Item, data: Option<&str>, props: &Propfind) -> wx::Response {
        self.response(self.res_href(&coll.name, &item.name), &Kind::Resource { etag: &item.etag, data }, props)
    }
}

/// Text as XML allows it (cards stored before control characters were kept out).
fn clean(s: &str) -> std::borrow::Cow<'_, str> {
    if s.chars().all(xml_char) {
        std::borrow::Cow::Borrowed(s)
    } else {
        std::borrow::Cow::Owned(s.chars().map(|c| if xml_char(c) { c } else { ' ' }).collect())
    }
}

fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{FFFE}' && c != '\u{FFFF}')
}

// ---------------------------------------------------------------------------
// Entry
// ---------------------------------------------------------------------------

/// A request below `/dav/addressbooks/` (or the principal, for an app
/// password that reaches contacts and not calendars), its app password
/// checked (scope `contacts:dav`) by `crate::webdav`.
pub async fn handle(services: AppServices, token: VerifiedToken, req: Request) -> Response {
    use crate::caldav_server::rate;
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
    let ctx = Ctx { services, login: token.login.clone(), user_hash: token.user_hash.clone(), base };
    let method = req.method().as_str().to_string();
    let result = match (method.as_str(), &target) {
        ("PROPFIND", _) => ctx.propfind(&target, req).await,
        ("PROPPATCH", Target::Coll(c)) => ctx.proppatch(c, req).await,
        ("REPORT", Target::Coll(c)) => ctx.report(c, req).await,
        ("REPORT", _) => Err(Fail::cond(StatusCode::FORBIDDEN, false, "supported-report")),
        ("GET" | "HEAD", Target::Resource(c, n)) => ctx.get(c, n, method == "HEAD").await,
        ("PUT", Target::Resource(c, n)) => ctx.put(c, n, req).await,
        ("DELETE", Target::Resource(c, n)) => ctx.delete(c, n, req.headers()).await,
        // Address books are Rave's and its accounts': none is made or removed here.
        ("GET" | "HEAD" | "PROPPATCH" | "DELETE" | "PUT" | "MKCOL", _) => Err(Fail::new(StatusCode::FORBIDDEN)),
        _ => {
            let mut r = StatusCode::METHOD_NOT_ALLOWED.into_response();
            r.headers_mut().insert(header::ALLOW, HeaderValue::from_static(ALLOW));
            Ok(r)
        }
    };
    result.unwrap_or_else(Fail::into_response)
}

impl Ctx {
    /// Runs `f` on the user's database.
    async fn db<T: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String> + Send + 'static) -> Result<T, Fail> {
        crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.user_hash, f).await.map_err(Fail::internal)
    }

    /// Whether Rave can write to an address book's account here.
    fn reachable(&self, source: Source) -> bool {
        use crate::contacts::address_books::BookOwner;
        match source {
            Source::Own => true,
            Source::Book { id: _, google } => {
                let books = crate::contacts::books::global(&self.services.db_pool_manager);
                // The account's id does not matter for whether its kind is served.
                books.serves(if google { BookOwner::Google(0) } else { BookOwner::CalDav(0) })
            }
        }
    }

    fn fix_access(&self, mut coll: Coll) -> Coll {
        coll.writable = coll.writable && self.reachable(coll.source);
        coll
    }

    /// Every address book, as the user may use it here.
    async fn collections(&self) -> Result<Vec<Coll>, Fail> {
        let list = self.db(store::collections).await?;
        Ok(list.into_iter().map(|c| self.fix_access(c)).collect())
    }

    /// An address book with its cards (404: none of that name).
    async fn with_items(&self, name: &str) -> Result<(Coll, Vec<Item>), Fail> {
        let n = name.to_string();
        let found = self
            .db(move |c| {
                let Some(coll) = store::collection(c, &n)? else { return Ok(None) };
                let items = store::list(c, &coll)?;
                Ok(Some((coll, items)))
            })
            .await?;
        let (coll, items) = found.ok_or_else(Fail::not_found)?;
        Ok((self.fix_access(coll), items))
    }

    /// An address book with its cards and its sync log brought up to them (404: none of that name).
    async fn with_logged(&self, name: &str) -> Result<(Coll, Vec<Item>, sync::Pos), Fail> {
        let n = name.to_string();
        let found = self
            .db(move |c| {
                let Some(coll) = store::collection(c, &n)? else { return Ok(None) };
                let (items, pos) = store::list_logged(c, &coll)?;
                Ok(Some((coll, items, pos)))
            })
            .await?;
        let (coll, items, pos) = found.ok_or_else(Fail::not_found)?;
        Ok((self.fix_access(coll), items, pos))
    }

    /// Bodies of cards (photos added), under the answer's budget (507 over it).
    async fn bodies(&self, items: Vec<Item>) -> Result<Vec<(Item, String)>, Fail> {
        let out = self
            .db(move |c| {
                let mut budget = Budget::default();
                let mut out = Vec::with_capacity(items.len());
                for i in items {
                    let b = store::body(c, &i)?;
                    if !budget.spend(Some(&b)) {
                        return Ok(None);
                    }
                    out.push((i, b));
                }
                Ok(Some(out))
            })
            .await?;
        out.ok_or_else(too_much)
    }

    // -----------------------------------------------------------------------
    // PROPFIND, PROPPATCH
    // -----------------------------------------------------------------------

    async fn propfind(&self, target: &Target, req: Request) -> Res {
        let d = depth(req.headers())?;
        let body = read_body(req.into_body(), MAX_XML).await?;
        let wanted = wx::propfind(&body).map_err(|_| Fail::new(StatusCode::BAD_REQUEST))?;
        let finite = || if d == Depth::Infinity { Err(Fail::cond(StatusCode::FORBIDDEN, false, "propfind-finite-depth")) } else { Ok(()) };
        let mut responses = Vec::new();
        match target {
            Target::Principal => responses.push(self.response(self.principal(), &Kind::Principal, &wanted)),
            Target::Home => {
                finite()?;
                responses.push(self.response(self.home(), &Kind::Home, &wanted));
                if d == Depth::One {
                    let colls = self.collections().await?;
                    let names: Vec<String> = colls.iter().map(|c| c.name.clone()).collect();
                    self.db(move |c| sync::forget_others(c, &names)).await?;
                    for c in colls {
                        let (coll, _, pos) = self.with_logged(&c.name).await?;
                        responses.push(self.response(self.coll_href(&coll.name), &Kind::Coll(&coll, &pos), &wanted));
                    }
                }
            }
            Target::Coll(name) => {
                finite()?;
                let (coll, items, pos) = self.with_logged(name).await?;
                responses.push(self.response(self.coll_href(&coll.name), &Kind::Coll(&coll, &pos), &wanted));
                if d == Depth::One {
                    if wants_data(&wanted) {
                        for (i, b) in self.bodies(items).await? {
                            responses.push(self.item_response(&coll, &i, Some(b.as_str()), &wanted));
                        }
                    } else {
                        for i in &items {
                            responses.push(self.item_response(&coll, i, None, &wanted));
                        }
                    }
                }
            }
            Target::Resource(coll, name) => {
                let (coll, items) = self.with_items(coll).await?;
                let item = items.into_iter().find(|i| i.name == *name).ok_or_else(Fail::not_found)?;
                if wants_data(&wanted) {
                    let (i, b) = self.bodies(vec![item]).await?.remove(0);
                    responses.push(self.item_response(&coll, &i, Some(b.as_str()), &wanted));
                } else {
                    responses.push(self.item_response(&coll, &item, None, &wanted));
                }
            }
        }
        Ok(multistatus(write_all(&responses, "")))
    }

    /// PROPPATCH of an address book: nothing is kept (names come from Rave
    /// and the accounts); `DAV:` properties are refused, others (clients'
    /// own colours and orders) accepted.
    async fn proppatch(&self, name: &str, req: Request) -> Res {
        let body = read_body(req.into_body(), MAX_XML).await?;
        let names = wx::proppatch(&body).map_err(|_| Fail::new(StatusCode::BAD_REQUEST))?;
        let (coll, _) = self.with_items(name).await?;
        let (refused, ok): (Vec<Name>, Vec<Name>) = names.into_iter().partition(|n| n.is_dav() || n.ns == CARDDAV);
        let mut r = wx::Response { href: self.coll_href(&coll.name), found: Vec::new(), missing: Vec::new(), other: Vec::new() };
        if refused.is_empty() {
            r.other.push(("HTTP/1.1 200 OK", ok));
        } else {
            r.other.push(("HTTP/1.1 403 Forbidden", refused));
            if !ok.is_empty() {
                r.other.push(("HTTP/1.1 424 Failed Dependency", ok));
            }
        }
        Ok(multistatus(write_all(&[r], "")))
    }

    // -----------------------------------------------------------------------
    // GET, PUT, DELETE
    // -----------------------------------------------------------------------

    async fn get(&self, coll: &str, name: &str, head: bool) -> Res {
        let (_, items) = self.with_items(coll).await?;
        let item = items.into_iter().find(|i| i.name == name).ok_or_else(Fail::not_found)?;
        let (item, body) = self.bodies(vec![item]).await?.remove(0);
        let len = body.len();
        let mut res = if head { StatusCode::OK.into_response() } else { (StatusCode::OK, body).into_response() };
        let h = res.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE));
        if head {
            h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
        }
        if let Ok(v) = HeaderValue::from_str(&format!("\"{}\"", item.etag)) {
            h.insert(header::ETAG, v);
        }
        Ok(res)
    }

    async fn put(&self, coll_name: &str, name: &str, req: Request) -> Res {
        let id = store::id_of(name).ok_or_else(|| Fail::new(StatusCode::FORBIDDEN))?.to_string();
        let headers = req.headers().clone();
        let body = read_body(req.into_body(), MAX_CARD_BYTES).await?;
        let sent = String::from_utf8(body).map_err(|_| Fail::invalid_card())?;
        let card = vcard::parse(&sent).ok_or_else(Fail::invalid_card)?;
        let (coll, items) = self.with_items(coll_name).await?;
        if !coll.writable {
            return Err(Fail::read_only());
        }
        let existing = items.into_iter().find(|i| i.name == name);
        check_preconditions(existing.as_ref().map(|i| i.etag.as_str()), if_match(&headers).as_deref(), header(&headers, "if-none-match").is_some_and(|v| v == "*"))?;
        if existing.is_none() {
            let i = id.clone();
            if self.db(move |c| store::taken(c, &i)).await?.is_some() {
                // The id is a contact's or group's in another book (or of another kind).
                return Err(Fail::cond(StatusCode::FORBIDDEN, true, "no-uid-conflict"));
            }
        }
        let is_group = card.is_group;
        if let Some(e) = &existing
            && e.group != is_group
        {
            return Err(Fail::cond(StatusCode::FORBIDDEN, true, "valid-address-data"));
        }
        let created = existing.is_none();
        if is_group {
            if coll.source != Source::Own {
                // Groups of accounts' books are their servers'; Rave does not write them.
                return Err(Fail::cond(StatusCode::FORBIDDEN, true, "supported-address-data"));
            }
            let (gid, gname, members) = (id.clone(), card.fields.shown_name(), store::group_members(&sent));
            let refusal = self.db(move |c| store::put_group(c, &gid, &gname, &members)).await?;
            match refusal {
                Ok(_) => {}
                Err(store::GroupRefusal::NameTaken) => return Err(Fail::new(StatusCode::CONFLICT)),
                Err(store::GroupRefusal::Unnamed) => return Err(Fail::invalid_card()),
            }
        } else {
            self.put_contact(&coll, &id, existing.as_ref(), &card, &sent).await?;
        }
        // The card is written as Rave keeps it, which is seldom what was sent:
        // no ETag, so the client fetches it.
        Ok(if created { StatusCode::CREATED } else { StatusCode::NO_CONTENT }.into_response())
    }

    async fn put_contact(&self, coll: &Coll, id: &str, existing: Option<&Item>, card: &vcard::Card, sent: &str) -> Result<(), Fail> {
        use crate::contacts::write::{self, Replacing};
        let pool = &self.services.db_pool_manager;
        let i = id.to_string();
        let had = if existing.is_some() { self.db(move |c| crate::db::contacts::get_contact(c, &i).map_err(String::from)).await? } else { None };
        let book = match coll.source {
            Source::Own => None,
            Source::Book { id, .. } => Some(id),
        };
        let input = contact_input(card, had.as_ref(), id, book);
        let saved = write::save_contact(&self.user_hash, pool, input, Replacing::Never).await.map_err(write_fail)?;
        match coll.source {
            Source::Own => {
                let (cid, photo, raw, uid) = (saved.id.clone(), card.photo.clone(), sent.to_string(), card.uid.clone());
                self.db(move |c| {
                    store::put_own_photo(c, &cid, photo.as_ref(), &raw)?;
                    store::put_own_card(c, &cid, uid.as_deref(), &raw)
                })
                .await?;
            }
            Source::Book { google, .. } => {
                if had.is_none() {
                    let (from, to) = (saved.id.clone(), id.to_string());
                    self.db(move |c| store::rename_contact(c, &from, &to)).await?;
                }
                // What Rave does not read of the card, for a CardDAV book: the
                // lines the client added go onto the card at its server, those
                // it took out come off.
                if !google {
                    let before = existing.map(|e| e.card.clone()).unwrap_or_default();
                    let added = vcard::lacking_lines(&before, &vcard::unread_lines(sent));
                    let removed = if before.is_empty() { Vec::new() } else { vcard::lacking_lines(sent, &vcard::unread_lines(&before)) };
                    let books = crate::contacts::books::global(pool);
                    let carry = |items| crate::contacts::books::Carried { items, ..Default::default() };
                    let target = id.to_string();
                    if !added.is_empty() {
                        books.apply_carry(&self.user_hash, &target, &carry(added)).await.map_err(|e| write_fail(write::contact_refusal(e)))?;
                    }
                    if !removed.is_empty() {
                        books.drop_carried(&self.user_hash, &target, &carry(removed)).await.map_err(|e| write_fail(write::contact_refusal(e)))?;
                    }
                }
            }
        }
        Ok(())
    }

    async fn delete(&self, coll_name: &str, name: &str, headers: &HeaderMap) -> Res {
        let (coll, items) = self.with_items(coll_name).await?;
        if !coll.writable {
            return Err(Fail::read_only());
        }
        let item = items.into_iter().find(|i| i.name == name).ok_or_else(Fail::not_found)?;
        check_preconditions(Some(&item.etag), if_match(headers).as_deref(), false)?;
        if item.group {
            let id = item.id.clone();
            self.db(move |c| crate::db::contact_groups::delete_group(c, &id).map_err(String::from)).await?;
        } else {
            crate::contacts::write::delete_contact(&self.services.db_pool_manager, &self.user_hash, &item.id).await.map_err(write_fail)?;
        }
        Ok(StatusCode::NO_CONTENT.into_response())
    }

    // -----------------------------------------------------------------------
    // REPORT
    // -----------------------------------------------------------------------

    async fn report(&self, name: &str, req: Request) -> Res {
        let body = read_body(req.into_body(), MAX_XML).await?;
        let report = xml::report(&body).map_err(|e| match e {
            xml::BadXml::Invalid => Fail::new(StatusCode::BAD_REQUEST),
            xml::BadXml::UnsupportedFilter => Fail::cond(StatusCode::FORBIDDEN, true, "supported-filter"),
            xml::BadXml::UnsupportedCollation => Fail::cond(StatusCode::FORBIDDEN, true, "supported-collation"),
        })?;
        match report {
            xml::Report::Multiget { props, hrefs } => self.multiget(name, props, hrefs).await,
            xml::Report::Query { props, filter, limit } => self.query(name, props, filter, limit).await,
            xml::Report::Sync { props, token, limit } => self.sync(name, props, token, limit).await,
            xml::Report::Other => Err(Fail::cond(StatusCode::FORBIDDEN, false, "supported-report")),
        }
    }

    /// Responses for cards, with their data when asked for.
    async fn item_responses(&self, coll: &Coll, items: Vec<Item>, props: &Propfind) -> Result<Vec<wx::Response>, Fail> {
        if wants_data(props) {
            Ok(self.bodies(items).await?.iter().map(|(i, b)| self.item_response(coll, i, Some(b.as_str()), props)).collect())
        } else {
            Ok(items.iter().map(|i| self.item_response(coll, i, None, props)).collect())
        }
    }

    async fn multiget(&self, name: &str, props: Propfind, hrefs: Vec<String>) -> Res {
        let (coll, items) = self.with_items(name).await?;
        let mine = |h: &str| -> Option<String> {
            let path = crate::webdav::path::local_path(h, &self.base)?;
            match target(path, &self.login)? {
                Target::Resource(c, n) if c == name => Some(n),
                _ => None,
            }
        };
        let by_name: HashMap<&str, &Item> = items.iter().map(|i| (i.name.as_str(), i)).collect();
        let mut wanted = Vec::new();
        let mut missing = String::new();
        let mut done: HashSet<String> = HashSet::new();
        for h in &hrefs {
            match mine(h).and_then(|n| by_name.get(n.as_str()).copied()) {
                Some(i) if done.insert(i.name.clone()) => wanted.push(i.clone()),
                Some(_) => {}
                None => missing.push_str(&status_response(h, "404 Not Found")),
            }
        }
        let responses = self.item_responses(&coll, wanted, &props).await?;
        Ok(multistatus(write_all(&responses, &missing)))
    }

    async fn query(&self, name: &str, props: Propfind, filter: xml::Filter, limit: Option<usize>) -> Res {
        let (coll, items) = self.with_items(name).await?;
        // Filters see the card as sent, but for the photo.
        let mut hits: Vec<Item> = items.into_iter().filter(|i| filter.test(&store::values(&i.card))).collect();
        let mut extra = String::new();
        if let Some(l) = limit.filter(|l| *l < hits.len()) {
            hits.truncate(l);
            extra = format!(
                "<D:response><D:href>{}</D:href><D:status>HTTP/1.1 507 Insufficient Storage</D:status><D:error><D:number-of-matches-within-limits/></D:error></D:response>",
                escape(&self.coll_href(&coll.name))
            );
        }
        let responses = self.item_responses(&coll, hits, &props).await?;
        Ok(multistatus(write_all(&responses, &extra)))
    }

    /// sync-collection (RFC 6578) from the book's change log ([`sync`]):
    /// the cards added or changed since the token, and those removed, oldest
    /// change first. Over the answer's budget (or the client's limit), it is
    /// cut with a token for the last change sent.
    async fn sync(&self, name: &str, props: Propfind, token: String, limit: Option<usize>) -> Res {
        // `Err`: not a token of this book's (refused once the book is known to be there).
        let from: Result<Option<(String, i64)>, ()> =
            if token.is_empty() { Ok(None) } else { sync::parse_token(&token, name).map(|(e, s)| Some((e.to_string(), s))).ok_or(()) };
        let mut last = from.as_ref().ok().and_then(Option::as_ref).map_or(0, |(_, s)| *s);
        let n = name.to_string();
        let found = self
            .db(move |c| {
                let Some(coll) = store::collection(c, &n)? else { return Ok(None) };
                let (items, pos) = store::list_logged(c, &coll)?;
                let changes = match &from {
                    // The first sync: every card, in the log's order.
                    Ok(None) => Some(sync::since(c, &coll.name, 0, pos.seq)?.into_iter().filter(|ch| ch.etag.is_some()).collect::<Vec<_>>()),
                    Ok(Some((epoch, seq))) if pos.answers(epoch, *seq) => Some(sync::since(c, &coll.name, *seq, pos.seq)?),
                    _ => None,
                };
                Ok(Some((coll, items, pos, changes)))
            })
            .await?;
        let (coll, items, pos, changes) = found.ok_or_else(Fail::not_found)?;
        let coll = self.fix_access(coll);
        let changes = changes.ok_or_else(|| Fail::cond(StatusCode::FORBIDDEN, false, "valid-sync-token"))?;
        let mut by_name: HashMap<String, Item> = items.into_iter().map(|i| (i.name.clone(), i)).collect();
        // The changes up to the client's limit of cards.
        let mut truncated = false;
        let mut kept: Vec<(sync::Change, Option<Item>)> = Vec::new();
        let mut cards = 0;
        for ch in changes {
            let item = if ch.etag.is_some() {
                let Some(i) = by_name.remove(&ch.name) else { continue };
                if limit.is_some_and(|l| cards >= l.max(1)) {
                    truncated = true;
                    break;
                }
                cards += 1;
                Some(i)
            } else {
                None
            };
            kept.push((ch, item));
        }
        // Their data up to the budget, one card at least.
        let data = wants_data(&props);
        let wanted: Vec<Item> = kept.iter().filter_map(|(_, i)| i.clone()).collect();
        let bodies: Vec<Option<String>> = if data {
            self.db(move |c| {
                let mut budget = Budget::default();
                let mut out = Vec::new();
                for i in wanted {
                    let b = store::body(c, &i)?;
                    if !budget.spend(Some(&b)) && !out.is_empty() {
                        break;
                    }
                    out.push(Some(b));
                }
                Ok(out)
            })
            .await?
        } else {
            wanted.iter().map(|_| None).collect()
        };
        let mut bodies = bodies.into_iter();
        let mut responses: Vec<wx::Response> = Vec::new();
        let mut extra = String::new();
        for (ch, item) in kept {
            match item {
                Some(i) => {
                    let Some(b) = bodies.next() else {
                        truncated = true;
                        break;
                    };
                    responses.push(self.item_response(&coll, &i, b.as_deref(), &props));
                }
                None => extra.push_str(&status_response(&self.res_href(&coll.name, &ch.name), "404 Not Found")),
            }
            last = ch.seq;
        }
        if truncated {
            extra.push_str(&format!(
                "<D:response><D:href>{}</D:href><D:status>HTTP/1.1 507 Insufficient Storage</D:status><D:error><D:number-of-matches-within-limits/></D:error></D:response>",
                escape(&self.coll_href(&coll.name))
            ));
        } else {
            last = pos.seq;
        }
        extra.push_str(&format!("<D:sync-token>{}</D:sync-token>", escape(&sync::token(&coll.name, &pos.epoch, last))));
        Ok(multistatus(write_all(&responses, &extra)))
    }
}

/// What a client's card of a contact saves (`contacts::write::save_contact`):
/// its fields, and what Rave keeps of the contact it had (`had`). `book`: the
/// address book it is put into, `None` for Rave's own.
pub(crate) fn contact_input(card: &vcard::Card, had: Option<&crate::db::contacts::Contact>, id: &str, book: Option<i64>) -> crate::contacts::write::ContactInput {
    use crate::contacts::write::ContactInput;
    let f = card.fields.clone().cleaned();
    let mut emails = f.emails.clone();
    let first = if emails.is_empty() { Default::default() } else { emails.remove(0) };
    // An address book's new contact gets an id of Rave's (and is renamed
    // below); one of Rave's own the client's.
    let new_id = match (had, book) {
        (Some(h), _) => Some(h.id.clone()),
        (None, None) => Some(id.to_string()),
        (None, Some(_)) => None,
    };
    ContactInput {
        id: new_id,
        email: first.value,
        name: f.name.clone(),
        company: f.company.clone(),
        notes: f.notes.clone(),
        // The star is Rave's own: a phone does not change it.
        is_favorite: None,
        last_contacted: had.and_then(|h| h.last_contacted.clone()),
        contact_count: had.map_or(0, |h| h.contact_count),
        source: had.map_or_else(|| "manual".to_string(), |h| h.source.clone()),
        created_at: had.map(|h| h.created_at.clone()).unwrap_or_default(),
        updated_at: String::new(),
        email_kind: first.kind,
        birthday: f.birthday.clone(),
        addresses: f.addresses.clone(),
        phones: f.phones.clone(),
        emails,
        book_id: if had.is_none() { book } else { None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_name_targets_of_the_login() {
        let l = "alice@example.com";
        assert_eq!(target("/dav/principals/alice@example.com/", l), Some(Target::Principal));
        assert_eq!(target("/dav/addressbooks/ALICE%40example.com/", l), Some(Target::Home));
        assert_eq!(target("/dav/addressbooks/alice@example.com/contacts/", l), Some(Target::Coll("contacts".into())));
        assert_eq!(target("/dav/addressbooks/alice@example.com/book-3/x.vcf", l), Some(Target::Resource("book-3".into(), "x.vcf".into())));
        assert_eq!(target("/dav/addressbooks/bob@example.com/", l), None);
        assert_eq!(target("/dav/addressbooks/alice@example.com/a/b/c", l), None);
        assert!(is_carddav_path("/dav/addressbooks/x") && is_carddav_path("/dav/addressbooks") && !is_carddav_path("/dav/addressbooksx"));
        assert!(is_principal_path("/dav/principals/x") && !is_principal_path("/dav/principalsx"));
    }

    #[test]
    fn preconditions_and_clean_text() {
        assert!(check_preconditions(None, None, true).is_ok());
        assert!(check_preconditions(Some("a"), None, true).is_err());
        assert!(check_preconditions(Some("a"), Some(&["a".into()]), false).is_ok());
        assert!(check_preconditions(None, Some(&["*".into()]), false).is_err());
        assert_eq!(clean("a\u{1}b"), "a b");
        assert_eq!(clean("plain"), "plain");
    }
}
