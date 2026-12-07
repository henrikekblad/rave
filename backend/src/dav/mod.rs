//! WebDAV for the CalDAV and CardDAV clients: requests with the account's
//! credentials, and the XML that comes back.
//!
//! - **Credentials stay with the account's origins.** A [`DavSession`] holds
//!   the origins (scheme, host, port) the user's server lives at, found when
//!   the account was added. Every request goes to one of them, or is refused
//!   before anything is sent; credentials are never attached to anything else.
//!   Redirects are not followed, except while discovering an account, and
//!   then only within those origins, or over https to another host of the
//!   same registrable domain (iCloud's `pNN-caldav.icloud.com`), which then
//!   joins the account's origins. https never leads to http.
//! - **Auth:** Basic over https (sent at once), Digest (MD5, `qop=auth`) when
//!   the server asks for it (Baïkal's long-time default); over plain http
//!   (a listed private host) nothing is sent until the server says which.
//!   A 401 after that is a wrong password: no retries.
//! - **XML** through `roxmltree`: no DTDs, so no entities to expand; bodies
//!   are capped before parsing; elements matched by namespace and local name,
//!   never by prefix. Request bodies are fixed templates with escaped values.

pub mod collection;

use std::collections::HashMap;
use std::sync::Mutex;

use base64::Engine;
use md5::{Digest as _, Md5};

use crate::calendar::http::{codes, status_fail_of, Answer, CalendarHttp, FetchFail};

pub const NS_DAV: &str = "DAV:";
pub const NS_CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
pub const NS_CS: &str = "http://calendarserver.org/ns/";
pub const NS_APPLE: &str = "http://apple.com/ns/ical/";
pub const NS_CARDDAV: &str = "urn:ietf:params:xml:ns:carddav";

/// Largest answer to a discovery request.
pub const MAX_DISCOVERY_BYTES: usize = 2 * 1024 * 1024;
/// Largest listing or multiget answer (a DOM costs several times this).
pub const MAX_LISTING_BYTES: usize = 10 * 1024 * 1024;
/// Redirects followed while discovering.
const MAX_HOPS: usize = 5;

// ---------------------------------------------------------------------------
// XML
// ---------------------------------------------------------------------------

/// Text for an XML body.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// One property of a response, read into what the client uses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Prop {
    pub ns: String,
    pub name: String,
    /// All text inside, trimmed (an etag, a name, calendar data).
    pub text: String,
    /// DAV:href elements inside (a principal, a home set).
    pub hrefs: Vec<String>,
    /// Elements inside, as (namespace, local name) (resource types, privileges).
    pub elements: Vec<(String, String)>,
    /// `name` attributes of `comp` elements inside (supported components).
    pub comps: Vec<String>,
}

impl Prop {
    pub fn has(&self, ns: &str, name: &str) -> bool {
        self.elements.iter().any(|(n, l)| n == ns && l == name)
    }
}

/// One `response` of a multistatus.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub href: String,
    /// The response's own status (`HTTP/1.1 404 Not Found`), when given.
    pub status: Option<u16>,
    /// Properties found (2xx propstat).
    pub props: Vec<Prop>,
}

impl Item {
    pub fn prop(&self, ns: &str, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.ns == ns && p.name == name)
    }

    pub fn text(&self, ns: &str, name: &str) -> Option<&str> {
        self.prop(ns, name).map(|p| p.text.as_str()).filter(|t| !t.is_empty())
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Multistatus {
    pub items: Vec<Item>,
    /// The top-level sync-token (a sync-collection report).
    pub sync_token: Option<String>,
}

fn status_code(text: &str) -> Option<u16> {
    // "HTTP/1.1 200 OK"
    text.split_whitespace().nth(1)?.parse().ok()
}

fn is(node: &roxmltree::Node<'_, '_>, ns: &str, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name && node.tag_name().namespace() == Some(ns)
}

fn text_of(node: &roxmltree::Node<'_, '_>) -> String {
    node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect::<String>().trim().to_string()
}

/// Parse a 207 multistatus body.
pub fn parse_multistatus(body: &[u8]) -> Result<Multistatus, FetchFail> {
    let bad = || FetchFail::new(codes::BAD_RESPONSE);
    let text = std::str::from_utf8(body).map_err(|_| bad())?;
    let doc = roxmltree::Document::parse(text).map_err(|_| bad())?;
    let root = doc.root_element();
    if !is(&root, NS_DAV, "multistatus") {
        return Err(bad());
    }
    let mut out = Multistatus::default();
    for child in root.children().filter(|n| n.is_element()) {
        if is(&child, NS_DAV, "sync-token") {
            out.sync_token = Some(text_of(&child)).filter(|t| !t.is_empty());
            continue;
        }
        if !is(&child, NS_DAV, "response") {
            continue;
        }
        let mut item = Item::default();
        for part in child.children().filter(|n| n.is_element()) {
            if is(&part, NS_DAV, "href") && item.href.is_empty() {
                item.href = text_of(&part);
            } else if is(&part, NS_DAV, "status") {
                item.status = status_code(&text_of(&part));
            } else if is(&part, NS_DAV, "propstat") {
                let ok = part.children().find(|n| is(n, NS_DAV, "status")).and_then(|s| status_code(&text_of(&s))).is_none_or(|c| (200..300).contains(&c));
                if !ok {
                    continue;
                }
                for prop in part.children().filter(|n| is(n, NS_DAV, "prop")) {
                    for p in prop.children().filter(|n| n.is_element()) {
                        item.props.push(read_prop(&p));
                    }
                }
            }
        }
        if !item.href.is_empty() {
            out.items.push(item);
        }
    }
    Ok(out)
}

fn read_prop(p: &roxmltree::Node<'_, '_>) -> Prop {
    let mut prop = Prop {
        ns: p.tag_name().namespace().unwrap_or_default().to_string(),
        name: p.tag_name().name().to_string(),
        text: text_of(p),
        ..Prop::default()
    };
    for d in p.descendants().skip(1).filter(|n| n.is_element()) {
        if is(&d, NS_DAV, "href") {
            prop.hrefs.push(text_of(&d));
        }
        if d.tag_name().name() == "comp"
            && let Some(name) = d.attribute("name")
        {
            prop.comps.push(name.to_ascii_uppercase());
        }
        if prop.elements.len() < 200 {
            prop.elements.push((d.tag_name().namespace().unwrap_or_default().to_string(), d.tag_name().name().to_string()));
        }
    }
    prop
}

/// PROPFIND bodies and REPORTs (fixed templates).
pub mod bodies {
    use super::escape;

    pub const PRINCIPAL: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:current-user-principal/><d:resourcetype/><c:calendar-home-set/></d:prop></d:propfind>"#;

    pub const HOME_SET: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-home-set/><d:displayname/></d:prop></d:propfind>"#;

    pub const CALENDARS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:a="http://apple.com/ns/ical/"><d:prop><d:resourcetype/><d:displayname/><a:calendar-color/><c:supported-calendar-component-set/><cs:getctag/><d:sync-token/><d:current-user-privilege-set/></d:prop></d:propfind>"#;

    pub const ETAGS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:getetag/><d:resourcetype/></d:prop></d:propfind>"#;

    pub fn sync_collection(token: Option<&str>) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<d:sync-collection xmlns:d="DAV:"><d:sync-token>{}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>"#,
            escape(token.unwrap_or_default())
        )
    }

    pub const CARD_PRINCIPAL: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:r="urn:ietf:params:xml:ns:carddav"><d:prop><d:current-user-principal/><d:resourcetype/><r:addressbook-home-set/></d:prop></d:propfind>"#;

    pub const CARD_HOME_SET: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:r="urn:ietf:params:xml:ns:carddav"><d:prop><r:addressbook-home-set/></d:prop></d:propfind>"#;

    pub const BOOKS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:prop><d:resourcetype/><d:displayname/><cs:getctag/><d:sync-token/><d:current-user-privilege-set/></d:prop></d:propfind>"#;

    pub fn card_multiget(hrefs: &[String]) -> String {
        let mut s = String::from(
            r#"<?xml version="1.0" encoding="utf-8"?>
<r:addressbook-multiget xmlns:d="DAV:" xmlns:r="urn:ietf:params:xml:ns:carddav"><d:prop><d:getetag/><r:address-data/></d:prop>"#,
        );
        for h in hrefs {
            s.push_str("<d:href>");
            s.push_str(&escape(h));
            s.push_str("</d:href>");
        }
        s.push_str("</r:addressbook-multiget>");
        s
    }

    pub fn multiget(hrefs: &[String]) -> String {
        let mut s = String::from(
            r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop>"#,
        );
        for h in hrefs {
            s.push_str("<d:href>");
            s.push_str(&escape(h));
            s.push_str("</d:href>");
        }
        s.push_str("</c:calendar-multiget>");
        s
    }
}

// ---------------------------------------------------------------------------
// Hrefs and origins
// ---------------------------------------------------------------------------

/// `https://host[:port]` of a URL (the default port left out).
pub fn origin_of(url: &url::Url) -> String {
    url.origin().ascii_serialization()
}

/// An href from a response resolved against the URL it came from.
pub fn resolve(base: &url::Url, href: &str) -> Option<url::Url> {
    let href = href.trim();
    if href.is_empty() || href.len() > 4096 || href.chars().any(char::is_control) {
        return None;
    }
    base.join(href).ok()
}

/// A path as compared between servers: percent-decoded (`%40` and `@` are
/// the same resource), without a trailing slash.
pub fn path_key(path: &str) -> String {
    let decoded = percent_decode(path);
    let trimmed = decoded.trim_end_matches('/');
    if trimmed.is_empty() { "/".to_string() } else { trimmed.to_string() }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = ((bytes[i + 1] as char).to_digit(16), (bytes[i + 2] as char).to_digit(16))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether discovery may move from the account's origins to `to`: https
/// only, and the same registrable domain as one of them (iCloud's home set
/// on `pNN-caldav.icloud.com`). IP addresses and unknown suffixes: never.
pub fn may_join(origins: &[String], to: &url::Url) -> bool {
    if to.scheme() != "https" {
        return false;
    }
    let Some(domain) = to.host_str().and_then(crate::smtp::identity::registrable_domain) else {
        return false;
    };
    origins.iter().filter_map(|o| url::Url::parse(o).ok()).any(|o| {
        o.scheme() == "https" && o.host_str().and_then(crate::smtp::identity::registrable_domain).is_some_and(|d| d == domain)
    })
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

/// A Digest challenge (RFC 7616, MD5 only).
#[derive(Debug, Clone, PartialEq)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    /// `qop=auth` offered (else the RFC 2069 form).
    pub qop_auth: bool,
    pub stale: bool,
}

/// The schemes a 401 offers.
#[derive(Debug, Default, PartialEq)]
pub struct Challenges {
    pub basic: bool,
    pub digest: Option<DigestChallenge>,
}

/// `key=value, key="quoted, value"` pairs of one challenge.
pub(crate) fn auth_params(s: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut chars = s.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let key: String = std::iter::from_fn(|| chars.next_if(|c| *c != '=' && *c != ',')).collect();
        if key.is_empty() {
            break;
        }
        if chars.next_if_eq(&'=').is_none() {
            continue;
        }
        let mut value = String::new();
        if chars.next_if_eq(&'"').is_some() {
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(n) = chars.next() {
                            value.push(n);
                        }
                    }
                    '"' => break,
                    c => value.push(c),
                }
            }
        } else {
            value = std::iter::from_fn(|| chars.next_if(|c| *c != ',')).collect::<String>().trim().to_string();
        }
        out.insert(key.trim().to_ascii_lowercase(), value);
    }
    out
}

/// Read the `WWW-Authenticate` headers of a 401.
pub fn parse_challenges(headers: &reqwest::header::HeaderMap) -> Challenges {
    let mut out = Challenges::default();
    for v in headers.get_all(reqwest::header::WWW_AUTHENTICATE).iter().filter_map(|v| v.to_str().ok()) {
        let v = v.trim();
        let (scheme, rest) = v.split_once(' ').unwrap_or((v, ""));
        if scheme.eq_ignore_ascii_case("basic") {
            out.basic = true;
        } else if scheme.eq_ignore_ascii_case("digest") {
            let p = auth_params(rest);
            let algorithm_ok = p.get("algorithm").is_none_or(|a| a.eq_ignore_ascii_case("md5"));
            if let (Some(realm), Some(nonce), true) = (p.get("realm"), p.get("nonce"), algorithm_ok) {
                out.digest = Some(DigestChallenge {
                    realm: realm.clone(),
                    nonce: nonce.clone(),
                    opaque: p.get("opaque").cloned(),
                    qop_auth: p.get("qop").is_some_and(|q| q.split(',').any(|x| x.trim().eq_ignore_ascii_case("auth"))),
                    stale: p.get("stale").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                });
            }
        }
    }
    out
}

fn md5_hex(s: &str) -> String {
    Md5::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The `Authorization: Digest ...` value for one request.
pub fn digest_header(user: &str, pass: &str, method: &str, uri: &str, ch: &DigestChallenge, nc: u32, cnonce: &str) -> String {
    let ha1 = md5_hex(&format!("{user}:{}:{pass}", ch.realm));
    let ha2 = md5_hex(&format!("{method}:{uri}"));
    let mut h = format!(r#"Digest username="{}", realm="{}", nonce="{}", uri="{}", algorithm=MD5"#, quote(user), quote(&ch.realm), quote(&ch.nonce), quote(uri));
    if ch.qop_auth {
        let nc = format!("{nc:08x}");
        let response = md5_hex(&format!("{ha1}:{}:{nc}:{cnonce}:auth:{ha2}", ch.nonce));
        h.push_str(&format!(r#", response="{response}", qop=auth, nc={nc}, cnonce="{}""#, quote(cnonce)));
    } else {
        let response = md5_hex(&format!("{ha1}:{}:{ha2}", ch.nonce));
        h.push_str(&format!(r#", response="{response}""#));
    }
    if let Some(o) = &ch.opaque {
        h.push_str(&format!(r#", opaque="{}""#, quote(o)));
    }
    h
}

/// How the session signs in.
#[derive(Debug, Clone, PartialEq)]
pub enum AuthState {
    /// Not known yet (a new account).
    Unknown,
    Basic,
    /// Digest; the last challenge and its nonce count, once one arrived.
    Digest(Option<(DigestChallenge, u32)>),
}

impl AuthState {
    /// What the database keeps: `basic`, `digest` or nothing.
    pub fn stored(&self) -> Option<&'static str> {
        match self {
            AuthState::Unknown => None,
            AuthState::Basic => Some("basic"),
            AuthState::Digest(_) => Some("digest"),
        }
    }

    pub fn from_stored(s: Option<&str>) -> Self {
        match s {
            Some("basic") => AuthState::Basic,
            Some("digest") => AuthState::Digest(None),
            _ => AuthState::Unknown,
        }
    }
}

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

/// Requests to one account's server with its credentials.
pub struct DavSession<'a> {
    http: &'a CalendarHttp,
    user: String,
    pass: String,
    origins: Mutex<Vec<String>>,
    auth: Mutex<AuthState>,
}

/// A WebDAV request.
pub struct Req<'b> {
    pub method: &'static str,
    pub url: url::Url,
    pub depth: Option<&'static str>,
    pub body: Option<&'b str>,
    pub max: usize,
}

impl<'a> DavSession<'a> {
    pub fn new(http: &'a CalendarHttp, user: &str, pass: &str, origins: Vec<String>, auth: AuthState) -> Self {
        DavSession { http, user: user.to_string(), pass: pass.to_string(), origins: Mutex::new(origins), auth: Mutex::new(auth) }
    }

    pub fn origins(&self) -> Vec<String> {
        self.origins.lock().unwrap().clone()
    }

    pub fn auth(&self) -> AuthState {
        self.auth.lock().unwrap().clone()
    }

    fn allowed(&self, url: &url::Url) -> bool {
        self.origins.lock().unwrap().iter().any(|o| *o == origin_of(url))
    }

    fn authorization(&self, method: &str, url: &url::Url) -> Option<String> {
        let mut auth = self.auth.lock().unwrap();
        match &mut *auth {
            AuthState::Basic => Some(basic(&self.user, &self.pass)),
            // Over TLS the usual case is tried at once; over plain http
            // nothing goes out before the server says how.
            AuthState::Unknown if url.scheme() == "https" => Some(basic(&self.user, &self.pass)),
            AuthState::Unknown => None,
            AuthState::Digest(Some((ch, nc))) => {
                *nc += 1;
                let uri = request_target(url);
                let cnonce = format!("{:016x}", rand::random::<u64>());
                Some(digest_header(&self.user, &self.pass, method, &uri, ch, *nc, &cnonce))
            }
            AuthState::Digest(None) => None,
        }
    }

    /// One request to the account's server (401 answered once with the
    /// scheme the server asks for). Not redirected; the status is the
    /// caller's to read. Refused before sending when the URL is not one of
    /// the account's origins.
    pub async fn send(&self, req: &Req<'_>) -> Result<Answer, FetchFail> {
        self.send_with(req, &[]).await
    }

    /// [`Self::send`] with more headers (`If-Match`, `Content-Type`...).
    /// Never redirected: a write answered with a redirect is the caller's
    /// to refuse.
    pub async fn send_with(&self, req: &Req<'_>, extra: &[(&'static str, String)]) -> Result<Answer, FetchFail> {
        if !self.allowed(&req.url) {
            return Err(FetchFail::new(codes::CROSS_ORIGIN));
        }
        let mut retried = false;
        loop {
            let mut headers: Vec<(&'static str, String)> = Vec::new();
            if let Some(d) = req.depth {
                headers.push(("depth", d.to_string()));
            }
            headers.extend(extra.iter().cloned());
            let sent_auth = self.authorization(req.method, &req.url);
            if let Some(a) = &sent_auth {
                headers.push(("authorization", a.clone()));
            }
            let answer = self.http.send_once(req.method, &req.url, &headers, req.body, req.max).await?;
            if answer.status != 401 {
                if sent_auth.is_some() {
                    let mut auth = self.auth.lock().unwrap();
                    if *auth == AuthState::Unknown {
                        *auth = AuthState::Basic;
                    }
                }
                return Ok(answer);
            }
            if retried {
                return Err(FetchFail::new(codes::AUTH));
            }
            let ch = parse_challenges(&answer.headers);
            let sent_digest = sent_auth.as_deref().is_some_and(|a| a.starts_with("Digest"));
            let mut auth = self.auth.lock().unwrap();
            match ch.digest {
                // Digest sent and refused, and not for an old nonce: a wrong password.
                Some(d) if sent_digest && !d.stale => return Err(FetchFail::new(codes::AUTH)),
                Some(d) => *auth = AuthState::Digest(Some((d, 0))),
                None if ch.basic && sent_auth.is_none() => *auth = AuthState::Basic,
                None => return Err(FetchFail::new(codes::AUTH)),
            }
            retried = true;
        }
    }

    /// A request while discovering: redirects followed (at most five) within
    /// the account's origins or to a host that may join them ([`may_join`]).
    /// Returns the answer and the URL it came from.
    pub async fn send_following(&self, mut req: Req<'_>) -> Result<(Answer, url::Url), FetchFail> {
        for _ in 0..=MAX_HOPS {
            let answer = self.send(&req).await?;
            if !(300..400).contains(&answer.status) || answer.status == 304 {
                return Ok((answer, req.url));
            }
            let location = answer
                .headers
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| status_fail_of(answer.status, &answer.headers))?;
            let next = req.url.join(location).map_err(|_| FetchFail::new(codes::BAD_URL).detail("redirect"))?;
            if req.url.scheme() == "https" && next.scheme() != "https" {
                return Err(FetchFail::new(codes::HTTP_NOT_ALLOWED).detail("redirect from https to http"));
            }
            if !self.allowed(&next) {
                if !may_join(&self.origins(), &next) {
                    return Err(FetchFail::new(codes::CROSS_ORIGIN));
                }
                self.origins.lock().unwrap().push(origin_of(&next));
            }
            req.url = next;
        }
        Err(FetchFail::new(codes::REDIRECTS))
    }

    /// Let discovery use a URL the server named (a principal or home set on
    /// another host of the same provider), or refuse it.
    pub fn admit(&self, url: &url::Url) -> Result<(), FetchFail> {
        if self.allowed(url) {
            return Ok(());
        }
        if may_join(&self.origins(), url) {
            self.origins.lock().unwrap().push(origin_of(url));
            return Ok(());
        }
        Err(FetchFail::new(codes::CROSS_ORIGIN))
    }
}

fn basic(user: &str, pass: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}")))
}

/// Path and query, as Digest signs them.
fn request_target(url: &url::Url) -> String {
    match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multistatus_reads_props_status_and_token() {
        let body = br#"<?xml version="1.0"?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:X="http://apple.com/ns/ical/">
  <D:response><D:href>/cal/home/</D:href>
    <D:propstat><D:prop><D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Home &amp; garden</D:displayname>
      <X:calendar-color>#FF2968FF</X:calendar-color>
      <C:supported-calendar-component-set><C:comp name="VEVENT"/><C:comp name="vtodo"/></C:supported-calendar-component-set>
    </D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
    <D:propstat><D:prop><D:sync-token/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat>
  </D:response>
  <D:response><D:href>/cal/home/gone.ics</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>
  <D:sync-token>http://example.com/ns/sync/7</D:sync-token>
</D:multistatus>"#;
        let ms = parse_multistatus(body).unwrap();
        assert_eq!(ms.sync_token.as_deref(), Some("http://example.com/ns/sync/7"));
        assert_eq!(ms.items.len(), 2);
        let home = &ms.items[0];
        assert!(home.prop(NS_DAV, "resourcetype").unwrap().has(NS_CALDAV, "calendar"));
        assert_eq!(home.text(NS_DAV, "displayname"), Some("Home & garden"));
        assert_eq!(home.text(NS_APPLE, "calendar-color"), Some("#FF2968FF"));
        assert_eq!(home.prop(NS_CALDAV, "supported-calendar-component-set").unwrap().comps, ["VEVENT", "VTODO"]);
        assert!(home.prop(NS_DAV, "sync-token").is_none(), "404 propstat left out");
        assert_eq!((ms.items[1].href.as_str(), ms.items[1].status), ("/cal/home/gone.ics", Some(404)));
    }

    #[test]
    fn prefixes_do_not_matter_namespaces_do() {
        let body = br#"<multistatus xmlns="DAV:"><response><href>/a</href><propstat><prop><displayname xmlns="urn:other">x</displayname><getetag>"1"</getetag></prop></propstat></response></multistatus>"#;
        let ms = parse_multistatus(body).unwrap();
        assert_eq!(ms.items[0].text(NS_DAV, "getetag"), Some("\"1\""));
        assert!(ms.items[0].text(NS_DAV, "displayname").is_none());
    }

    #[test]
    fn entity_bombs_and_doctypes_are_refused() {
        let bomb = br#"<?xml version="1.0"?>
<!DOCTYPE lolz [<!ENTITY lol "lol"><!ENTITY lol2 "&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;">]>
<d:multistatus xmlns:d="DAV:"><d:response><d:href>&lol2;</d:href></d:response></d:multistatus>"#;
        assert_eq!(parse_multistatus(bomb).unwrap_err().code, codes::BAD_RESPONSE);
        let xxe = br#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY e SYSTEM "file:///etc/passwd">]><d:multistatus xmlns:d="DAV:">&e;</d:multistatus>"#;
        assert_eq!(parse_multistatus(xxe).unwrap_err().code, codes::BAD_RESPONSE);
        assert_eq!(parse_multistatus(b"<html>login</html>").unwrap_err().code, codes::BAD_RESPONSE);
    }

    #[test]
    fn templates_escape_values() {
        let b = bodies::multiget(&["/c/a&b.ics".to_string()]);
        assert!(b.contains("<d:href>/c/a&amp;b.ics</d:href>"));
        assert!(bodies::sync_collection(Some("x<y")).contains("x&lt;y"));
        assert!(bodies::sync_collection(None).contains("<d:sync-token></d:sync-token>"));
    }

    #[test]
    fn paths_compare_decoded() {
        assert_eq!(path_key("/dav/calendars/user%40example.com/home/"), "/dav/calendars/user@example.com/home");
        assert_eq!(path_key("/dav/calendars/user@example.com/home"), "/dav/calendars/user@example.com/home");
        assert_eq!(path_key("/a%2"), "/a%2");
        assert_eq!(path_key("/"), "/");
    }

    #[test]
    fn origins_join_only_within_the_registrable_domain_over_https() {
        let origins = vec!["https://caldav.icloud.com".to_string()];
        assert!(may_join(&origins, &url::Url::parse("https://p42-caldav.icloud.com:443/123/calendars/").unwrap()));
        assert!(!may_join(&origins, &url::Url::parse("http://p42-caldav.icloud.com/").unwrap()));
        assert!(!may_join(&origins, &url::Url::parse("https://icloud.com.example.net/").unwrap()));
        assert!(!may_join(&["http://127.0.0.1:5232".to_string()], &url::Url::parse("http://127.0.0.1:5233/").unwrap()));
        assert!(!may_join(&["https://192.168.1.2".to_string()], &url::Url::parse("https://192.168.1.3/").unwrap()));
    }

    #[test]
    fn challenges_and_digest() {
        let mut h = reqwest::header::HeaderMap::new();
        h.append("www-authenticate", r#"Digest realm="BaikalDAV", qop="auth", nonce="5f2b, x", opaque="abc""#.parse().unwrap());
        h.append("www-authenticate", "Basic realm=\"x\"".parse().unwrap());
        let ch = parse_challenges(&h);
        assert!(ch.basic);
        let d = ch.digest.unwrap();
        assert_eq!((d.realm.as_str(), d.nonce.as_str(), d.opaque.as_deref(), d.qop_auth, d.stale), ("BaikalDAV", "5f2b, x", Some("abc"), true, false));
        // RFC 2617 section 3.5's example.
        let rfc = DigestChallenge {
            realm: "testrealm@host.com".into(),
            nonce: "dcd98b7102dd2f0e8b11d0f600bfb0c093".into(),
            opaque: Some("5ccc069c403ebaf9f0171e9517f40e41".into()),
            qop_auth: true,
            stale: false,
        };
        let v = digest_header("Mufasa", "Circle Of Life", "GET", "/dir/index.html", &rfc, 1, "0a4f113b");
        assert!(v.contains(r#"response="6629fae49393a05397450978507c4ef1""#), "{v}");
        assert!(v.contains("nc=00000001"));
        // SHA-256 only: not offered as Digest.
        let mut h = reqwest::header::HeaderMap::new();
        h.append("www-authenticate", r#"Digest realm="r", nonce="n", algorithm=SHA-256"#.parse().unwrap());
        assert!(parse_challenges(&h).digest.is_none());
    }
}
