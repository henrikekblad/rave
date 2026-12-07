//! A CalDAV account's address books end to end against an in-process fake
//! server (calendars and address books, `127.0.0.1/32` allowlisted):
//! discovery of the address-book home through the principal, contacts made
//! from vCards (one taken over from Rave's own), changes and deletions on the
//! server, and writes back (surgical edits with `If-Match`, a 412 retried on
//! the fresh copy, new cards with `If-None-Match: *`, deletions), and turning
//! Contacts off.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine;

use super::*;
use crate::dav::escape;
use crate::calendar::http::{CalendarHttp, PrivateHosts};
use crate::db::contacts::{Contact, Entry, Kind};
use crate::secret_box::SecretBox;

const USER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const LOGIN: &str = "alex@example.com";
const PASSWORD: &str = "app-password-1";

const ANNA: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:anna\r\nFN:Anna Andersson\r\nN:Andersson;Anna;;;\r\n\
EMAIL;TYPE=INTERNET;TYPE=WORK:anna@work.example\r\nEMAIL;TYPE=INTERNET:anna@home.example\r\nTEL;TYPE=CELL:+46 70 1\r\n\
PHOTO;ENCODING=b;TYPE=JPEG:AAAA\r\nX-CUSTOM:kept\r\nEND:VCARD\r\n";
const BO: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:bo\r\nFN:Bo Berg\r\nEMAIL:bo@example.com\r\nORG:Berg AB\r\nEND:VCARD\r\n";
const NO_MAIL: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:plumber\r\nFN:The Plumber\r\nTEL:+46 8 555\r\nEND:VCARD\r\n";

struct Card {
    etag: u64,
    data: String,
}

struct Fake {
    cards: BTreeMap<String, Card>,
    ctag: u64,
    writable: bool,
    /// (method, name, If-Match, If-None-Match) of every write.
    writes: Vec<(String, String, Option<String>, Option<String>)>,
    /// The principal names no address-book home.
    no_books: bool,
    /// The next conditional PUT is refused once with 412 after the card was
    /// changed "elsewhere" to this.
    change_before_put: Option<String>,
}

impl Fake {
    fn put(&mut self, name: &str, data: &str) {
        self.ctag += 1;
        let etag = self.cards.get(name).map_or(1, |c| c.etag + 1);
        self.cards.insert(name.into(), Card { etag, data: data.into() });
    }
}

type Shared = Arc<Mutex<Fake>>;

fn ms(inner: String) -> Response {
    (
        StatusCode::MULTI_STATUS,
        [("content-type", "application/xml; charset=utf-8")],
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:r="urn:ietf:params:xml:ns:carddav" xmlns:cs="http://calendarserver.org/ns/">{inner}</d:multistatus>"#
        ),
    )
        .into_response()
}

fn resp(href: &str, props: &str) -> String {
    format!("<d:response><d:href>{href}</d:href><d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>")
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = s.find(a)? + a.len();
    let j = s[i..].find(b)? + i;
    Some(&s[i..j])
}

const BOOK: &str = "/addressbooks/alex/contacts/";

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
            + &resp(
                "/calendars/alex/work/",
                r#"<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>Work</d:displayname><c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set><cs:getctag>c1</cs:getctag>"#,
            )),
        ("PROPFIND", "/calendars/alex/work/") => ms(resp("/calendars/alex/work/", "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><cs:getctag>c1</cs:getctag>")),
        ("PROPFIND", "/addressbooks/alex/") => {
            let write = if st.writable { "<d:privilege><d:write/></d:privilege>" } else { "" };
            ms(resp("/addressbooks/alex/", "<d:resourcetype><d:collection/></d:resourcetype>")
                + &resp(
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
                if !st.writable {
                    return StatusCode::FORBIDDEN.into_response();
                }
                if m == "PUT"
                    && let Some(changed) = st.change_before_put.take()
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
                    StatusCode::NO_CONTENT.into_response()
                }
                _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
            }
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn serve() -> (String, Shared) {
    let mut fake = Fake { cards: BTreeMap::new(), ctag: 1, writable: true, writes: Vec::new(), no_books: false, change_before_put: None };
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

struct Fixture {
    _tmp: tempfile::TempDir,
    pool: Arc<db::pool::DbPoolManager>,
    svc: Arc<CalDavAccounts>,
    id: i64,
}

async fn fixture(base: &str) -> Fixture {
    fixture_with(base, true, false).await
}

async fn fixture_with(base: &str, calendars: bool, contacts: bool) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let pool = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    let http = CalendarHttp::new(PrivateHosts::parse("127.0.0.1/32").unwrap()).unwrap();
    let svc = Arc::new(CalDavAccounts::new(http, SecretBox::derive(&[5u8; 32], "calendar-source-secret", false), Arc::clone(&pool)));
    let input = AddInput { url: base.into(), username: LOGIN.into(), password: PASSWORD.into(), name: Some("Server".into()), preset: Some("other".into()), refresh_minutes: None, calendars, contacts };
    let id = svc.add(USER, input).await.unwrap();
    Fixture { _tmp: tmp, pool, svc, id }
}

impl Fixture {
    async fn sync(&self) {
        assert!(self.svc.claim(USER, self.id));
        let r = self.svc.sync_claimed(USER, self.id).await;
        self.svc.release(USER, self.id);
        r.unwrap();
    }

    async fn contacts(&self) -> Vec<Contact> {
        let mut out = db::pool::with_user_db(&self.pool, USER, |c| crate::db::contacts::list_contacts(c, None, 100, 0)).await.unwrap();
        out.sort_by(|a, b| a.email.cmp(&b.email));
        out
    }

    async fn contact(&self, email: &'static str) -> Option<Contact> {
        db::pool::with_user_db(&self.pool, USER, move |c| crate::db::contacts::get_contact_by_email(c, email)).await.unwrap()
    }

    async fn save_local(&self, c: Contact) {
        db::pool::with_user_db(&self.pool, USER, move |conn| crate::db::contacts::upsert_contact(conn, &c)).await.unwrap();
    }

    async fn view(&self) -> contacts::ContactsView {
        let id = self.id;
        db::pool::with_user_db(&self.pool, USER, move |c| contacts::view(c, id)).await.unwrap()
    }
}

fn local(id: &str, email: &str, name: &str) -> Contact {
    Contact { id: id.into(), email: email.into(), name: name.into(), is_favorite: true, contact_count: 7, source: "manual".into(), ..Contact::default() }
}

#[tokio::test]
async fn address_books_become_contacts_both_ways() {
    let (base, fake) = serve().await;
    let f = fixture(&base).await;
    // Rave's own contact with Bo's address: taken over, its favourite mark kept.
    f.save_local(local("mine-bo", "bo@example.com", "Bo")).await;
    f.save_local(local("mine-cid", "cid@example.com", "Cid")).await;

    f.svc.set_contacts(USER, f.id, true).await.unwrap();
    let v = f.view().await;
    assert!(v.enabled);
    assert_eq!(v.status.as_deref(), Some("pending"));
    assert_eq!(v.books.iter().map(|b| (b.name.as_str(), b.can_write)).collect::<Vec<_>>(), [("Contacts", true)]);

    f.sync().await;
    let v = f.view().await;
    assert_eq!((v.status.as_deref(), v.books[0].contacts), (Some("ok"), 2), "the card without an address makes no contact");
    let anna = f.contact("anna@work.example").await.unwrap();
    assert_eq!((anna.name.as_str(), anna.source.as_str()), ("Anna Andersson", "carddav"));
    assert_eq!(anna.email_kind, Kind::of(&["work"]));
    assert_eq!(anna.emails, [Entry::new("anna@home.example", &[])]);
    assert_eq!(anna.phones, [Entry::new("+46 70 1", &["cell"])]);
    let bo = f.contact("bo@example.com").await.unwrap();
    assert_eq!((bo.id.as_str(), bo.name.as_str(), bo.company.as_str(), bo.is_favorite, bo.contact_count), ("mine-bo", "Bo Berg", "Berg AB", true, 7));
    assert!(f.contact("cid@example.com").await.unwrap().book_id.is_none());

    // A change from Rave: only what changed is written, with the card's etag.
    let mut want = vcard::Fields { name: "Anna Berg".into(), emails: vec![Entry::new("anna@work.example", &["work"])], phones: vec![Entry::new("+46 70 1", &["cell"]), Entry::new("+46 8 2", &["work", "fax"])], ..Default::default() };
    let after = f.svc.update_contact(USER, &anna.id, &want).await.unwrap();
    assert_eq!((after.id.as_str(), after.name.as_str()), (anna.id.as_str(), "Anna Berg"));
    assert_eq!(after.phones, want.phones);
    {
        let s = fake.lock().unwrap();
        assert_eq!(s.writes.last().unwrap(), &("PUT".to_string(), "anna.vcf".to_string(), Some("\"1\"".to_string()), None));
        let data = &s.cards["anna.vcf"].data;
        assert!(data.contains("PHOTO;ENCODING=b;TYPE=JPEG:AAAA") && data.contains("X-CUSTOM:kept") && data.contains("FN:Anna Berg"));
        assert!(!data.contains("anna@home.example"));
        assert!(data.contains("TEL;TYPE=CELL:+46 70 1\r\nTEL;TYPE=WORK,FAX:+46 8 2\r\n"), "{data}");
    }

    // Changed elsewhere meanwhile: 412, the fresh copy fetched, the change applied to it.
    // Only what the user changed (the note) is written on it: a phone
    // number and a company added elsewhere stay.
    {
        let mut s = fake.lock().unwrap();
        let theirs = s.cards["anna.vcf"].data.replace("X-CUSTOM:kept", "X-CUSTOM:theirs").replace("END:VCARD", "TEL;TYPE=HOME:+46 8 7\r\nORG:Theirs AB\r\nEND:VCARD");
        s.change_before_put = Some(theirs);
    }
    want.notes = "VIP".into();
    let after = f.svc.update_contact(USER, &anna.id, &want).await.unwrap();
    assert_eq!((after.notes.as_str(), after.company.as_str()), ("VIP", "Theirs AB"));
    assert_eq!(after.phones.len(), 3, "{:?}", after.phones);
    {
        let s = fake.lock().unwrap();
        let puts: Vec<_> = s.writes.iter().filter(|w| w.0 == "PUT").collect();
        assert_eq!(puts.len(), 3, "one refused, one retried");
        let data = &s.cards["anna.vcf"].data;
        assert!(data.contains("X-CUSTOM:theirs") && data.contains("NOTE:VIP"), "{data}");
        assert!(data.contains("TEL;TYPE=HOME:+46 8 7") && data.contains("ORG:Theirs AB") && data.contains("TEL;TYPE=WORK,FAX:+46 8 2"), "{data}");
    }

    // A new contact in the book.
    let new = vcard::Fields { name: "Dag Ek".into(), emails: vec!["dag@example.com".into()], ..Default::default() };
    let book = f.view().await.books[0].id;
    let dag = f.svc.create_contact(USER, book, &new).await.unwrap();
    assert_eq!((dag.book_id, dag.email.as_str(), dag.source.as_str()), (Some(book), "dag@example.com", "carddav"));
    {
        let s = fake.lock().unwrap();
        let w = s.writes.last().unwrap();
        assert!(w.0 == "PUT" && w.1.ends_with(".vcf") && w.3.as_deref() == Some("*"));
        assert!(s.cards[&w.1].data.contains("FN:Dag Ek"));
    }

    // Deleted from Rave: gone on the server too.
    f.svc.delete_contact(USER, &dag.id).await.unwrap();
    assert!(f.contact("dag@example.com").await.is_none());
    assert_eq!(fake.lock().unwrap().cards.len(), 3);

    // Deleted on the server: the contact made from it goes, a taken-over one stays Rave's.
    {
        let mut s = fake.lock().unwrap();
        s.cards.remove("anna.vcf");
        s.cards.remove("bo.vcf");
        s.ctag += 1;
    }
    f.sync().await;
    assert!(f.contact("anna@work.example").await.is_none());
    let bo = f.contact("bo@example.com").await.unwrap();
    assert_eq!((bo.id.as_str(), bo.book_id), ("mine-bo", None));
    assert_eq!(f.contacts().await.len(), 2);
}

#[tokio::test]
async fn turning_contacts_off_forgets_the_books_only() {
    let (base, fake) = serve().await;
    let f = fixture(&base).await;
    f.save_local(local("mine-bo", "bo@example.com", "Bo")).await;
    f.svc.set_contacts(USER, f.id, true).await.unwrap();
    f.sync().await;
    assert_eq!(f.contacts().await.len(), 2);

    f.svc.set_contacts(USER, f.id, false).await.unwrap();
    let v = f.view().await;
    assert!(!v.enabled && v.books.is_empty() && v.status.is_none());
    let left = f.contacts().await;
    assert_eq!(left.iter().map(|c| (c.id.as_str(), c.book_id)).collect::<Vec<_>>(), [("mine-bo", None)]);
    assert_eq!(fake.lock().unwrap().cards.len(), 3, "nothing changed on the server");
    assert!(fake.lock().unwrap().writes.is_empty());
}

#[tokio::test]
async fn read_only_books_refuse_writes_and_removing_the_account_forgets_its_contacts() {
    let (base, fake) = serve().await;
    fake.lock().unwrap().writable = false;
    let f = fixture(&base).await;
    f.svc.set_contacts(USER, f.id, true).await.unwrap();
    f.sync().await;
    let anna = f.contact("anna@work.example").await.unwrap();
    let want = vcard::Fields { name: "X".into(), emails: vec!["anna@work.example".into()], ..Default::default() };
    assert_eq!(f.svc.update_contact(USER, &anna.id, &want).await.unwrap_err(), edit::EditError::ReadOnly);
    let book = f.view().await.books[0].id;
    assert_eq!(f.svc.create_contact(USER, book, &want).await.unwrap_err(), edit::EditError::ReadOnly);
    assert!(fake.lock().unwrap().writes.is_empty());
    let books = db::pool::with_user_db(&f.pool, USER, contacts::contact_books).await.unwrap();
    assert_eq!(books.iter().map(|b| (b.name.as_str(), b.account.as_str(), b.can_write)).collect::<Vec<_>>(), [("Contacts", "Server", false)]);

    let id = f.id;
    db::pool::with_user_db(&f.pool, USER, move |c| delete(c, id)).await.unwrap();
    assert!(f.contacts().await.is_empty());
}

#[tokio::test]
async fn an_account_for_contacts_only_and_the_calendars_switch() {
    let (base, fake) = serve().await;
    let f = fixture_with(&base, false, true).await;
    let id = f.id;
    let account = db::pool::with_user_db(&f.pool, USER, move |c| get(c, id)).await.unwrap().unwrap();
    assert!(!account.calendars_enabled && account.calendars.is_empty() && account.contacts.enabled);
    // No calendar was looked for.
    f.sync().await;
    assert_eq!(f.contacts().await.len(), 2);
    let account = db::pool::with_user_db(&f.pool, USER, move |c| get(c, id)).await.unwrap().unwrap();
    assert_eq!((account.status.as_str(), account.contacts.status.as_deref()), ("ok", Some("ok")));

    // The last part on stays on.
    assert_eq!(f.svc.set_contacts(USER, id, false).await.unwrap_err(), contacts::EnableError::LastService);

    // Calendars on: found then, synced with the contacts.
    f.svc.set_calendars(USER, id, true).await.unwrap();
    let account = db::pool::with_user_db(&f.pool, USER, move |c| get(c, id)).await.unwrap().unwrap();
    assert!(account.calendars_enabled);
    assert_eq!(account.calendars.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Work"]);
    f.sync().await;

    // Contacts off, then calendars may not go too; calendars off with contacts on forgets them.
    f.svc.set_calendars(USER, id, false).await.unwrap();
    let account = db::pool::with_user_db(&f.pool, USER, move |c| get(c, id)).await.unwrap().unwrap();
    assert!(!account.calendars_enabled && account.calendars.is_empty());
    assert_eq!(f.svc.set_contacts(USER, id, false).await.unwrap_err(), contacts::EnableError::LastService);
    f.sync().await;
    assert_eq!(f.contacts().await.len(), 2);
    assert!(fake.lock().unwrap().writes.is_empty());
}

#[tokio::test]
async fn adding_with_both_fails_when_there_are_no_address_books() {
    let (base, fake) = serve().await;
    fake.lock().unwrap().no_books = true;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let pool = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    let http = CalendarHttp::new(PrivateHosts::parse("127.0.0.1/32").unwrap()).unwrap();
    let svc = Arc::new(CalDavAccounts::new(http, SecretBox::derive(&[5u8; 32], "calendar-source-secret", false), Arc::clone(&pool)));
    let input = AddInput { url: base, username: LOGIN.into(), password: PASSWORD.into(), name: None, preset: None, refresh_minutes: None, calendars: true, contacts: true };
    match svc.add(USER, input).await {
        Err(AddError::Discovery(f)) => assert_eq!(f.code, codes::NO_CARDDAV),
        other => panic!("{other:?}"),
    }
    assert!(db::pool::with_user_db(&pool, USER, list).await.unwrap().is_empty(), "nothing saved");
}

#[tokio::test]
async fn photos_from_cards_by_contact_and_address_and_read_for_contacts_synced_before() {
    use base64::Engine;
    let png = [&[0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..], &[7u8; 30][..]].concat();
    let with_photo = BO.replace("ORG:Berg AB\r\n", &format!("ORG:Berg AB\r\nEMAIL:bo@home.example\r\nPHOTO;ENCODING=b;TYPE=PNG:{}\r\n", base64::engine::general_purpose::STANDARD.encode(&png)));
    let (base, fake) = serve().await;
    fake.lock().unwrap().put("bo.vcf", &with_photo);
    let f = fixture(&base).await;
    f.save_local(local("mine-bo", "bo@example.com", "Bo")).await;
    f.svc.set_contacts(USER, f.id, true).await.unwrap();
    f.sync().await;

    let bo = f.contact("bo@example.com").await.unwrap();
    assert_eq!(bo.photo.len(), 16);
    assert_eq!(f.contact("anna@work.example").await.unwrap().photo, "", "not an image: no photo");
    let photo = db::pool::with_user_db(&f.pool, USER, |c| contacts::contact_photo(c, "mine-bo")).await.unwrap().unwrap();
    assert_eq!((photo.mime, photo.data), ("image/png", png));
    let by_address = db::pool::with_user_db(&f.pool, USER, crate::db::contacts::photos_by_address).await.unwrap();
    assert_eq!(by_address, [("bo@example.com".to_string(), "mine-bo".to_string(), bo.photo.clone()), ("bo@home.example".to_string(), "mine-bo".to_string(), bo.photo.clone())]);

    // Synced by an older Rave (no photos, kinds or postal addresses read):
    // read again from the stored cards at the next sync.
    let anna = f.contact("anna@work.example").await.unwrap();
    db::pool::with_user_db(&f.pool, USER, |c| {
        c.execute("UPDATE contacts SET photo = NULL, phones = '[\"+46 70 1\"]', email_kind = '{}', card_read = 0", []).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let writes = fake.lock().unwrap().writes.len();
    f.sync().await;
    assert_eq!(fake.lock().unwrap().writes.len(), writes, "nothing written to the server");
    assert_eq!(f.contact("bo@example.com").await.unwrap().photo, bo.photo);
    let again = f.contact("anna@work.example").await.unwrap();
    assert_eq!((again.id, again.photo.as_str(), again.phones, again.email_kind), (anna.id, "", anna.phones, anna.email_kind));
    let card_read: Vec<i64> = db::pool::with_user_db(&f.pool, USER, |c| {
        let mut st = c.prepare("SELECT card_read FROM contacts WHERE book_id IS NOT NULL").map_err(|e| e.to_string())?;
        st.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    assert!(card_read.iter().all(|r| *r == contacts::CARD_READ), "{card_read:?}");

    // Rave's own again: no photo.
    f.svc.set_contacts(USER, f.id, false).await.unwrap();
    assert_eq!(f.contact("bo@example.com").await.unwrap().photo, "");
}

#[tokio::test]
async fn an_address_book_off_forgets_its_contacts_and_on_brings_them_back() {
    let (base, fake) = serve().await;
    let f = fixture(&base).await;
    f.save_local(local("mine-bo", "bo@example.com", "Bo")).await;
    f.svc.set_contacts(USER, f.id, true).await.unwrap();
    f.sync().await;
    let book = f.view().await.books[0].id;
    assert_eq!(f.contacts().await.len(), 2);

    let id = f.id;
    assert!(db::pool::with_user_db(&f.pool, USER, move |c| contacts::set_book(c, id, book, false)).await.unwrap());
    let v = f.view().await;
    assert_eq!((v.books.len(), v.books[0].enabled, v.books[0].contacts), (1, false, 0), "listed, off");
    let left = f.contacts().await;
    assert_eq!(left.iter().map(|c| (c.id.as_str(), c.book_id)).collect::<Vec<_>>(), [("mine-bo", None)], "Rave's own stays");
    assert!(db::pool::with_user_db(&f.pool, USER, contacts::contact_books).await.unwrap().is_empty(), "not offered for new contacts");
    f.sync().await;
    assert_eq!(f.contacts().await.len(), 1, "an off book is not synced");
    assert!(!f.view().await.books[0].enabled, "and stays off");
    assert!(fake.lock().unwrap().writes.is_empty(), "nothing changed on the server");
    // A new contact cannot go into it, and a batch fetched before it was
    // switched off is not stored.
    let want = vcard::Fields { name: "Eve".into(), emails: vec!["eve@example.com".into()], ..Default::default() };
    assert_eq!(f.svc.create_contact(USER, book, &want).await.unwrap_err(), edit::EditError::NotFound);
    let batch = BookBatch {
        upserts: vec![("/addressbooks/alex/contacts/bo.vcf".into(), "/addressbooks/alex/contacts/bo.vcf".into(), Some("\"9\"".into()), BO.into())],
        deletes: vec![],
        keep_only: None,
        sync_token: None,
        ctag: None,
    };
    db::pool::with_user_db(&f.pool, USER, move |c| store_book_batch(c, id, book, &batch)).await.unwrap();
    assert_eq!(f.contacts().await.len(), 1, "not stored");

    assert!(db::pool::with_user_db(&f.pool, USER, move |c| contacts::set_book(c, id, book, true)).await.unwrap());
    f.sync().await;
    assert_eq!(f.contacts().await.len(), 2);
    assert_eq!(f.contact("bo@example.com").await.unwrap().book_id, Some(book));
    // Another account's book: not found.
    assert!(!db::pool::with_user_db(&f.pool, USER, move |c| contacts::set_book(c, id + 1, book, false)).await.unwrap());
}

#[tokio::test]
async fn a_contact_of_ravens_own_gets_its_fields_back_when_the_card_lets_go() {
    let (base, fake) = serve().await;
    let f = fixture(&base).await;
    let mut own = local("mine-bo", "Bo@example.com", "Bo");
    own.notes = "Met at the fair".into();
    own.phones = vec![Entry::new("+46 8 9", &["home"])];
    own.birthday = "--04-12".into();
    f.save_local(own).await;
    f.svc.set_contacts(USER, f.id, true).await.unwrap();
    f.sync().await;
    let bo = f.contact("bo@example.com").await.unwrap();
    assert_eq!((bo.id.as_str(), bo.name.as_str(), bo.notes.as_str(), bo.phones.len()), ("mine-bo", "Bo Berg", "", 0), "the card's while linked");

    // The address book switched off: Rave's own fields are back.
    let (id, book) = (f.id, f.view().await.books[0].id);
    db::pool::with_user_db(&f.pool, USER, move |c| contacts::set_book(c, id, book, false)).await.unwrap();
    let back = f.contact("Bo@example.com").await.unwrap();
    assert_eq!(
        (back.id.as_str(), back.name.as_str(), back.notes.as_str(), back.company.as_str(), back.birthday.as_str(), back.book_id, back.is_favorite),
        ("mine-bo", "Bo", "Met at the fair", "", "--04-12", None, true)
    );
    assert_eq!(back.phones, [Entry::new("+46 8 9", &["home"])]);

    // Linked again, then the card deleted on the server: back again.
    db::pool::with_user_db(&f.pool, USER, move |c| contacts::set_book(c, id, book, true)).await.unwrap();
    f.sync().await;
    assert_eq!(f.contact("bo@example.com").await.unwrap().name, "Bo Berg");
    fake.lock().unwrap().cards.remove("bo.vcf");
    fake.lock().unwrap().ctag += 1;
    f.sync().await;
    let back = f.contact("Bo@example.com").await.unwrap();
    assert_eq!((back.name.as_str(), back.notes.as_str(), back.book_id), ("Bo", "Met at the fair", None));

    // And when the account's contacts are turned off.
    fake.lock().unwrap().put("bo.vcf", BO);
    f.sync().await;
    assert_eq!(f.contact("bo@example.com").await.unwrap().name, "Bo Berg");
    f.svc.set_contacts(USER, f.id, false).await.unwrap();
    assert_eq!(f.contact("Bo@example.com").await.unwrap().notes, "Met at the fair");
}

#[tokio::test]
async fn a_read_only_book_does_not_take_over_a_contact_of_ravens_own() {
    let (base, fake) = serve().await;
    fake.lock().unwrap().writable = false;
    let f = fixture(&base).await;
    f.save_local(local("mine-bo", "bo@example.com", "Bo")).await;
    f.svc.set_contacts(USER, f.id, true).await.unwrap();
    f.sync().await;
    let bo = f.contact("bo@example.com").await.unwrap();
    assert_eq!((bo.name.as_str(), bo.book_id), ("Bo", None), "stays editable");
    assert!(f.contact("anna@work.example").await.unwrap().book_id.is_some());
}
