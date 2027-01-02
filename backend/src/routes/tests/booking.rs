//! Booking pages and share links (#263, `crate::booking`) through the
//! router: alice owns the pages, bob and carol are users of this server,
//! and requests without a session are someone with the link. The page's
//! address is the only way in; anyone with the link confirms their address
//! by mail first; signed-in users book at once; two people taking the last
//! place at once get one booking; limits, approval, cancelling and moving
//! (the booker's calendar told by iTIP); share links show what their level
//! allows and stop at once when deleted; team pages (#331) read a host's
//! busy times only once they accept, and book everyone or one in turn.

use super::*;
use chrono::{Duration as CDuration, Utc};
use serde_json::{Value, json};

const ALICE: &str = "alice@example.com";
const BOB: &str = "bob@example.com";
const CAROL: &str = "carol@example.com";

type Auth = (String, String, String);

struct Env {
    t: TestEnv,
    app: Router,
    bob: Auth,
    bob_hash: String,
    carol: Auth,
    /// The client address requests come from (one per test, so the
    /// per-address limits of tests running at once do not add up).
    ip: std::net::IpAddr,
}

async fn env_with(change: impl FnOnce(&mut AppConfig)) -> Env {
    let t = TestEnv::builder(ALICE)
        .config(|c| {
            c.webauthn_rp_origin = Some("https://rave.example.com".into());
            change(c);
        })
        .build();
    let (bob, bob_hash) = t.add_user(BOB);
    let (carol, carol_hash) = t.add_user(CAROL);
    let logins = [(ALICE, t.hash.clone()), (BOB, bob_hash.clone()), (CAROL, carol_hash)];
    crate::db::server::with_server_db(&t.services.server_db, move |c| {
        for (login, hash) in &logins {
            crate::db::server::record_login(c, login, hash, 1)?;
        }
        Ok::<_, crate::db::DbError>(())
    })
    .await
    .unwrap();
    let app = create_router(t.services.clone());
    Env { t, app, bob, bob_hash, carol, ip: random_ip() }
}

/// An address in 10.0.0.0/8 nobody else in this run is likely to have.
fn random_ip() -> std::net::IpAddr {
    let n = rand::random::<u32>();
    std::net::IpAddr::from([10, (n >> 16) as u8, (n >> 8) as u8, n as u8])
}

async fn env() -> Env {
    env_with(|_| {}).await
}

/// `days` days from today at `hh:00` UTC, as RFC 3339.
fn at(days: i64, hh: u32) -> String {
    let d = (Utc::now() + CDuration::days(days)).date_naive();
    format!("{}T{hh:02}:00:00Z", d.format("%Y-%m-%d"))
}

fn every_day(start: &str, end: &str) -> Value {
    json!((0..7).map(|d| json!({ "day": d, "start": start, "end": end })).collect::<Vec<_>>())
}

fn code(v: &Value) -> &str {
    v["error"]["code"].as_str().unwrap_or_default()
}

impl Env {
    async fn call(&self, who: Option<&Auth>, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call_from(self.ip, who, method, uri, body).await
    }

    async fn call_from(&self, ip: std::net::IpAddr, who: Option<&Auth>, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri).header("x-requested-with", "XMLHttpRequest").header("content-type", "application/json");
        if let Some(a) = who {
            for (name, value) in auth_headers(&a.0, &a.1, &a.2) {
                req = req.header(name, value);
            }
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let mut req = req.body(body).unwrap();
        req.extensions_mut().insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(ip, 40000)));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn alice(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let a = self.t.auth.clone();
        self.call(Some(&a), method, uri, body).await
    }

    /// A page of alice's default calendar; its slug and id.
    async fn page(&self, extra: Value) -> (String, i64) {
        let mut body = json!({
            "calendar_id": 1,
            "mode": "free",
            "title": "Consultation",
            "audience": "both",
            "rules": { "time_zone": "UTC", "weekly": every_day("09:00", "17:00"), "durations": [60], "step": 60, "min_notice": 0, "horizon_days": 60 },
        });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (st, v) = self.alice("POST", "/api/calendar/booking-pages", Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        let slug = v["slug"].as_str().unwrap().to_string();
        assert_eq!(v["path"], format!("/b/{slug}"));
        (slug, v["id"].as_i64().unwrap())
    }

    async fn slots(&self, who: Option<&Auth>, slug: &str, days: i64) -> Vec<String> {
        let uri = match who {
            Some(_) => format!("/api/my-bookings/pages/{slug}?from={}&to={}", at(days, 0), at(days + 1, 0)),
            None => format!("/api/public/booking/{slug}?from={}&to={}", at(days, 0), at(days + 1, 0)),
        };
        let (st, v) = self.call(who, "GET", &uri, None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v["slots"].as_array().unwrap().iter().filter(|s| s["left"].as_u64() > Some(0)).map(|s| s["start"].as_str().unwrap().to_string()).collect()
    }

    /// The owner's outbox: (to, subject, text).
    fn outbox(&self) -> Vec<(String, String, String)> {
        let conn = self.t.db();
        conn.prepare("SELECT to_addrs, subject, text_body FROM outbox ORDER BY created_at, rowid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// The outgoing iTIP log: (method, recipients).
    fn itip(&self) -> Vec<(String, i64)> {
        let conn = self.t.db();
        conn.prepare("SELECT method, recipients FROM itip_log WHERE direction = 'out' ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn events(&self) -> Vec<(String, String, String)> {
        let conn = self.t.db();
        conn.prepare("SELECT title, status, attendees FROM calendar_events ORDER BY created_at, rowid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
}

/// The `#v=` or `#m=` reference in a mail's text.
fn reference(text: &str, kind: &str) -> String {
    let at = text.find(&format!("#{kind}=")).unwrap_or_else(|| panic!("no #{kind}= link in {text}"));
    text[at + 3..].split_whitespace().next().unwrap().to_string()
}

#[tokio::test]
async fn someone_with_the_link_books_after_confirming_their_address() {
    let e = env().await;
    let (slug, _) = e.page(json!({})).await;
    // The owner's events never show: only free slots.
    let (st, _) = e.alice("POST", "/api/calendar/events", Some(json!({ "title": "Doctor", "start_time": at(10, 9).trim_end_matches('Z'), "end_time": at(10, 10).trim_end_matches('Z'), "time_zone": "UTC" }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, v) = e.call(None, "GET", &format!("/api/public/booking/{slug}?from={}&to={}", at(10, 0), at(11, 0)), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(!v.to_string().contains("Doctor"), "{v}");
    assert_eq!((v["anonymous"].as_bool(), v["sign_in_required"].as_bool()), (Some(true), Some(false)));
    let free = e.slots(None, &slug, 10).await;
    assert_eq!(free.len(), 7, "09-17 minus the doctor: {free:?}");
    assert!(!free.contains(&at(10, 9)));

    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(10, 11), "name": "Dana", "email": "Dana@Example.org", "note": "First visit", "time_zone": "Europe/Stockholm" }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    assert_eq!(v["status"], "unverified");
    // Held: not offered to the next visitor, but no event yet.
    assert!(!e.slots(None, &slug, 10).await.contains(&at(10, 11)));
    assert_eq!(e.events().len(), 1);
    let mails = e.outbox();
    let (to, subject, text) = mails.last().unwrap().clone();
    assert!(to.contains("dana@example.org") && subject.starts_with("Confirm your booking"), "{to} {subject}");
    assert!(text.contains("https://rave.example.com/b/") && text.contains("(Europe/Stockholm)"), "{text}");
    let v_ref = reference(&text, "v");

    // A wrong token does nothing.
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": format!("{}.{}", &v_ref[..32], "A".repeat(43)) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, "BOOKING_BAD_TOKEN"));
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": v_ref }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "confirmed");
    // Opening it again shows it as it is.
    let (_, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": v_ref }))).await;
    assert_eq!(v["status"], "confirmed");
    let events = e.events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].0, "Consultation: Dana");
    assert!(events[1].2.contains("dana@example.org"));
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1)], "the booker is invited once");
    let (_, subject, text) = e.outbox().last().unwrap().clone();
    assert!(subject.starts_with("Booking confirmed"), "{subject}");
    let m_ref = reference(&text, "m");

    // The manage link shows the booking and cancels it; the booker gets the CANCEL.
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/manage"), Some(json!({ "ref": m_ref }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("confirmed")), "{v}");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/cancel"), Some(json!({ "ref": m_ref }))).await;
    assert_eq!((st, v["status"].as_str(), v["cancelled_by"].as_str()), (StatusCode::OK, Some("cancelled"), Some("booker")), "{v}");
    assert_eq!(e.events().len(), 1, "the booking's event went");
    assert_eq!(e.itip().last().unwrap().0, "CANCEL");
    assert!(e.slots(None, &slug, 10).await.contains(&at(10, 11)), "free again");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/cancel"), Some(json!({ "ref": m_ref }))).await;
    assert_eq!((st, code(&v)), (StatusCode::CONFLICT, "BOOKING_CLOSED"));
}

#[tokio::test]
async fn unconfirmed_bookings_are_limited_per_address() {
    let e = env().await;
    let (slug, _) = e.page(json!({})).await;
    for (i, hh) in [10, 11, 12].into_iter().enumerate() {
        let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(12, hh), "name": "Eve", "email": "eve@example.org" }))).await;
        if i < 2 {
            assert_eq!(st, StatusCode::CREATED, "{v}");
        } else {
            assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
        }
    }
    // Bad addresses and names are refused.
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(12, 14), "name": "X", "email": "not an address" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::BAD_REQUEST, "BOOKING_INVALID"));
    // A time that is not a slot is refused.
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(12, 20), "name": "X", "email": "x@example.org" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::CONFLICT, "BOOKING_SLOT_TAKEN"));
}

#[tokio::test]
async fn signed_in_users_book_at_once_and_manage_their_bookings() {
    let e = env().await;
    let (slug, page) = e.page(json!({})).await;
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(14, 9) }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    assert_eq!(v["status"], "confirmed");
    let id = v["booking"]["id"].as_str().unwrap().to_string();
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1)]);
    assert!(e.outbox().iter().all(|(_, s, _)| !s.starts_with("Confirm")), "no mail step");

    // My bookings.
    let (st, v) = e.call(Some(&e.bob), "GET", "/api/my-bookings", None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["bookings"].as_array().unwrap().len(), 1);
    assert_eq!(v["bookings"][0]["page_title"], "Consultation");
    let (_, v) = e.call(Some(&e.carol), "GET", "/api/my-bookings", None).await;
    assert!(v["bookings"].as_array().unwrap().is_empty());
    // Not carol's to cancel.
    let (st, _) = e.call(Some(&e.carol), "DELETE", &format!("/api/my-bookings/{id}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Moving: the new time is checked without the booking itself; the booker gets the update.
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/{id}/move"), Some(json!({ "start": at(14, 10) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["start"], at(14, 10));
    assert_eq!(e.itip().iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(), ["REQUEST", "REQUEST"]);
    // Onto a taken time: refused, nothing changes.
    let (st, _) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(14, 12) }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/{id}/move"), Some(json!({ "start": at(14, 12) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::CONFLICT, "BOOKING_SLOT_TAKEN"));
    let (_, v) = e.call(Some(&e.bob), "GET", "/api/my-bookings", None).await;
    assert_eq!(v["bookings"][0]["start"], at(14, 10));

    // The owner sees both, with the bookers' logins, and cancels carol's.
    let (st, v) = e.alice("GET", &format!("/api/calendar/booking-pages/{page}/bookings"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let list = v["bookings"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1]["booker_login"], CAROL);
    let carols = list[1]["id"].as_str().unwrap();
    let (st, v) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{carols}/cancel"), None).await;
    assert_eq!((st, v["cancelled_by"].as_str()), (StatusCode::OK, Some("owner")), "{v}");
    assert_eq!(e.itip().last().unwrap().0, "CANCEL");

    // Bob cancels his own.
    let (st, v) = e.call(Some(&e.bob), "DELETE", &format!("/api/my-bookings/{id}"), None).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("cancelled")), "{v}");
    assert_eq!(e.events().len(), 0);

    // When the owner deletes a booking's event in the calendar, it counts as cancelled by them.
    let (_, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(14, 15) }))).await;
    let id = v["booking"]["id"].as_str().unwrap().to_string();
    let event: String = e.t.db().query_row("SELECT event_id FROM bookings WHERE id = ?1", [&id], |r| r.get(0)).unwrap();
    let (st, _) = e.alice("DELETE", &format!("/api/calendar/events/{event}"), None).await;
    assert!(st.is_success());
    let (_, v) = e.call(Some(&e.bob), "GET", "/api/my-bookings", None).await;
    let mine = v["bookings"].as_array().unwrap().iter().find(|b| b["id"] == id.as_str()).unwrap().clone();
    assert_eq!((mine["status"].as_str(), mine["cancelled_by"].as_str()), (Some("cancelled"), Some("owner")));
}

#[tokio::test]
async fn two_bookers_taking_the_last_place_at_once_get_one_booking() {
    let e = env().await;
    let (slug, _) = e.page(json!({ "mode": "slots", "title": "Sauna", "rules": { "time_zone": "UTC", "weekly": every_day("16:00", "19:00"), "capacity": 1, "min_notice": 0, "horizon_days": 60 } })).await;
    let start = at(15, 16);
    let body = json!({ "start": start });
    let uri = format!("/api/my-bookings/pages/{slug}");
    let (a, b) = tokio::join!(e.call(Some(&e.bob), "POST", &uri, Some(body.clone())), e.call(Some(&e.carol), "POST", &uri, Some(body)));
    let mut statuses = [a.0, b.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT], "{a:?} {b:?}");
    let held: i64 = e.t.db().query_row("SELECT COUNT(*) FROM bookings WHERE status = 'confirmed'", [], |r| r.get(0)).unwrap();
    assert_eq!(held, 1);
    // The full slot shows with no place left.
    let (_, v) = e.call(Some(&e.bob), "GET", &format!("/api/my-bookings/pages/{slug}?from={}&to={}", at(15, 0), at(16, 0)), None).await;
    assert_eq!(v["slots"][0]["left"], 0, "{v}");

    // Capacity 2: three people at once (with the link), two get a place.
    let (slug, _) = e.page(json!({ "mode": "slots", "title": "Laundry", "rules": { "time_zone": "UTC", "weekly": every_day("07:00", "10:00"), "capacity": 2, "min_notice": 0, "horizon_days": 60 } })).await;
    let uri = format!("/api/public/booking/{slug}/book");
    let mk = |n: &str| json!({ "start": at(16, 7), "name": n, "email": format!("{}@example.org", n.to_lowercase()) });
    let (x, y, z) = tokio::join!(e.call(None, "POST", &uri, Some(mk("Ann"))), e.call(None, "POST", &uri, Some(mk("Ben"))), e.call(None, "POST", &uri, Some(mk("Cy"))));
    let created = [x.0, y.0, z.0].iter().filter(|s| **s == StatusCode::CREATED).count();
    assert_eq!(created, 2, "{x:?} {y:?} {z:?}");
}

#[tokio::test]
async fn per_booker_limits_and_listed_users() {
    let e = env().await;
    let (slug, _) = e.page(json!({
        "mode": "slots",
        "title": "Sauna",
        "audience": "listed",
        "allowed": [" Bob@Example.com "],
        "rules": { "time_zone": "UTC", "weekly": every_day("16:00", "17:00"), "max_open": 1, "min_notice": 0, "horizon_days": 60 },
    }))
    .await;
    let uri = format!("/api/my-bookings/pages/{slug}");
    let (st, v) = e.call(Some(&e.bob), "POST", &uri, Some(json!({ "start": at(20, 16) }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let (st, v) = e.call(Some(&e.bob), "POST", &uri, Some(json!({ "start": at(21, 16) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::CONFLICT, "BOOKING_LIMIT"), "{v}");
    // Carol is not listed: no times, no booking.
    let (st, v) = e.call(Some(&e.carol), "GET", &uri, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!((v["may_book"].as_bool(), v["slots"].as_array().map(Vec::len)), (Some(false), Some(0)), "{v}");
    let (st, v) = e.call(Some(&e.carol), "POST", &uri, Some(json!({ "start": at(22, 16) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "BOOKING_NOT_ALLOWED"));
    // Nobody without signing in either.
    let (_, v) = e.call(None, "GET", &format!("/api/public/booking/{slug}"), None).await;
    assert_eq!((v["sign_in_required"].as_bool(), v["slots"].as_array().map(Vec::len)), (Some(true), Some(0)), "{v}");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(22, 16), "name": "X", "email": "x@example.org" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "BOOKING_SIGN_IN"));
}

#[tokio::test]
async fn the_owner_approves_or_declines() {
    let e = env().await;
    let (slug, page) = e.page(json!({ "mode": "slots", "title": "Hall", "rules": { "time_zone": "UTC", "weekly": every_day("10:00", "12:00"), "approval": true, "min_notice": 0, "horizon_days": 60 } })).await;
    let uri = format!("/api/my-bookings/pages/{slug}");
    let (_, v) = e.call(Some(&e.bob), "POST", &uri, Some(json!({ "start": at(25, 10) }))).await;
    assert_eq!(v["status"], "pending", "{v}");
    let bobs = v["booking"]["id"].as_str().unwrap().to_string();
    // A tentative event without guests: nobody is invited yet.
    assert_eq!(e.events()[0].1, "tentative");
    assert!(e.itip().is_empty());
    let (_, v) = e.call(Some(&e.carol), "POST", &uri, Some(json!({ "start": at(26, 10) }))).await;
    let carols = v["booking"]["id"].as_str().unwrap().to_string();
    // The list of pages counts the bookings to come and those waiting for alice.
    let counts = |v: &Value| (v["pages"][0]["coming"].as_i64(), v["pages"][0]["pending"].as_i64());
    let (_, v) = e.alice("GET", "/api/calendar/booking-pages", None).await;
    assert_eq!(counts(&v), (Some(2), Some(2)), "{v}");

    let (st, v) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{bobs}/approve"), None).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("confirmed")), "{v}");
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1)]);
    let (st, v) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{carols}/decline"), None).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("declined")), "{v}");
    let (_, v) = e.alice("GET", "/api/calendar/booking-pages", None).await;
    assert_eq!(counts(&v), (Some(1), Some(0)), "a declined booking does not count: {v}");
    assert!(e.outbox().iter().any(|(to, s, _)| to.contains(CAROL) && s.starts_with("Booking declined")));
    assert_eq!(e.events().len(), 1);
    // Twice: refused.
    let (st, _) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{carols}/decline"), None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    // Bob cannot act as the owner.
    let (st, _) = e.call(Some(&e.bob), "POST", &format!("/api/calendar/booking-pages/{page}/bookings/{bobs}/cancel"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn pages_are_found_only_by_their_address_and_while_enabled() {
    let e = env().await;
    let (slug, page) = e.page(json!({})).await;
    let unknown = "A".repeat(22);
    for uri in [format!("/api/public/booking/{unknown}"), "/api/public/booking/short".to_string(), "/api/public/booking/..%2F..%2Fetc".to_string()] {
        let (st, v) = e.call(None, "GET", &uri, None).await;
        assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, "BOOKING_NOT_FOUND"), "{uri}");
    }
    // Invalid settings are refused with what is wrong.
    let (st, v) = e.alice("PUT", &format!("/api/calendar/booking-pages/{page}"), Some(json!({ "calendar_id": 1, "mode": "free", "title": "x", "rules": { "time_zone": "Nowhere/Land" } }))).await;
    assert_eq!((st, code(&v)), (StatusCode::BAD_REQUEST, "BOOKING_INVALID"), "{v}");
    assert_eq!(v["error"]["detail"], "time_zone");
    let (st, v) = e.alice("POST", "/api/calendar/booking-pages", Some(json!({ "calendar_id": 999, "mode": "free", "title": "x" }))).await;
    assert_eq!((st, v["error"]["detail"].as_str()), (StatusCode::BAD_REQUEST, Some("calendar_id")));
    // Disabled: the one 404; enabled again: back.
    let (st, v) = e.alice("PUT", &format!("/api/calendar/booking-pages/{page}"), Some(json!({ "calendar_id": 1, "mode": "free", "title": "Consultation", "enabled": false }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, _) = e.call(None, "GET", &format!("/api/public/booking/{slug}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Bob cannot change or see alice's pages.
    let (st, _) = e.call(Some(&e.bob), "PUT", &format!("/api/calendar/booking-pages/{page}"), Some(json!({ "calendar_id": 1, "mode": "free", "title": "Mine" }))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (_, v) = e.call(Some(&e.bob), "GET", "/api/calendar/booking-pages", None).await;
    assert!(v["pages"].as_array().unwrap().is_empty());
    // Deleted: its address goes.
    let (st, _) = e.alice("DELETE", &format!("/api/calendar/booking-pages/{page}"), None).await;
    assert_eq!(st, StatusCode::OK);
    let left: i64 = crate::db::server::with_server_db(&e.t.services.server_db, |c| c.query_row("SELECT COUNT(*) FROM booking_links", [], |r| r.get(0)).map_err(|e| e.to_string())).await.unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn with_public_pages_off_only_signed_in_users_book() {
    let e = env_with(|c| c.calendar_public_pages = false).await;
    let (slug, _) = e.page(json!({})).await;
    let (_, v) = e.call(None, "GET", &format!("/api/public/booking/{slug}"), None).await;
    assert_eq!((v["anonymous"].as_bool(), v["sign_in_required"].as_bool()), (Some(false), Some(true)), "{v}");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": at(10, 9), "name": "X", "email": "x@example.org" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "BOOKING_PUBLIC_OFF"));
    let (st, _) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(10, 9) }))).await;
    assert_eq!(st, StatusCode::CREATED);
    // No share links either.
    let (st, v) = e.alice("POST", "/api/calendar/calendars/1/links", Some(json!({ "level": "busy" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "BOOKING_PUBLIC_OFF"));
}

#[tokio::test]
async fn the_health_check_says_when_links_for_people_outside_are_on_a_local_address() {
    let caps = |v: &Value| v["capabilities"].as_array().unwrap().iter().filter_map(|c| c.as_str().map(str::to_string)).collect::<Vec<_>>();
    let e = env().await;
    let (st, v) = e.call(None, "GET", "/api/health", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(!caps(&v).contains(&"public_links_local".to_string()), "https://rave.example.com is public: {v}");
    let e = env_with(|c| c.webauthn_rp_origin = Some("http://192.168.1.10:3011".into())).await;
    let (_, v) = e.call(None, "GET", "/api/health", None).await;
    assert!(caps(&v).contains(&"public_links_local".to_string()), "{v}");
    let (_, v) = e.alice("GET", "/api/calendar/booking-pages", None).await;
    assert_eq!(v["base"], "http://192.168.1.10:3011", "the links are on that address");
}

#[tokio::test]
async fn booking_pages_are_off_in_the_demo() {
    let e = env_with(|c| c.demo.mode = true).await;
    let (st, _) = e.alice("GET", "/api/calendar/booking-pages", None).await;
    assert!(st.is_client_error(), "{st}");
    let (st, _) = e.alice("POST", "/api/calendar/booking-pages", Some(json!({ "calendar_id": 1, "mode": "free", "title": "x" }))).await;
    assert!(st.is_client_error(), "{st}");
}

#[tokio::test]
async fn share_links_show_what_their_level_allows_until_deleted() {
    let e = env().await;
    let start = at(5, 9);
    let (st, _) = e.alice("POST", "/api/calendar/events", Some(json!({ "title": "Dentist", "location": "Main St 1", "description": "Bring card", "start_time": start.trim_end_matches('Z'), "end_time": at(5, 10).trim_end_matches('Z'), "time_zone": "UTC", "attendees": "[\"bob@example.com\"]" }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let mut tokens = Vec::new();
    for level in ["busy", "titles", "full"] {
        let (st, v) = e.alice("POST", "/api/calendar/calendars/1/links", Some(json!({ "level": level }))).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        tokens.push((v["token"].as_str().unwrap().to_string(), v["id"].as_i64().unwrap()));
    }
    let (st, v) = e.alice("POST", "/api/calendar/calendars/1/links", Some(json!({ "level": "everything" }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    let range = format!("from={}&to={}", at(5, 0), at(6, 0));
    let get = |t: &str| format!("/api/public/calendar/{t}?{range}");
    let (st, busy) = e.call(None, "GET", &get(&tokens[0].0), None).await;
    assert_eq!(st, StatusCode::OK, "{busy}");
    assert_eq!(busy["events"][0]["start"], start);
    for word in ["Dentist", "Main St", "Bring card", "bob@"] {
        assert!(!busy.to_string().contains(word), "{busy}");
    }
    let (_, titles) = e.call(None, "GET", &get(&tokens[1].0), None).await;
    assert_eq!(titles["events"][0]["title"], "Dentist");
    assert!(!titles.to_string().contains("Main St") && !titles.to_string().contains("bob@"), "{titles}");
    let (_, full) = e.call(None, "GET", &get(&tokens[2].0), None).await;
    assert_eq!((full["events"][0]["location"].as_str(), full["events"][0]["description"].as_str()), (Some("Main St 1"), Some("Bring card")));
    assert!(!full.to_string().contains("bob@"), "guests are never shown: {full}");

    // The feed.
    let req = Request::builder().uri(format!("/api/public/calendar/{}/calendar.ics", tokens[1].0)).body(Body::empty()).unwrap();
    let res = e.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()["content-type"].to_str().unwrap().starts_with("text/calendar"));
    assert_eq!(res.headers()["cache-control"], "no-store");
    let text = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(text.contains("SUMMARY:Dentist") && !text.contains("Main St") && !text.contains("ATTENDEE"), "{text}");

    // Deleted: gone at once; and a link of the wrong shape or unknown is the same 404.
    let (st, _) = e.alice("DELETE", &format!("/api/calendar/links/{}", tokens[0].1), None).await;
    assert_eq!(st, StatusCode::OK);
    for t in [tokens[0].0.clone(), "x".repeat(32), "short".into()] {
        let (st, _) = e.call(None, "GET", &get(&t), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{t}");
    }
    let (_, v) = e.alice("GET", "/api/calendar/booking-pages", None).await;
    assert_eq!(v["links"].as_array().unwrap().len(), 2);
    assert!(v["links"][0]["feed"].as_str().unwrap().ends_with("/calendar.ics"));
}

#[tokio::test]
async fn accounts_on_a_mail_server_of_their_own_are_no_users_of_this_server() {
    // With ALLOW_CUSTOM_MAIL_SERVERS anyone can sign in as bob@example.com
    // through a server of their own: that account must not pass as bob.
    let e = env().await;
    let hash = e.bob_hash.clone();
    crate::db::server::with_server_db(&e.t.services.server_db, move |c| {
        c.execute("INSERT INTO custom_host_dirs (user_hash, login, imap_host) VALUES (?1, ?2, 'imap.other.example')", [hash.as_str(), BOB]).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let (listed, _) = e.page(json!({ "title": "Listed", "audience": "listed", "allowed": [BOB] })).await;
    let (server, _) = e.page(json!({ "title": "Server", "audience": "server" })).await;
    for slug in [&listed, &server] {
        let (st, v) = e.call(Some(&e.bob), "GET", &format!("/api/my-bookings/pages/{slug}"), None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!((v["signed_in"].as_bool(), v["may_book"].as_bool(), v["sign_in_required"].as_bool()), (Some(false), Some(false), Some(true)), "{v}");
        assert_eq!(v["slots"].as_array().map(Vec::len), Some(0), "no times shown: {v}");
        let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(10, 9) }))).await;
        assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "BOOKING_NOT_ALLOWED"), "{v}");
    }
    // On a page for anyone with the link, it books as anyone does: with the mail step.
    let (both, _) = e.page(json!({})).await;
    let (_, v) = e.call(Some(&e.bob), "GET", &format!("/api/my-bookings/pages/{both}"), None).await;
    assert_eq!((v["signed_in"].as_bool(), v["anonymous"].as_bool()), (Some(false), Some(true)), "{v}");
    let (st, _) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{both}"), Some(json!({ "start": at(10, 9) }))).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let held: i64 = e.t.db().query_row("SELECT COUNT(*) FROM bookings", [], |r| r.get(0)).unwrap();
    assert_eq!(held, 0);
    // Carol, a user of this server, still books on the server page.
    let (st, _) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/pages/{server}"), Some(json!({ "start": at(10, 9) }))).await;
    assert_eq!(st, StatusCode::CREATED);
}

/// A booking with the link from `ip`.
async fn book_from(e: &Env, ip: std::net::IpAddr, slug: &str, start: String, name: &str, email: &str) -> (StatusCode, Value) {
    e.call_from(ip, None, "POST", &format!("/api/public/booking/{slug}/book"), Some(json!({ "start": start, "name": name, "email": email }))).await
}

#[tokio::test]
async fn unconfirmed_holds_cannot_lock_a_page() {
    let e = env().await;
    let (slug, page) = e.page(json!({})).await;
    // One address: three bookings waiting for their confirmation, then no more.
    let me = e.ip;
    for i in 0..3 {
        let (st, v) = book_from(&e, me, &slug, at(10, 9 + i), "Ann", &format!("ann{i}@example.org")).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
    }
    let (st, v) = book_from(&e, me, &slug, at(10, 12), "Ann", "ann9@example.org").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
    // Others are not held up by it.
    let (st, v) = book_from(&e, random_ip(), &slug, at(10, 12), "Ben", "ben@example.org").await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    // Confirming one gives the address its place back.
    let (_, _, text) = e.outbox().into_iter().find(|(to, _, _)| to.contains("ann0@example.org")).unwrap();
    let (st, v) = e.call_from(me, None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": reference(&text, "v") }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("confirmed")), "{v}");
    let (st, v) = book_from(&e, me, &slug, at(10, 13), "Ann", "ann9@example.org").await;
    assert_eq!(st, StatusCode::CREATED, "{v}");

    // Bookings never confirmed do not use up the page's hour: sixty that ran out, and it still books.
    let id = page;
    let conn = e.t.db();
    let now = Utc::now().timestamp();
    for i in 0..60 {
        conn.execute(
            "INSERT INTO bookings (id, page_id, start_at, end_at, status, name, email, secret_hash, created_at, updated_at) VALUES (?1, ?2, ?3, ?3 + 3600, 'expired', 'X', 'x@example.org', 'h', ?4, ?4)",
            rusqlite::params![format!("{i:032x}"), id, now + 86_400 * 20, now],
        )
        .unwrap();
    }
    drop(conn);
    let (st, v) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(11, 9) }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
}

#[tokio::test]
async fn confirmation_mails_are_limited_per_mailbox_and_domain_and_carry_no_name() {
    let e = env().await;
    let (slug, _) = e.page(json!({})).await;
    // One mailbox spelled three ways: two bookings, not three.
    let (st, _) = book_from(&e, random_ip(), &slug, at(10, 9), "Visit https://spam.example\nnow", "eve+a@example.org").await;
    assert_eq!(st, StatusCode::CREATED);
    let (_, _, text) = e.outbox().last().unwrap().clone();
    assert!(text.starts_with("Hello,\r\n") && !text.contains("spam.example"), "the booker's words are not in the mail: {text}");
    let (st, _) = book_from(&e, random_ip(), &slug, at(10, 10), "Eve", "E.ve@example.org").await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, v) = book_from(&e, random_ip(), &slug, at(10, 11), "Eve", "eve+b@example.org").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
    // The name is one line in the calendar too.
    let name: String = e.t.db().query_row("SELECT name FROM bookings WHERE email = 'eve+a@example.org'", [], |r| r.get(0)).unwrap();
    assert_eq!(name, "Visit https://spam.example now");
    // Five waiting at one domain, then that domain waits.
    for i in 0..3 {
        let (st, v) = book_from(&e, random_ip(), &slug, at(10, 12 + i), "X", &format!("x{i}@example.org")).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
    }
    let (st, v) = book_from(&e, random_ip(), &slug, at(10, 15), "Y", "y@example.org").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
    let (st, _) = book_from(&e, random_ip(), &slug, at(10, 15), "Y", "y@example.net").await;
    assert_eq!(st, StatusCode::CREATED);
    // The domain counts as its site: another host under it waits too.
    let (st, v) = book_from(&e, random_ip(), &slug, at(10, 16), "Z", "z@mail.example.org").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "BOOKING_BUSY"), "{v}");
    // Big free-mail providers are not limited per domain.
    for i in 0..6 {
        let (st, v) = book_from(&e, random_ip(), &slug, at(11, 9 + i), "G", &format!("g{i}@gmail.com")).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
    }
}

#[tokio::test]
async fn a_confirmation_after_the_hold_still_books_a_free_time() {
    let e = env().await;
    let (slug, _) = e.page(json!({})).await;
    let (st, _) = book_from(&e, e.ip, &slug, at(10, 11), "Dana", "dana@example.org").await;
    assert_eq!(st, StatusCode::CREATED);
    let v_ref = reference(&e.outbox().last().unwrap().2, "v");
    // The hold runs out, and the booking is marked so.
    e.t.db().execute("UPDATE bookings SET hold_until = 1", []).unwrap();
    let (st, _) = book_from(&e, random_ip(), &slug, at(10, 12), "Finn", "finn@example.org").await;
    assert_eq!(st, StatusCode::CREATED);
    let status: String = e.t.db().query_row("SELECT status FROM bookings WHERE email = 'dana@example.org'", [], |r| r.get(0)).unwrap();
    assert_eq!(status, "expired");
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": v_ref }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("confirmed")), "{v}");
    // Taken by someone else meanwhile: told so.
    let (st, _) = book_from(&e, random_ip(), &slug, at(10, 13), "Gus", "gus@example.org").await;
    assert_eq!(st, StatusCode::CREATED);
    let g_ref = reference(&e.outbox().last().unwrap().2, "v");
    e.t.db().execute("UPDATE bookings SET hold_until = 1 WHERE email = 'gus@example.org'", []).unwrap();
    let (st, _) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(10, 13) }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, v) = e.call(None, "POST", &format!("/api/public/booking/{slug}/verify"), Some(json!({ "ref": g_ref }))).await;
    assert_eq!((st, code(&v)), (StatusCode::CONFLICT, "BOOKING_SLOT_TAKEN"), "{v}");
}

#[tokio::test]
async fn a_move_by_the_booker_waits_for_approval_again() {
    let e = env().await;
    let (slug, page) = e.page(json!({ "mode": "slots", "title": "Hall", "rules": { "time_zone": "UTC", "weekly": every_day("10:00", "12:00"), "approval": true, "min_notice": 0, "horizon_days": 60 } })).await;
    let (_, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(25, 10) }))).await;
    let id = v["booking"]["id"].as_str().unwrap().to_string();
    let (st, v) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{id}/approve"), None).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("confirmed")), "{v}");
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1)]);

    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/{id}/move"), Some(json!({ "start": at(26, 10) }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("pending")), "{v}");
    let events = e.events();
    assert_eq!((events[0].1.as_str(), events[0].2.as_str()), ("tentative", "[]"), "no guest until approved");
    let (method, _) = e.itip().last().unwrap().clone();
    assert_eq!(method, "CANCEL", "the booker's calendar lets the old time go");
    // Approved again: confirmed at the new time, and invited again.
    let (st, v) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{id}/approve"), None).await;
    assert_eq!((st, v["status"].as_str(), v["start"].as_str()), (StatusCode::OK, Some("confirmed"), Some(at(26, 10).as_str())), "{v}");
    assert_eq!(e.itip().last().unwrap().0, "REQUEST");
    // Approving twice, or after a cancel: refused.
    let (st, _) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/bookings/{id}/approve"), None).await;
    assert_eq!(st, StatusCode::CONFLICT);
}

#[tokio::test]
async fn share_links_keep_bookers_to_themselves() {
    let e = env().await;
    let (slug, _) = e.page(json!({ "title": "Sauna" })).await;
    let (st, _) = e.call(Some(&e.bob), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(5, 9), "note": "Bring towels" }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let mut tokens = Vec::new();
    for level in ["titles", "full"] {
        let (_, v) = e.alice("POST", "/api/calendar/calendars/1/links", Some(json!({ "level": level }))).await;
        tokens.push(v["token"].as_str().unwrap().to_string());
    }
    let range = format!("from={}&to={}", at(5, 0), at(6, 0));
    let (_, titles) = e.call(None, "GET", &format!("/api/public/calendar/{}?{range}", tokens[0]), None).await;
    assert_eq!(titles["events"][0]["title"], "Sauna", "{titles}");
    let (_, full) = e.call(None, "GET", &format!("/api/public/calendar/{}?{range}", tokens[1]), None).await;
    let shown = full.to_string();
    assert!(shown.contains("Bring towels") && !shown.contains("bob@"), "{full}");
    // A range from long ago is cut to what the feed covers.
    let (_, old) = e.call(None, "GET", &format!("/api/public/calendar/{}?from=2001-01-01T00:00:00Z&to=2001-02-01T00:00:00Z", tokens[0]), None).await;
    let from = chrono::DateTime::parse_from_rfc3339(old["from"].as_str().unwrap()).unwrap();
    assert!(from.with_timezone(&Utc) > Utc::now() - CDuration::days(31), "{old}");
}

/// A page of alice's with a team (`collective` or `round_robin`), hourly
/// 09–17 every day; its slug and id.
async fn team_page(e: &Env, team: &str) -> (String, i64) {
    e.page(json!({
        "title": "Interview",
        "rules": { "time_zone": "UTC", "weekly": every_day("09:00", "17:00"), "durations": [60], "step": 60, "min_notice": 0, "horizon_days": 60, "team": team },
    }))
    .await
}

/// Bob's own events that a booking page wrote: (title, status).
fn bobs_copies(e: &Env) -> Vec<(String, String)> {
    let conn = test_open_db(&e.t.data, &e.bob_hash);
    conn.prepare("SELECT title, status FROM calendar_events WHERE source = 'booking' ORDER BY start_time")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Alice invites bob and bob accepts with his default calendar.
async fn bob_hosts(e: &Env, page: i64, slug: &str) {
    let (st, v) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/team"), Some(json!({ "login": BOB }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("invited")), "{v}");
    let (st, v) = e.call(Some(&e.bob), "PUT", &format!("/api/booking-teams/{slug}"), Some(json!({ "calendar_id": 1 }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("accepted")), "{v}");
}

#[tokio::test]
async fn a_collective_page_waits_for_its_hosts_consent_and_books_them_all() {
    let e = env().await;
    let (slug, page) = team_page(&e, "collective").await;
    // Bob is busy 10–11 with something private.
    let (st, _) = e
        .call(Some(&e.bob), "POST", "/api/calendar/events", Some(json!({ "title": "Therapy", "location": "Main St 1", "start_time": at(14, 10).trim_end_matches('Z'), "end_time": at(14, 11).trim_end_matches('Z'), "time_zone": "UTC" })))
        .await;
    assert!(st.is_success());
    assert!(e.slots(Some(&e.carol), &slug, 14).await.contains(&at(14, 10)), "bob is no host yet");

    // Invited: still not a host, and nothing of his is read.
    let (st, v) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/team"), Some(json!({ "login": BOB }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    assert!(e.slots(Some(&e.carol), &slug, 14).await.contains(&at(14, 10)));
    // Nobody else answers for him, sees the team, or learns who has an account here.
    let (st, _) = e.call(Some(&e.carol), "PUT", &format!("/api/booking-teams/{slug}"), Some(json!({ "calendar_id": 1 }))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = e.call(Some(&e.carol), "GET", &format!("/api/calendar/booking-pages/{page}/team"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, v) = e.alice("POST", &format!("/api/calendar/booking-pages/{page}/team"), Some(json!({ "login": "nobody@example.com" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, "BOOKING_HOST_NOT_FOUND"));
    let (_, v) = e.call(Some(&e.bob), "GET", "/api/booking-teams", None).await;
    assert_eq!((v["teams"][0]["page_title"].as_str(), v["teams"][0]["status"].as_str()), (Some("Interview"), Some("invited")), "{v}");
    assert_eq!(v["teams"][0]["owner_login"], ALICE);

    // Accepted with a calendar of his own (not someone else's).
    let (st, _) = e.call(Some(&e.bob), "PUT", &format!("/api/booking-teams/{slug}"), Some(json!({ "calendar_id": 999 }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = e.call(Some(&e.bob), "PUT", &format!("/api/booking-teams/{slug}"), Some(json!({ "calendar_id": 1 }))).await;
    assert_eq!(st, StatusCode::OK);
    let uri = format!("/api/my-bookings/pages/{slug}?from={}&to={}", at(14, 0), at(15, 0));
    let (_, view) = e.call(Some(&e.carol), "GET", &uri, None).await;
    assert_eq!(view["team"], "collective");
    let shown = view.to_string();
    let starts = e.slots(Some(&e.carol), &slug, 14).await;
    assert!(!starts.contains(&at(14, 10)) && starts.contains(&at(14, 11)), "only when everyone is free: {starts:?}");
    assert!(!shown.contains("Therapy") && !shown.contains("Main St"), "busy, never what for");
    let (_, v) = e.alice("GET", &format!("/api/calendar/booking-pages/{page}/team"), None).await;
    assert_eq!((v["members"][0]["login"].as_str(), v["members"][0]["status"].as_str()), (Some(BOB), Some("accepted")), "{v}");
    assert!(v["members"][0].get("calendar_id").is_none(), "the owner does not see which calendar");

    // A booking goes into both calendars; the owner's event names the hosts.
    let (st, v) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(14, 9) }))).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::CREATED, Some("confirmed")), "{v}");
    let id = v["booking"]["id"].as_str().unwrap().to_string();
    assert_eq!(bobs_copies(&e), [(format!("Interview: {CAROL}"), "confirmed".to_string())]);
    let (_, v) = e.alice("GET", &format!("/api/calendar/booking-pages/{page}/bookings"), None).await;
    assert_eq!(v["bookings"][0]["hosts"], json!([ALICE, BOB]), "{v}");
    let description: String = e.t.db().query_row("SELECT description FROM calendar_events WHERE source = 'booking'", [], |r| r.get(0)).unwrap();
    assert!(description.contains(BOB), "{description}");
    assert!(!e.slots(Some(&e.carol), &slug, 14).await.contains(&at(14, 9)));
    // A share link with all details names neither the hosts (alice's
    // calendar) nor the page's owner (bob's copy).
    let range = format!("from={}&to={}", at(14, 0), at(15, 0));
    for (who, other) in [(e.t.auth.clone(), BOB), (e.bob.clone(), ALICE)] {
        let (st, v) = e.call(Some(&who), "POST", "/api/calendar/calendars/1/links", Some(json!({ "level": "full" }))).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        let (_, shown) = e.call(None, "GET", &format!("/api/public/calendar/{}?{range}", v["token"].as_str().unwrap()), None).await;
        let text = shown["events"][0]["description"].as_str().unwrap_or_default().to_string();
        assert!(text.starts_with("Booked by") && !text.contains(other) && !text.contains("Hosts:"), "{shown}");
    }

    // Moved: his copy moves too, and its old time does not block the new one.
    let (st, v) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/{id}/move"), Some(json!({ "start": at(14, 12) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let start: String = test_open_db(&e.t.data, &e.bob_hash).query_row("SELECT start_time FROM calendar_events WHERE source = 'booking'", [], |r| r.get(0)).unwrap();
    assert_eq!(start, at(14, 12).trim_end_matches('Z'));
    // Cancelled: gone from his calendar as well.
    let (st, _) = e.call(Some(&e.carol), "DELETE", &format!("/api/my-bookings/{id}"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(bobs_copies(&e).is_empty());

    // He leaves: his times no longer count, and his calendar is not written to.
    let (st, _) = e.call(Some(&e.bob), "DELETE", &format!("/api/booking-teams/{slug}"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(e.slots(Some(&e.carol), &slug, 14).await.contains(&at(14, 10)));
    let (st, _) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": at(14, 10) }))).await;
    assert_eq!(st, StatusCode::CREATED);
    assert!(bobs_copies(&e).is_empty());
    // A fixed-slots page has no team.
    let (_, slots_page) = e.page(json!({ "mode": "slots", "title": "Sauna", "rules": { "time_zone": "UTC", "weekly": every_day("09:00", "10:00"), "min_notice": 0 } })).await;
    let (st, _) = e.alice("POST", &format!("/api/calendar/booking-pages/{slots_page}/team"), Some(json!({ "login": BOB }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

async fn carol_books(e: &Env, slug: &str, start: String) {
    let (st, v) = e.call(Some(&e.carol), "POST", &format!("/api/my-bookings/pages/{slug}"), Some(json!({ "start": start }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
}

/// The page's bookings as the owner lists them: (start, hosts).
async fn hosts_per_booking(e: &Env, page: i64) -> Vec<(String, Value)> {
    let (_, v) = e.alice("GET", &format!("/api/calendar/booking-pages/{page}/bookings"), None).await;
    v["bookings"].as_array().unwrap().iter().map(|b| (b["start"].as_str().unwrap().to_string(), b["hosts"].clone())).collect()
}

#[tokio::test]
async fn a_round_robin_page_shares_bookings_out_among_the_free_hosts() {
    let e = env().await;
    let (slug, page) = team_page(&e, "round_robin").await;
    bob_hosts(&e, page, &slug).await;
    // Both busy 15–16: not offered. Only bob busy 13–14: offered (alice is free).
    for (who, hh) in [(None, 15), (Some(&e.bob), 15), (Some(&e.bob), 13)] {
        let body = json!({ "title": "Busy", "start_time": at(20, hh).trim_end_matches('Z'), "end_time": at(20, hh + 1).trim_end_matches('Z'), "time_zone": "UTC" });
        let (st, _) = match who {
            Some(a) => e.call(Some(a), "POST", "/api/calendar/events", Some(body)).await,
            None => e.alice("POST", "/api/calendar/events", Some(body)).await,
        };
        assert!(st.is_success());
    }
    let slots = e.slots(Some(&e.carol), &slug, 20).await;
    assert!(slots.contains(&at(20, 13)) && !slots.contains(&at(20, 15)), "{slots:?}");

    // Nobody has bookings: by login, alice. Then bob, who has fewer.
    carol_books(&e, &slug, at(20, 9)).await;
    carol_books(&e, &slug, at(20, 10)).await;
    // At 13 only alice is free.
    carol_books(&e, &slug, at(20, 13)).await;
    assert_eq!(
        hosts_per_booking(&e, page).await,
        [(at(20, 9), json!([ALICE])), (at(20, 10), json!([BOB])), (at(20, 13), json!([ALICE]))]
    );
    assert_eq!(bobs_copies(&e), [(format!("Interview: {CAROL}"), "confirmed".to_string())]);
    // Bob's booking holds him, not alice: 10 is still offered (alice is free then).
    assert!(e.slots(Some(&e.carol), &slug, 20).await.contains(&at(20, 10)));
    carol_books(&e, &slug, at(20, 10)).await;
    assert!(hosts_per_booking(&e, page).await.contains(&(at(20, 10), json!([ALICE]))));
    // Now both are taken at 10.
    assert!(!e.slots(Some(&e.carol), &slug, 20).await.contains(&at(20, 10)));
}

#[path = "booking_form.rs"]
mod form;
#[path = "booking_at_once.rs"]
mod at_once;
#[path = "booking_language.rs"]
mod language;
