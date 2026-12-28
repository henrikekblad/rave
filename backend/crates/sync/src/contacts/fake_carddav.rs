//! A fake CardDAV server (with a calendar home too) in this process, at
//! `127.0.0.1` (allowlisted by the tests): discovery through the principal,
//! one address book with three cards, conditional writes, and switches for
//! refusals and lost answers. For this crate's tests and the server's
//! (feature `test-support`).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine;

use crate::dav::escape;

pub const USER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
pub const LOGIN: &str = "alex@example.com";
pub const PASSWORD: &str = "app-password-1";

pub const ANNA: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:anna\r\nFN:Anna Andersson\r\nN:Andersson;Anna;;;\r\n\
EMAIL;TYPE=INTERNET;TYPE=WORK:anna@work.example\r\nEMAIL;TYPE=INTERNET:anna@home.example\r\nTEL;TYPE=CELL:+46 70 1\r\n\
PHOTO;ENCODING=b;TYPE=JPEG:AAAA\r\nX-CUSTOM:kept\r\nEND:VCARD\r\n";
pub const BO: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:bo\r\nFN:Bo Berg\r\nEMAIL:bo@example.com\r\nORG:Berg AB\r\nEND:VCARD\r\n";
pub const NO_MAIL: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:plumber\r\nFN:The Plumber\r\nTEL:+46 8 555\r\nEND:VCARD\r\n";

pub struct Card {
    pub etag: u64,
    pub data: String,
}

pub struct Fake {
    pub cards: BTreeMap<String, Card>,
    pub ctag: u64,
    pub writable: bool,
    /// (method, name, If-Match, If-None-Match) of every write.
    pub writes: Vec<(String, String, Option<String>, Option<String>)>,
    /// The principal names no address-book home.
    pub no_books: bool,
    /// The next conditional PUT is refused once with 412 after the card was
    /// changed "elsewhere" to this.
    pub change_before_put: Option<String>,
    /// DELETEs refused (403), PUTs not.
    pub refuse_delete: bool,
    /// The next DELETE finds the card changed "elsewhere" to this first.
    pub change_before_delete: Option<String>,
    /// DELETEs are made but answered 500 (the answer lost).
    pub fail_after_delete: bool,
}

impl Fake {
    pub fn put(&mut self, name: &str, data: &str) {
        self.ctag += 1;
        let etag = self.cards.get(name).map_or(1, |c| c.etag + 1);
        self.cards.insert(name.into(), Card { etag, data: data.into() });
    }
}

pub type Shared = Arc<Mutex<Fake>>;

pub fn ms(inner: String) -> Response {
    (
        StatusCode::MULTI_STATUS,
        [("content-type", "application/xml; charset=utf-8")],
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:r="urn:ietf:params:xml:ns:carddav" xmlns:cs="http://calendarserver.org/ns/">{inner}</d:multistatus>"#
        ),
    )
        .into_response()
}

pub fn resp(href: &str, props: &str) -> String {
    format!("<d:response><d:href>{href}</d:href><d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>")
}

pub fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = s.find(a)? + a.len();
    let j = s[i..].find(b)? + i;
    Some(&s[i..j])
}

pub const BOOK: &str = "/addressbooks/alex/contacts/";

async fn handle(State(st): State<Shared>, method: Method, uri: Uri, headers: HeaderMap, body: String) -> Response {
    let mut st = st.lock().unwrap();
    let path = uri.path().to_string();
    if path == "/.well-known/caldav" || path == "/.well-known/carddav" {
        return (StatusCode::MOVED_PERMANENTLY, [("location", "/dav/")]).into_response();
    }
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok());
    let want = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{LOGIN}:{PASSWORD}")));
    if auth != Some(want.as_str()) {
        return (StatusCode::UNAUTHORIZED, [("www-authenticate", r#"Basic realm="Fake""#)]).into_response();
    }
    let m = method.as_str();
    match (m, path.as_str()) {
        ("PROPFIND", "/" | "/dav/") => ms(resp(&path, "<d:resourcetype><d:collection/></d:resourcetype><d:current-user-principal><d:href>/principals/alex/</d:href></d:current-user-principal>")),
        ("PROPFIND", "/principals/alex/") => {
            let books = if st.no_books { "" } else { "<r:addressbook-home-set><d:href>/addressbooks/alex/</d:href></r:addressbook-home-set>" };
            ms(resp("/principals/alex/", &format!("<c:calendar-home-set><d:href>/calendars/alex/</d:href></c:calendar-home-set>{books}")))
        }
        ("PROPFIND", "/calendars/alex/") => ms(resp("/calendars/alex/", "<d:resourcetype><d:collection/></d:resourcetype>")
            + &*resp(
                "/calendars/alex/work/",
                r#"<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>Work</d:displayname><c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set><cs:getctag>c1</cs:getctag>"#,
            )),
        ("PROPFIND", "/calendars/alex/work/") => ms(resp("/calendars/alex/work/", "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><cs:getctag>c1</cs:getctag>")),
        ("PROPFIND", "/addressbooks/alex/") => {
            let write = if st.writable { "<d:privilege><d:write/></d:privilege>" } else { "" };
            ms(resp("/addressbooks/alex/", "<d:resourcetype><d:collection/></d:resourcetype>")
                + &*resp(
                    BOOK,
                    &format!(
                        "<d:resourcetype><d:collection/><r:addressbook/></d:resourcetype><d:displayname>Contacts</d:displayname><cs:getctag>b{}</cs:getctag>\
<d:current-user-privilege-set><d:privilege><d:read/></d:privilege>{write}</d:current-user-privilege-set>",
                        st.ctag
                    ),
                ))
        }
        ("PROPFIND", BOOK) => {
            let mut out = resp(BOOK, "<d:resourcetype><d:collection/><r:addressbook/></d:resourcetype>");
            for (name, c) in &st.cards {
                out.push_str(&resp(&format!("{BOOK}{name}"), &format!("<d:getetag>\"{}\"</d:getetag><d:resourcetype/>", c.etag)));
            }
            ms(out)
        }
        ("REPORT", BOOK) if body.contains("addressbook-multiget") => {
            let mut out = String::new();
            let mut rest = body.as_str();
            while let Some(h) = between(rest, "<d:href>", "</d:href>") {
                rest = &rest[rest.find("</d:href>").unwrap() + 9..];
                let name = h.trim_start_matches(BOOK);
                match st.cards.get(name) {
                    Some(c) => out.push_str(&resp(h, &format!("<d:getetag>\"{}\"</d:getetag><r:address-data>{}</r:address-data>", c.etag, escape(&c.data)))),
                    None => out.push_str(&format!("<d:response><d:href>{h}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>")),
                }
            }
            ms(out)
        }
        (_, p) if p.starts_with(BOOK) && p.len() > BOOK.len() => {
            let name = p[BOOK.len()..].to_string();
            let if_match = headers.get("if-match").and_then(|v| v.to_str().ok()).map(str::to_string);
            let if_none = headers.get("if-none-match").and_then(|v| v.to_str().ok()).map(str::to_string);
            if m == "PUT" || m == "DELETE" {
                st.writes.push((m.to_string(), name.clone(), if_match.clone(), if_none.clone()));
                if !st.writable || (m == "DELETE" && st.refuse_delete) {
                    return StatusCode::FORBIDDEN.into_response();
                }
                if m == "PUT"
                    && let Some(changed) = st.change_before_put.take()
                {
                    st.put(&name, &changed);
                }
                if m == "DELETE"
                    && let Some(changed) = st.change_before_delete.take()
                {
                    st.put(&name, &changed);
                }
            }
            let current = st.cards.get(&name).map(|c| format!("\"{}\"", c.etag));
            let ok = match (&if_match, &if_none) {
                (Some(e), _) => current.as_deref() == Some(e.as_str()),
                (None, Some(_)) => current.is_none(),
                (None, None) => true,
            };
            match m {
                "GET" => match st.cards.get(&name) {
                    Some(c) => (StatusCode::OK, [("etag", format!("\"{}\"", c.etag)), ("content-type", "text/vcard".into())], c.data.clone()).into_response(),
                    None => StatusCode::NOT_FOUND.into_response(),
                },
                "PUT" if !ok => StatusCode::PRECONDITION_FAILED.into_response(),
                "PUT" => {
                    let created = current.is_none();
                    st.put(&name, &body);
                    let etag = format!("\"{}\"", st.cards[&name].etag);
                    (if created { StatusCode::CREATED } else { StatusCode::NO_CONTENT }, [("etag", etag)]).into_response()
                }
                "DELETE" if current.is_none() => StatusCode::NOT_FOUND.into_response(),
                "DELETE" if !ok => StatusCode::PRECONDITION_FAILED.into_response(),
                "DELETE" => {
                    st.cards.remove(&name);
                    st.ctag += 1;
                    if st.fail_after_delete { StatusCode::INTERNAL_SERVER_ERROR.into_response() } else { StatusCode::NO_CONTENT.into_response() }
                }
                _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
            }
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn serve() -> (String, Shared) {
    let mut fake = Fake { cards: BTreeMap::new(), ctag: 1, writable: true, writes: Vec::new(), no_books: false, change_before_put: None, refuse_delete: false, change_before_delete: None, fail_after_delete: false };
    fake.put("anna.vcf", ANNA);
    fake.put("bo.vcf", BO);
    fake.put("plumber.vcf", NO_MAIL);
    let shared: Shared = Arc::new(Mutex::new(fake));
    let app = axum::Router::new().fallback(handle).with_state(Arc::clone(&shared));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}/"), shared)
}
