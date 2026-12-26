//! Rave as a CardDAV server (`crate::carddav_server`) through the router, as
//! a scripted DAV client: discovery from `/.well-known/carddav` and the
//! shared principal (alone and with calendars), PROPFIND of the home and
//! the address books, GET/PUT/DELETE with ETags and preconditions, group
//! cards, the REPORTs (addressbook-multiget, addressbook-query,
//! sync-collection with changes and removals, unknown tokens and cuts,
//! tokens after a restart and pruned ones), what a phone writes that Rave
//! does not model kept on Rave's own contacts, an iPhone card served back
//! as it was written, an account's address book served from its cards
//! (with what merges kept in Rave only) and read-only without its service,
//! the scopes, the switch and the demo.

use super::*;
use base64::Engine;
use serde_json::Value;

const ALICE: &str = "alice@example.com";
const HOME: &str = "/dav/addressbooks/alice@example.com/";
const OWN: &str = "/dav/addressbooks/alice@example.com/contacts/";

type Auth = (String, String, String);

struct Env {
    _t: TestEnv,
    app: Router,
    services: AppServices,
    alice: (Auth, String),
}

async fn mint_for(services: &AppServices, hash: &str, login: &str, scope: &str) -> String {
    let m = crate::auth::app_tokens::mint();
    let (id, secret, user_hash, scope, login) = (m.id.clone(), m.secret_sha256.clone(), hash.to_string(), scope.to_string(), login.to_string());
    let created = crate::db::server::with_server_db(&services.server_db, move |conn| {
        let row = crate::db::app_tokens::NewToken {
            id: &id,
            user_hash: &user_hash,
            login: &login,
            name: "Phone",
            scope: &scope,
            secret_sha256: &secret,
            created_at: chrono::Utc::now().timestamp(),
            expires_at: None,
        };
        crate::db::app_tokens::create(conn, &row, 25)
    })
    .await
    .unwrap();
    assert!(created);
    m.token
}

async fn env_with(change: impl FnOnce(&mut AppConfig)) -> Env {
    // Not "development": its permissive CORS layer answers every OPTIONS itself.
    let t = TestEnv::builder(ALICE).config(|c| c.environment = "production".into()).config(change).build();
    let alice = (t.auth.clone(), t.hash.clone());
    let services = t.services.clone();
    let app = create_router(services.clone());
    Env { _t: t, app, services, alice }
}

async fn env() -> Env {
    env_with(|_| {}).await
}

type Answer = (StatusCode, axum::http::HeaderMap, String);

impl Env {
    async fn token(&self, scope: &str) -> String {
        let t = mint_for(&self.services, &self.alice.1, ALICE, scope).await;
        format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{ALICE}:{t}")))
    }

    async fn dav(&self, auth: Option<&str>, method: &str, uri: &str, headers: &[(&str, &str)], body: &str) -> Answer {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(a) = auth {
            req = req.header("authorization", a);
        }
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let res = self.app.clone().oneshot(req.body(Body::from(body.to_string())).unwrap()).await.unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("x-requested-with", "XMLHttpRequest")
            .header("content-type", "application/json");
        for (name, value) in auth_headers(&self.alice.0.0, &self.alice.0.1, &self.alice.0.2) {
            req = req.header(name, value);
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn db<T: Send + 'static, E: From<crate::db::DbError> + std::fmt::Debug + Send + 'static>(&self, f: impl FnOnce(&rusqlite::Connection) -> Result<T, E> + Send + 'static) -> T {
        crate::db::pool::with_user_db(&self.services.db_pool_manager, &self.alice.1, f).await.unwrap()
    }

    /// A calendar & contacts account (id 5) with Contacts on and one address
    /// book (id 7, "Team"), holding one card of Bob's.
    async fn account_book(&self, can_write: bool) {
        self.db(move |c| {
            c.execute("INSERT INTO cal_sources (id, kind, name, url_enc, contacts) VALUES (5, 'caldav', 'Work server', x'00', 1)", []).map_err(|e| e.to_string())?;
            c.execute("INSERT INTO card_books (id, source_id, remote_id, name, can_write) VALUES (7, 5, 'https://dav.example.com/books/team/', 'Team', ?1)", [can_write as i64])
                .map_err(|e| e.to_string())?;
            let raw = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:bob-uid\r\nFN:Bob Example\r\nEMAIL:bob@example.com\r\nNICKNAME:Bobby\r\nEND:VCARD\r\n";
            c.execute("INSERT INTO card_objects (book_id, href, url_path, etag, raw) VALUES (7, '/books/team/bob.vcf', '/books/team/bob.vcf', '\"e1\"', ?1)", [raw])
                .map_err(|e| e.to_string())?;
            crate::contacts::address_books::apply_card(c, 7, "/books/team/bob.vcf", crate::contacts::vcard::parse(raw).as_ref()).map_err(String::from)
        })
        .await;
    }

    async fn contact_id(&self, email: &'static str) -> Option<String> {
        self.db(move |c| crate::db::contacts::get_contact_by_email(c, email).map_err(String::from)).await.map(|c| c.id)
    }
}

fn card(uid: &str, name: &str, email: &str) -> String {
    format!("BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Example//Phone//EN\r\nUID:{uid}\r\nFN:{name}\r\nN:{name};;;;\r\nEMAIL;TYPE=WORK:{email}\r\nTEL;TYPE=CELL:+1 555 0100\r\nNICKNAME:Al\r\nEND:VCARD\r\n")
}

fn etag(h: &axum::http::HeaderMap) -> Option<String> {
    h.get("etag").map(|v| v.to_str().unwrap().to_string())
}

/// The `<D:href>`s of a multistatus answered with properties, and those answered 404.
fn hrefs(body: &str) -> (Vec<String>, Vec<String>) {
    let doc = roxmltree::Document::parse(body).unwrap_or_else(|e| panic!("{e}: {body}"));
    let (mut ok, mut gone) = (Vec::new(), Vec::new());
    for r in doc.descendants().filter(|n| n.tag_name().name() == "response") {
        let href = r.children().find(|c| c.tag_name().name() == "href").and_then(|h| h.text()).unwrap_or_default().to_string();
        let status = r.children().find(|c| c.tag_name().name() == "status").and_then(|s| s.text()).unwrap_or_default();
        if status.contains("404") {
            gone.push(href)
        } else if !status.contains("507") {
            ok.push(href)
        }
    }
    (ok, gone)
}

fn sync_token(body: &str) -> String {
    let doc = roxmltree::Document::parse(body).unwrap();
    doc.descendants().rfind(|n| n.tag_name().name() == "sync-token").and_then(|n| n.text()).unwrap().to_string()
}

/// A token's epoch and change number.
fn sync_token_parts(token: &str) -> (String, i64) {
    let (epoch, seq) = token.rsplit_once('/').unwrap().1.split_once('-').unwrap();
    (epoch.to_string(), seq.parse().unwrap())
}

const PROPS: &str = r#"<?xml version="1.0"?><D:propfind xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav" xmlns:CS="http://calendarserver.org/ns/" xmlns:CAL="urn:ietf:params:xml:ns:caldav"><D:prop><D:resourcetype/><D:displayname/><D:current-user-principal/><D:current-user-privilege-set/><C:addressbook-home-set/><CAL:calendar-home-set/><CS:getctag/><D:sync-token/><C:supported-address-data/><D:getetag/></D:prop></D:propfind>"#;

fn sync_body(token: &str, data: bool, limit: Option<usize>) -> String {
    let data = if data { "<C:address-data/>" } else { "" };
    let limit = limit.map(|l| format!("<D:limit><D:nresults>{l}</D:nresults></D:limit>")).unwrap_or_default();
    format!(r#"<D:sync-collection xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"><D:sync-token>{token}</D:sync-token><D:sync-level>1</D:sync-level>{limit}<D:prop><D:getetag/>{data}</D:prop></D:sync-collection>"#)
}

#[tokio::test]
async fn clients_find_the_address_books_alone_and_with_calendars() {
    let e = env().await;
    let (status, h, _) = e.dav(None, "PROPFIND", "/.well-known/carddav", &[], "").await;
    assert_eq!((status, h["location"].to_str().unwrap()), (StatusCode::MOVED_PERMANENTLY, "/dav/"));
    for path in ["/dav/", "/dav/principals/alice@example.com/", HOME] {
        let (status, h, _) = e.dav(None, "OPTIONS", path, &[], "").await;
        assert_eq!(status, StatusCode::OK);
        let dav = h["dav"].to_str().unwrap();
        assert!(dav.contains("addressbook"), "{path}: {dav}");
    }
    assert!(e.dav(None, "OPTIONS", "/dav/", &[], "").await.1["dav"].to_str().unwrap().contains("calendar-access"), "both servers on");

    // A contacts-only app password: the principal is the CardDAV server's.
    let a = e.token("contacts:dav").await;
    let (status, _, body) = e.dav(Some(&a), "PROPFIND", "/dav/", &[("depth", "0")], PROPS).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    assert!(body.contains("<D:current-user-principal><D:href>/dav/principals/alice@example.com/</D:href>"), "{body}");
    let (status, _, body) = e.dav(Some(&a), "PROPFIND", "/dav/principals/alice@example.com/", &[("depth", "0")], PROPS).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    assert!(body.contains("<C:addressbook-home-set><D:href>/dav/addressbooks/alice@example.com/</D:href>"), "{body}");
    assert!(!body.contains("calendar-home-set><D:href"), "no calendars: {body}");
    assert_eq!(e.dav(Some(&a), "PROPFIND", "/dav/calendars/alice@example.com/", &[("depth", "0")], PROPS).await.0, StatusCode::FORBIDDEN);
    // Calendars and contacts on one password: the CalDAV principal names both homes.
    let both = e.token("calendar:dav contacts:dav").await;
    let (_, _, body) = e.dav(Some(&both), "PROPFIND", "/dav/principals/alice@example.com/", &[("depth", "0")], PROPS).await;
    assert!(body.contains("addressbook-home-set") && body.contains("<D:href>/dav/addressbooks/alice@example.com/</D:href>"), "{body}");
    assert!(body.contains("<C:calendar-home-set><D:href>/dav/calendars/alice@example.com/</D:href>"), "{body}");
    // A calendars-only password: no address books.
    let cal = e.token("calendar:dav").await;
    let (_, _, body) = e.dav(Some(&cal), "PROPFIND", "/dav/principals/alice@example.com/", &[("depth", "0")], PROPS).await;
    assert!(!body.contains("/dav/addressbooks/"), "{body}");
    assert_eq!(e.dav(Some(&cal), "PROPFIND", HOME, &[("depth", "0")], PROPS).await.0, StatusCode::FORBIDDEN);
    let files = e.token("files:webdav").await;
    assert_eq!(e.dav(Some(&files), "PROPFIND", HOME, &[("depth", "0")], PROPS).await.0, StatusCode::FORBIDDEN);

    // The home lists Rave's own book, then the account's.
    e.account_book(true).await;
    let (status, _, body) = e.dav(Some(&a), "PROPFIND", HOME, &[("depth", "1")], PROPS).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    let (ok, _) = hrefs(&body);
    assert_eq!(ok, vec![HOME.to_string(), OWN.to_string(), format!("{HOME}book-7/")], "{body}");
    assert!(body.contains("<D:displayname>Rave</D:displayname>") && body.contains("<D:displayname>Team (Work server)</D:displayname>"), "{body}");
    assert!(body.contains("<C:addressbook/>") && body.contains("<CS:getctag>") && body.contains("https://rave/carddav-sync/contacts/"), "{body}");
    assert!(body.contains(r#"<C:address-data-type content-type="text/vcard" version="3.0"/>"#), "{body}");
    // Rave cannot write to the account here (no CalDAV accounts service in tests): read-only.
    let book7 = body.split("<D:response>").find(|r| r.contains("book-7/")).unwrap();
    assert!(!book7.contains("<D:write-content/>"), "{book7}");
    let own = body.split("<D:response>").find(|r| r.contains("/contacts/</D:href>")).unwrap();
    assert!(own.contains("<D:write-content/>"), "{own}");
    // Depth infinity is refused, another user's home is not there.
    assert_eq!(e.dav(Some(&a), "PROPFIND", HOME, &[("depth", "infinity")], PROPS).await.0, StatusCode::FORBIDDEN);
    assert_eq!(e.dav(Some(&a), "PROPFIND", "/dav/addressbooks/bob@example.com/", &[("depth", "0")], PROPS).await.0, StatusCode::NOT_FOUND);
    assert_eq!(e.dav(Some(&a), "PROPFIND", &format!("{HOME}book-99/"), &[("depth", "0")], PROPS).await.0, StatusCode::NOT_FOUND);
    // Address books are not made or removed here.
    assert_eq!(e.dav(Some(&a), "MKCOL", &format!("{HOME}new/"), &[], "").await.0, StatusCode::FORBIDDEN);
    assert_eq!(e.dav(Some(&a), "DELETE", OWN, &[], "").await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn contacts_are_put_fetched_changed_and_deleted_with_etags() {
    let e = env().await;
    let a = e.token("contacts:dav").await;
    let res = format!("{OWN}4F1C2D7E-AAAA-4BBB-8CCC-123456789ABC.vcf");
    let body = card("4F1C2D7E-AAAA-4BBB-8CCC-123456789ABC", "Alice Example", "alice.other@example.com");

    let (status, h, _) = e.dav(Some(&a), "PUT", &res, &[("if-none-match", "*"), ("content-type", "text/vcard")], &body).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(etag(&h).is_none(), "stored as Rave writes it: the client fetches it");
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-none-match", "*")], &body).await.0, StatusCode::PRECONDITION_FAILED);
    // The contact has the card's name as its id, and the web shows it.
    let id = e.contact_id("alice.other@example.com").await.expect("made");
    assert_eq!(id, "4F1C2D7E-AAAA-4BBB-8CCC-123456789ABC");
    let (status, v) = e.call("GET", &format!("/api/contacts/{id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!((v["name"].as_str(), v["phones"][0]["value"].as_str()), (Some("Alice Example"), Some("+1 555 0100")), "{v}");

    let (status, h, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(h["content-type"].to_str().unwrap().starts_with("text/vcard"));
    assert!(got.contains(&format!("UID:{id}\r\n")) && got.contains("FN:Alice Example\r\n") && got.contains("alice.other@example.com"), "{got}");
    assert!(got.contains("NICKNAME:Al\r\n"), "what Rave does not model is kept: {got}");
    let tag = etag(&h).unwrap();
    let (_, h2, _) = e.dav(Some(&a), "HEAD", &res, &[], "").await;
    assert_eq!(etag(&h2), Some(tag.clone()), "HEAD and GET agree");

    // Changed: If-Match must be the current ETag.
    let changed = card(&id, "Alice Changed", "alice.other@example.com");
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", "\"nope\"")], &changed).await.0, StatusCode::PRECONDITION_FAILED);
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", &tag)], &changed).await.0, StatusCode::NO_CONTENT);
    let (_, h, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert!(got.contains("FN:Alice Changed"), "{got}");
    let tag2 = etag(&h).unwrap();
    assert_ne!(tag, tag2);

    // Changed in Rave: a new ETag, and the card shows the change; the star stays Rave's.
    let (status, _) = e.call("PUT", &format!("/api/contacts/{id}/favorite"), Some(serde_json::json!({ "is_favorite": true }))).await;
    assert!(status.is_success(), "{status}");
    let mut contact = e.call("GET", &format!("/api/contacts/{id}"), None).await.1;
    contact["company"] = "Example Ltd".into();
    let (status, v) = e.call("POST", "/api/contacts", Some(contact)).await;
    assert!(status.is_success(), "{v}");
    let (_, h, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert!(got.contains("ORG:Example Ltd"), "{got}");
    let tag3 = etag(&h).unwrap();
    assert_ne!(tag3, tag2);
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", &tag3)], &changed).await.0, StatusCode::NO_CONTENT);
    let (_, v) = e.call("GET", &format!("/api/contacts/{id}"), None).await;
    assert_eq!(v["is_favorite"], true, "a phone's write leaves the star: {v}");

    // A photo from the phone is kept; a card without one takes it away.
    let png = base64::engine::general_purpose::STANDARD.encode([0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0]);
    let with_photo = changed.replace("END:VCARD", &format!("PHOTO;ENCODING=b;TYPE=PNG:{png}\r\nEND:VCARD"));
    let (_, h, _) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", &etag(&h).unwrap())], &with_photo).await.0, StatusCode::NO_CONTENT);
    let (_, h, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert!(got.contains("PHOTO;ENCODING=b;TYPE=PNG:"), "{got}");
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", &etag(&h).unwrap())], &changed).await.0, StatusCode::NO_CONTENT);
    assert!(!e.dav(Some(&a), "GET", &res, &[], "").await.2.contains("PHOTO"));

    // Refused: not a card, a name Rave cannot use, an address another contact has.
    let (status, _, b) = e.dav(Some(&a), "PUT", &format!("{OWN}x.vcf"), &[], "not a card").await;
    assert!(status == StatusCode::FORBIDDEN && b.contains("valid-address-data"), "{status} {b}");
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}a%20b.vcf"), &[], &body).await.0, StatusCode::FORBIDDEN);
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}x.ics"), &[], &body).await.0, StatusCode::FORBIDDEN);
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}other.vcf"), &[("if-none-match", "*")], &card("other", "Twin", "alice.other@example.com")).await.0, StatusCode::CONFLICT);
    let blank = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:z\r\nEND:VCARD\r\n";
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}z.vcf"), &[], blank).await.0, StatusCode::FORBIDDEN);

    // Deleted, with If-Match.
    let (_, h, _) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert_eq!(e.dav(Some(&a), "DELETE", &res, &[("if-match", "\"old\"")], "").await.0, StatusCode::PRECONDITION_FAILED);
    assert_eq!(e.dav(Some(&a), "DELETE", &res, &[("if-match", &etag(&h).unwrap())], "").await.0, StatusCode::NO_CONTENT);
    assert!(e.contact_id("alice.other@example.com").await.is_none());
    assert_eq!(e.dav(Some(&a), "GET", &res, &[], "").await.0, StatusCode::NOT_FOUND);
    assert_eq!(e.dav(Some(&a), "DELETE", &res, &[], "").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn group_cards_are_rave_groups() {
    let e = env().await;
    let a = e.token("contacts:dav").await;
    for (id, mail) in [("c-alice", "alice.g@example.com"), ("c-bob", "bob.g@example.com")] {
        assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}{id}.vcf"), &[], &card(id, id, mail)).await.0, StatusCode::CREATED);
    }
    let group = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:g-friends\r\nFN:Friends\r\nN:Friends;;;;\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:c-alice\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:c-nobody\r\nEND:VCARD\r\n";
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}g-friends.vcf"), &[("if-none-match", "*")], group).await.0, StatusCode::CREATED);
    let members = e.db(|c| crate::db::contact_groups::list_group_members(c, "g-friends").map_err(String::from)).await;
    assert_eq!(members.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["c-alice"]);
    let (_, v) = e.call("GET", "/api/contact-groups", None).await;
    assert!(v.to_string().contains("Friends"), "{v}");

    // Served back as a group card; a member added in Rave shows.
    e.db(|c| crate::db::contact_groups::add_member(c, "g-friends", "c-bob").map_err(String::from)).await;
    let (_, h, got) = e.dav(Some(&a), "GET", &format!("{OWN}g-friends.vcf"), &[], "").await;
    assert!(got.contains("X-ADDRESSBOOKSERVER-KIND:group") && got.contains("MEMBER:urn:uuid:c-alice") && got.contains("MEMBER:urn:uuid:c-bob"), "{got}");
    // vCard 4.0's form: renamed, Bob only.
    let v4 = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:g-friends\r\nKIND:group\r\nFN:Close friends\r\nMEMBER:urn:uuid:c-bob\r\nEND:VCARD\r\n";
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}g-friends.vcf"), &[("if-match", &etag(&h).unwrap())], v4).await.0, StatusCode::NO_CONTENT);
    let members = e.db(|c| crate::db::contact_groups::list_group_members(c, "g-friends").map_err(String::from)).await;
    assert_eq!(members.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["c-bob"]);
    let name: String = e.db(|c| c.query_row("SELECT name FROM contact_groups WHERE id = 'g-friends'", [], |r| r.get(0)).map_err(|e| e.to_string())).await;
    assert_eq!(name, "Close friends");
    // A contact card over a group's name, and another group with its name: refused.
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}g-friends.vcf"), &[], &card("g-friends", "X", "x@example.com")).await.0, StatusCode::FORBIDDEN);
    let twin = v4.replace("UID:g-friends", "UID:g-twin");
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}g-twin.vcf"), &[], &twin).await.0, StatusCode::CONFLICT);
    // Deleted: the group goes, its members stay.
    assert_eq!(e.dav(Some(&a), "DELETE", &format!("{OWN}g-friends.vcf"), &[], "").await.0, StatusCode::NO_CONTENT);
    assert!(e.db(|c| crate::db::contact_groups::list_groups(c).map_err(String::from)).await.is_empty());
    assert!(e.contact_id("bob.g@example.com").await.is_some());
}

#[tokio::test]
async fn sync_collection_gives_changes_and_removals_since_a_token() {
    let e = env().await;
    let a = e.token("contacts:dav").await;
    let put = |id: &'static str, name: &'static str| {
        let e = &e;
        let a = a.clone();
        async move { e.dav(Some(&a), "PUT", &format!("{OWN}{id}.vcf"), &[], &card(id, name, &format!("{id}@example.com"))).await.0 }
    };
    assert_eq!(put("s1", "One").await, StatusCode::CREATED);
    assert_eq!(put("s2", "Two").await, StatusCode::CREATED);

    // The first sync: everything, with data.
    let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body("", true, None)).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    let (ok, gone) = hrefs(&body);
    assert_eq!((ok.len(), gone.len()), (2, 0), "{body}");
    assert!(body.contains("FN:One") && body.contains("<C:address-data>"), "{body}");
    let t1 = sync_token(&body);
    // Nothing changed: nothing, and the same token.
    let (_, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body(&t1, false, None)).await;
    assert_eq!(hrefs(&body), (vec![], vec![]), "{body}");
    assert_eq!(sync_token(&body), t1);
    // The collection's token is the same as the report's.
    let (_, _, pf) = e.dav(Some(&a), "PROPFIND", OWN, &[("depth", "0")], PROPS).await;
    assert!(pf.contains(&format!("<D:sync-token>{t1}</D:sync-token>")), "{pf}");

    // Changed in Rave, added on another phone, removed: all three show.
    let s1 = e.db(|c| crate::db::contacts::get_contact(c, "s1").map_err(String::from)).await.unwrap();
    let mut changed = serde_json::to_value(&s1).unwrap();
    changed["name"] = "One again".into();
    assert!(e.call("POST", "/api/contacts", Some(changed)).await.0.is_success());
    assert_eq!(put("s3", "Three").await, StatusCode::CREATED);
    assert_eq!(e.dav(Some(&a), "DELETE", &format!("{OWN}s2.vcf"), &[], "").await.0, StatusCode::NO_CONTENT);
    let (_, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body(&t1, false, None)).await;
    let (ok, gone) = hrefs(&body);
    assert_eq!(ok, vec![format!("{OWN}s1.vcf"), format!("{OWN}s3.vcf")], "{body}");
    assert_eq!(gone, vec![format!("{OWN}s2.vcf")]);
    let t2 = sync_token(&body);
    assert_ne!(t2, t1);

    // A limit cuts the answer with a token to go on from.
    for i in 0..3 {
        let id: &'static str = Box::leak(format!("l{i}").into_boxed_str());
        assert_eq!(put(id, "Many").await, StatusCode::CREATED);
    }
    let (_, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body(&t2, false, Some(2))).await;
    assert!(body.contains("507"), "{body}");
    assert_eq!(hrefs(&body).0.len(), 2, "{body}");
    let (_, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body(&sync_token(&body), false, None)).await;
    assert_eq!(hrefs(&body).0, vec![format!("{OWN}l2.vcf")], "the rest: {body}");

    // A token this book's log does not answer (made up, another book's, another log's, ahead of it): start again.
    let (epoch, seq) = sync_token_parts(&t2);
    let ahead = format!("https://rave/carddav-sync/contacts/{epoch}-{}", seq + 100);
    let other_log = format!("https://rave/carddav-sync/contacts/ab{epoch}-{seq}");
    for bad in ["https://rave/carddav-sync/contacts/000000000000000000000000", "https://rave/sync/x/5", &t1.replace("/contacts/", "/book-7/"), &ahead, &other_log] {
        let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body(bad, false, None)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{bad}");
        assert!(body.contains("valid-sync-token"), "{body}");
    }
}

#[tokio::test]
async fn sync_tokens_outlive_a_restart_and_pruned_ones_are_refused() {
    let e = env().await;
    let a = e.token("contacts:dav").await;
    for id in ["r1", "r2"] {
        assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}{id}.vcf"), &[], &card(id, id, &format!("{id}@example.com"))).await.0, StatusCode::CREATED);
    }
    let (_, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body("", false, None)).await;
    assert_eq!(hrefs(&body).0.len(), 2, "{body}");
    let t1 = sync_token(&body);

    // Changed while the phone was away, then the server restarts (nothing
    // kept in memory: the databases are closed and opened again).
    assert_eq!(e.dav(Some(&a), "DELETE", &format!("{OWN}r2.vcf"), &[], "").await.0, StatusCode::NO_CONTENT);
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}r3.vcf"), &[], &card("r3", "r3", "r3@example.com")).await.0, StatusCode::CREATED);
    let pools = e.services.db_pool_manager.clone();
    tokio::task::spawn_blocking(move || pools.close_all()).await.unwrap();
    let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body(&t1, false, None)).await;
    assert_eq!(status, StatusCode::MULTI_STATUS, "{body}");
    assert_eq!(hrefs(&body), (vec![format!("{OWN}r3.vcf")], vec![format!("{OWN}r2.vcf")]), "the delta, not a full sync: {body}");
    let t2 = sync_token(&body);
    let (_, _, pf) = e.dav(Some(&a), "PROPFIND", OWN, &[("depth", "0")], PROPS).await;
    assert!(pf.contains(&format!("<D:sync-token>{t2}</D:sync-token>")), "{pf}");

    // The removal pruned: a token from before it starts again, a later one still works.
    let floor = e.db(|c| crate::carddav_server::sync::prune(c, "contacts", 0, i64::MAX)).await;
    assert!(floor > sync_token_parts(&t1).1 && floor <= sync_token_parts(&t2).1, "{floor}");
    let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body(&t1, false, None)).await;
    assert!(status == StatusCode::FORBIDDEN && body.contains("valid-sync-token"), "{status} {body}");
    let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &sync_body(&t2, false, None)).await;
    assert_eq!((status, hrefs(&body)), (StatusCode::MULTI_STATUS, (vec![], vec![])), "{body}");
    assert_eq!(sync_token(&body), t2);
}

#[tokio::test]
async fn what_a_phone_writes_and_rave_does_not_model_is_kept() {
    let e = env().await;
    let a = e.token("contacts:dav").await;
    // Named after one id, with another as its UID, and lines Rave does not model.
    let res = format!("{OWN}file-name.vcf");
    let sent = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Example//Phone//EN\r\nUID:client-uid-1\r\nFN:Alice Example\r\nN:Example;Alice;;;\r\n\
EMAIL;TYPE=WORK:alice.keep@example.com\r\nNICKNAME:Ally\r\nitem1.URL:https://example.com/alice\r\nitem1.X-ABLabel:blog\r\nX-EXAMPLE-APP-ID:42\r\n\
CATEGORIES:Friends\r\nEND:VCARD\r\n";
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-none-match", "*")], sent).await.0, StatusCode::CREATED);
    assert_eq!(e.contact_id("alice.keep@example.com").await.as_deref(), Some("file-name"), "the card's name is the contact's id");
    let (status, _, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(got.contains("UID:client-uid-1\r\n") && !got.contains("UID:file-name"), "{got}");
    for line in ["NICKNAME:Ally\r\n", ".URL:https://example.com/alice\r\n", ".X-ABLabel:blog\r\n", "X-EXAMPLE-APP-ID:42\r\n", "CATEGORIES:Friends\r\n"] {
        assert!(got.contains(line), "{line}: {got}");
    }
    assert_eq!(got.matches("FN:").count(), 1, "{got}");

    // Edited in Rave: Rave's fields win, the rest stays.
    let id = "file-name";
    let mut contact = e.call("GET", &format!("/api/contacts/{id}"), None).await.1;
    contact["name"] = "Alice Renamed".into();
    contact["company"] = "Example Ltd".into();
    let (status, v) = e.call("POST", "/api/contacts", Some(contact)).await;
    assert!(status.is_success(), "{v}");
    let (_, h, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert!(got.contains("FN:Alice Renamed\r\n") && got.contains("ORG:Example Ltd\r\n") && !got.contains("FN:Alice Example"), "{got}");
    assert!(got.contains("NICKNAME:Ally\r\n") && got.contains("X-EXAMPLE-APP-ID:42\r\n") && got.contains("UID:client-uid-1\r\n"), "{got}");

    // A group naming the member by its UID; the group card names it so too.
    let group = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:g-kept\r\nFN:Kept\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:client-uid-1\r\nEND:VCARD\r\n";
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}g-kept.vcf"), &[], group).await.0, StatusCode::CREATED);
    let members = e.db(|c| crate::db::contact_groups::list_group_members(c, "g-kept").map_err(String::from)).await;
    assert_eq!(members.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![id]);
    let (_, _, g) = e.dav(Some(&a), "GET", &format!("{OWN}g-kept.vcf"), &[], "").await;
    assert!(g.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:client-uid-1\r\n"), "{g}");

    // The phone takes the nickname off: it goes; the rest it sent stays.
    let without = got.replace("NICKNAME:Ally\r\n", "");
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", &etag(&h).unwrap())], &without).await.0, StatusCode::NO_CONTENT);
    let (_, _, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert!(!got.contains("NICKNAME") && got.contains("X-EXAMPLE-APP-ID:42\r\n") && got.contains("FN:Alice Renamed"), "{got}");
    assert_eq!(got.matches(".URL:").count(), 1, "carried once: {got}");

    // Every card a phone writes is kept (it is served from it); deleting the contact takes its row.
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}plain.vcf"), &[], &card("plain", "Plain", "plain@example.com").replace("NICKNAME:Al\r\n", "")).await.0, StatusCode::CREATED);
    let rows = || e.db(|c| c.query_row("SELECT group_concat(contact_id) FROM (SELECT contact_id FROM own_cards ORDER BY contact_id)", [], |r| r.get::<_, Option<String>>(0)).map_err(|e| e.to_string()));
    assert_eq!(rows().await.as_deref(), Some("file-name,plain"));
    assert_eq!(e.dav(Some(&a), "DELETE", &res, &[], "").await.0, StatusCode::NO_CONTENT);
    assert_eq!(rows().await.as_deref(), Some("plain"));
}

#[tokio::test]
async fn an_iphone_card_comes_back_as_it_was_written() {
    let e = env().await;
    let a = e.token("contacts:dav").await;
    let res = format!("{OWN}ios-1.vcf");
    let sent = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Apple Inc.//iPhone OS 18.2//EN\r\nN:Example;Alice;Marie;Dr.;PhD\r\nFN:Dr. Alice Marie Example PhD\r\n\
ORG:Example Ltd;Sales;EMEA\r\nX-ABShowAs:COMPANY\r\nitem1.EMAIL;type=INTERNET;type=pref:alice.ios@example.com\r\nitem1.X-ABLabel:_$!<Other>!$_\r\n\
TEL;type=CELL;type=VOICE;type=pref:+1 555 0142\r\nitem2.ADR;type=WORK;type=pref:;;1 Example Street;Springfield;;12345;USA\r\n\
item2.X-ABADR:us\r\nLABEL;type=WORK:1 Example Street\\nSpringfield 12345\\nUSA\r\nPHOTO;VALUE=uri:https://example.com/alice.jpg\r\nUID:ios-uid-1\r\nEND:VCARD\r\n";
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-none-match", "*")], sent).await.0, StatusCode::CREATED);
    let (status, h, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert_eq!(status, StatusCode::OK);
    for line in [
        "N:Example;Alice;Marie;Dr.;PhD\r\n",
        "ORG:Example Ltd;Sales;EMEA\r\n",
        "X-ABShowAs:COMPANY\r\n",
        "LABEL;type=WORK:1 Example Street\\nSpringfield 12345\\nUSA\r\n",
        "PHOTO;VALUE=uri:https://example.com/alice.jpg\r\n",
        "item1.EMAIL;type=INTERNET;type=pref:alice.ios@example.com\r\n",
        "item2.ADR;type=WORK;type=pref:;;1 Example Street;Springfield;;12345;USA\r\n",
        "UID:ios-uid-1\r\n",
    ] {
        assert!(got.contains(line), "{line}: {got}");
    }
    // The same card each time, and sent back as it came it is the same again.
    assert_eq!(e.dav(Some(&a), "GET", &res, &[], "").await.2, got);
    let tag = etag(&h).unwrap();
    assert_eq!(e.dav(Some(&a), "PUT", &res, &[("if-match", &tag)], &got).await.0, StatusCode::NO_CONTENT);
    let (_, h2, again) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert_eq!((again.as_str(), etag(&h2)), (got.as_str(), Some(tag)));

    // Edited in Rave: what changed is written anew, the rest stays as the phone wrote it.
    let mut contact = e.call("GET", "/api/contacts/ios-1", None).await.1;
    contact["notes"] = "Met at the fair".into();
    contact["phones"] = serde_json::json!([{ "value": "+1 555 0143", "types": ["cell"] }]);
    let (status, v) = e.call("POST", "/api/contacts", Some(contact)).await;
    assert!(status.is_success(), "{v}");
    let (_, _, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert!(got.contains("NOTE:Met at the fair\r\n") && got.contains("+1 555 0143") && !got.contains("0142"), "{got}");
    assert!(got.contains("N:Example;Alice;Marie;Dr.;PhD\r\n") && got.contains("ORG:Example Ltd;Sales;EMEA\r\n") && got.contains("X-ABShowAs:COMPANY\r\n"), "{got}");
    assert!(!got.contains("REV:"), "{got}");
}

#[tokio::test]
async fn multiget_and_query_reports() {
    let e = env().await;
    let a = e.token("contacts:dav").await;
    for (id, name, mail) in [("q1", "Alice Query", "alice.q@example.com"), ("q2", "Bob Query", "bob.q@example.org")] {
        assert_eq!(e.dav(Some(&a), "PUT", &format!("{OWN}{id}.vcf"), &[], &card(id, name, mail)).await.0, StatusCode::CREATED);
    }
    let mg = format!(
        r#"<C:addressbook-multiget xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"><D:prop><D:getetag/><C:address-data/></D:prop><D:href>{OWN}q1.vcf</D:href><D:href>http://rave.example.com{OWN}q2.vcf</D:href><D:href>{OWN}gone.vcf</D:href><D:href>{HOME}other/q1.vcf</D:href></C:addressbook-multiget>"#
    );
    let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[("depth", "1")], &mg).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    let (ok, gone) = hrefs(&body);
    assert_eq!(ok, vec![format!("{OWN}q1.vcf"), format!("{OWN}q2.vcf")], "{body}");
    assert_eq!(gone.len(), 2, "{body}");
    assert!(body.contains("FN:Alice Query") && body.contains("FN:Bob Query"), "{body}");

    let query = |filter: &str| format!(r#"<C:addressbook-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"><D:prop><D:getetag/></D:prop><C:filter>{filter}</C:filter></C:addressbook-query>"#);
    let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &query(r#"<C:prop-filter name="EMAIL"><C:text-match match-type="ends-with">@EXAMPLE.org</C:text-match></C:prop-filter>"#)).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    assert_eq!(hrefs(&body).0, vec![format!("{OWN}q2.vcf")], "{body}");
    let (_, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &query(r#"<C:prop-filter name="UID"><C:text-match match-type="equals">q1</C:text-match></C:prop-filter>"#)).await;
    assert_eq!(hrefs(&body).0, vec![format!("{OWN}q1.vcf")], "{body}");
    let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], &query(r#"<C:prop-filter name="TEL"><C:param-filter name="TYPE"/></C:prop-filter>"#)).await;
    assert!(status == StatusCode::FORBIDDEN && body.contains("supported-filter"), "{status} {body}");
    let (status, _, body) = e.dav(Some(&a), "REPORT", OWN, &[], r#"<D:expand-property xmlns:D="DAV:"/>"#).await;
    assert!(status == StatusCode::FORBIDDEN && body.contains("supported-report"), "{status} {body}");
}

#[tokio::test]
async fn an_accounts_address_book_is_served_from_its_cards() {
    let e = env().await;
    let a = e.token("contacts:dav").await;
    e.account_book(true).await;
    let bob = e.contact_id("bob@example.com").await.expect("the card's contact");
    let book = format!("{HOME}book-7/");
    let (status, _, body) = e.dav(Some(&a), "PROPFIND", &book, &[("depth", "1")], PROPS).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    assert_eq!(hrefs(&body).0, vec![book.clone(), format!("{book}{bob}.vcf")], "{body}");
    // The card as the account's server keeps it, what Rave does not read too.
    let (status, h, got) = e.dav(Some(&a), "GET", &format!("{book}{bob}.vcf"), &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(got.contains("VERSION:4.0") && got.contains("NICKNAME:Bobby") && got.contains("UID:bob-uid"), "{got}");
    // Not in Rave's own book.
    assert_eq!(e.dav(Some(&a), "GET", &format!("{OWN}{bob}.vcf"), &[], "").await.0, StatusCode::NOT_FOUND);
    // Rave cannot reach the account here: read-only, nothing changes.
    let (status, _, b) = e.dav(Some(&a), "PUT", &format!("{book}{bob}.vcf"), &[("if-match", &etag(&h).unwrap())], &got.replace("Bob Example", "Bob Changed")).await;
    assert!(status == StatusCode::FORBIDDEN && b.contains("need-privileges"), "{status} {b}");
    assert_eq!(e.dav(Some(&a), "DELETE", &format!("{book}{bob}.vcf"), &[], "").await.0, StatusCode::FORBIDDEN);
    assert_eq!(e.dav(Some(&a), "PUT", &format!("{book}new.vcf"), &[], &card("new", "New", "new@example.com")).await.0, StatusCode::FORBIDDEN);
    // A book switched off is gone.
    e.db(|c| c.execute("UPDATE card_books SET enabled = 0 WHERE id = 7", []).map_err(|e| e.to_string())).await;
    assert_eq!(e.dav(Some(&a), "PROPFIND", &book, &[("depth", "0")], PROPS).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn what_merges_brought_to_a_book_contact_is_served_and_kept_through_a_phone_edit() {
    use crate::contacts::write::{save_contact, Replacing};
    let e = env().await;
    let a = e.token("contacts:dav").await;
    e.account_book(true).await;
    let bob = e.contact_id("bob@example.com").await.expect("the card's contact");
    let extra = crate::db::contacts::LocalExtra { emails: vec!["bob@work.example.org".into()], phones: vec!["+1 555 0199".into()], addresses: vec![] };
    let b = bob.clone();
    e.db(move |c| crate::contacts::address_books::set_local_extra(c, &b, Some(&extra)).map_err(String::from)).await;
    let res = format!("{HOME}book-7/{bob}.vcf");
    let (status, _, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert_eq!(status, StatusCode::OK);
    // The phone sees them, beside the card as its server keeps it.
    assert!(got.contains("bob@work.example.org") && got.contains("+1 555 0199"), "{got}");
    assert!(got.contains("NICKNAME:Bobby") && got.contains("UID:bob-uid") && got.contains("EMAIL:bob@example.com"), "{got}");

    // What a phone's PUT saves (`put_contact`, which needs the account's
    // server; none is asked while only Rave's entries change).
    let save = |sent: String| {
        let (e, bob) = (&e, bob.clone());
        async move {
            let card = crate::contacts::vcard::parse(&sent).unwrap();
            let id = bob.clone();
            let had = e.db(move |c| crate::db::contacts::get_contact(c, &id).map_err(String::from)).await;
            let input = crate::carddav_server::contact_input(&card, had.as_ref(), &bob, Some(7));
            save_contact(&e.alice.1, &e.services.db_pool_manager, input, Replacing::Never).await.unwrap();
            let id = bob.clone();
            e.db(move |c| crate::db::contacts::get_contact(c, &id).map_err(String::from)).await.unwrap()
        }
    };
    // Sent back as served: the entries stay Rave's.
    let after = save(got.clone()).await;
    let x = after.local_extra.expect("kept");
    assert_eq!((x.emails.len(), x.phones.len()), (1, 1), "{x:?}");
    // Taken out on the phone: that one goes, the other stays; the server's card is as it was.
    let without = got.lines().filter(|l| !l.contains("555 0199")).map(|l| format!("{l}\n")).collect::<String>();
    let after = save(without).await;
    let x = after.local_extra.expect("the email stays");
    assert_eq!((x.emails.len(), x.phones.len()), (1, 0), "{x:?}");
    let stored = e.db(|c| c.query_row("SELECT raw FROM card_objects WHERE book_id = 7", [], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())).await;
    assert!(!stored.contains("bob@work.example.org") && !stored.contains("0199"), "{stored}");
    let (_, _, got) = e.dav(Some(&a), "GET", &res, &[], "").await;
    assert!(got.contains("bob@work.example.org") && !got.contains("0199"), "{got}");
}

#[tokio::test]
async fn the_switch_the_scope_and_the_demo() {
    let e = env_with(|c| c.carddav_server_enabled = false).await;
    assert_eq!(e.dav(None, "PROPFIND", "/.well-known/carddav", &[], "").await.0, StatusCode::NOT_FOUND);
    assert_eq!(e.dav(None, "OPTIONS", HOME, &[], "").await.0, StatusCode::NOT_FOUND);
    let both = e.token("calendar:dav contacts:dav").await;
    assert_eq!(e.dav(Some(&both), "PROPFIND", HOME, &[("depth", "0")], PROPS).await.0, StatusCode::NOT_FOUND);
    let (_, _, body) = e.dav(Some(&both), "PROPFIND", "/dav/principals/alice@example.com/", &[("depth", "0")], PROPS).await;
    assert!(!body.contains("/dav/addressbooks/"), "{body}");
    assert!(!e.dav(None, "OPTIONS", "/dav/", &[], "").await.1["dav"].to_str().unwrap().contains("addressbook"));
    // No new contacts app passwords.
    let (status, v) = e.call("POST", "/api/tokens", Some(serde_json::json!({ "name": "Phone", "scope": "contacts:dav" }))).await;
    assert!(status == StatusCode::BAD_REQUEST || status == StatusCode::UNAUTHORIZED, "{status} {v}");

    // Both servers off but contacts: the principal is the CardDAV server's.
    let e = env_with(|c| c.caldav_server_enabled = false).await;
    let both = e.token("calendar:dav contacts:dav").await;
    let (status, _, body) = e.dav(Some(&both), "PROPFIND", "/dav/principals/alice@example.com/", &[("depth", "0")], PROPS).await;
    assert_eq!(status, StatusCode::MULTI_STATUS);
    assert!(body.contains("<C:addressbook-home-set>") && !body.contains("calendar-home-set><D:href"), "{body}");
    assert_eq!(e.dav(Some(&both), "PROPFIND", "/dav/calendars/alice@example.com/", &[("depth", "0")], PROPS).await.0, StatusCode::NOT_FOUND);

    // The demo refuses what changes (403) or has nothing there (404).
    let e = env_with(|c| c.demo.mode = true).await;
    for (method, uri) in [("PROPFIND", "/.well-known/carddav"), ("GET", "/.well-known/carddav"), ("OPTIONS", HOME), ("PROPFIND", HOME)] {
        let status = e.dav(None, method, uri, &[("depth", "0")], "").await.0;
        assert!(matches!(status, StatusCode::NOT_FOUND | StatusCode::FORBIDDEN), "{method} {uri}: {status}");
    }
}
