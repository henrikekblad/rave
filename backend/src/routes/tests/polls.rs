//! Meeting polls (#328, `crate::polls`) through the router: alice organises,
//! bob and carol are users of this server, and requests without a session
//! are people with the link. A personal link or edit token answers only for
//! its own participant; an invited-only poll lets nobody else in; addresses
//! typed with the link count once confirmed; signed-in users see their own
//! busy times (never anyone else's) and may hold their Yes times; the time
//! picked (by alice, or by the poll once everyone required answered)
//! becomes an event with everyone invited by iTIP, and reopening cancels it
//! and keeps the votes; the sweep reminds, closes and removes.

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

async fn env() -> Env {
    env_with(|_| {}).await
}

fn random_ip() -> std::net::IpAddr {
    let n = rand::random::<u32>();
    std::net::IpAddr::from([10, (n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// `days` days from today at `hh:00` UTC, as RFC 3339.
fn at(days: i64, hh: u32) -> String {
    let d = (Utc::now() + CDuration::days(days)).date_naive();
    format!("{}T{hh:02}:00:00Z", d.format("%Y-%m-%d"))
}

/// Three times on day 10: 09, 10 and 11 UTC, an hour each.
fn times() -> Value {
    let hours: [u32; 3] = [9, 10, 11];
    Value::Array(hours.iter().map(|h| json!({ "start": at(10, *h), "end": at(10, h + 1) })).collect())
}

fn code(v: &Value) -> &str {
    v["error"]["code"].as_str().unwrap_or_default()
}

fn ids(v: &Value) -> Vec<i64> {
    v["options"].as_array().unwrap().iter().map(|o| o["id"].as_i64().unwrap()).collect()
}

fn answers(pairs: &[(i64, &str)]) -> Value {
    json!(pairs.iter().map(|(o, a)| json!({ "option": o, "answer": a })).collect::<Vec<_>>())
}

impl Env {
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

    async fn call(&self, who: Option<&Auth>, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call_from(self.ip, who, method, uri, body).await
    }

    async fn alice(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let a = self.t.auth.clone();
        self.call(Some(&a), method, uri, body).await
    }

    /// A poll of alice's default calendar with three times on day 10
    /// (09, 10, 11 UTC, an hour each); its slug, id and option ids.
    async fn poll(&self, extra: Value) -> (String, i64, Vec<i64>) {
        let mut body = json!({
            "calendar_id": 1,
            "title": "Planning",
            "time_zone": "UTC",
            "options": times(),
        });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (st, v) = self.alice("POST", "/api/calendar/polls", Some(body)).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        let slug = v["slug"].as_str().unwrap().to_string();
        assert_eq!(v["path"], format!("/p/{slug}"));
        (slug, v["id"].as_i64().unwrap(), ids(&v))
    }

    /// Invite `email` to alice's poll `id`; the personal link's reference from the mail.
    async fn invite(&self, id: i64, name: &str, email: &str) -> String {
        let (st, v) = self.alice("POST", &format!("/api/calendar/polls/{id}/participants"), Some(json!({ "name": name, "email": email }))).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        let (_, subject, text) = self.outbox().into_iter().rev().find(|(to, _, _)| to.contains(email)).unwrap();
        assert!(subject.starts_with("Meeting poll"), "{subject}");
        reference(&text, "k")
    }

    fn outbox(&self) -> Vec<(String, String, String)> {
        let conn = self.t.db();
        conn.prepare("SELECT to_addrs, subject, text_body FROM outbox ORDER BY created_at, rowid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn itip(&self) -> Vec<(String, i64)> {
        let conn = self.t.db();
        conn.prepare("SELECT method, recipients FROM itip_log WHERE direction = 'out' ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// Events in a database: (title, status, attendees, source).
    fn events_in(conn: &rusqlite::Connection) -> Vec<(String, String, String, String)> {
        conn.prepare("SELECT title, status, attendees, source FROM calendar_events ORDER BY created_at, rowid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn bob_events(&self) -> Vec<(String, String, String, String)> {
        Self::events_in(&test_open_db(&self.t.data, &self.bob_hash))
    }
}

/// The `#<kind>=` reference in a mail's text.
fn reference(text: &str, kind: &str) -> String {
    let at = text.find(&format!("#{kind}=")).unwrap_or_else(|| panic!("no #{kind}= link in {text}"));
    text[at + 3..].split_whitespace().next().unwrap().to_string()
}

#[tokio::test]
async fn someone_with_the_link_answers_and_changes_their_answers() {
    let e = env().await;
    let (slug, id, opts) = e.poll(json!({ "description": "Quarterly planning" })).await;
    let (st, v) = e.call(None, "GET", &format!("/api/public/poll/{slug}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["title"].as_str(), v["may_vote"].as_bool(), v["me"].is_null()), (Some("Planning"), Some(true), true), "{v}");
    assert_eq!(ids(&v), opts);

    // Dana answers and gets her reference back.
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": "Dana", "answers": answers(&[(opts[0], "yes"), (opts[1], "maybe")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let dana = v["ref"].as_str().unwrap().to_string();
    assert_eq!(v["poll"]["me"]["name"], "Dana");
    assert_eq!(v["poll"]["options"][0]["yes"], 1);
    // With it she changes them (no second participant).
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": dana, "answers": answers(&[(opts[0], "no"), (opts[2], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["ref"].is_null(), "no new reference: {v}");
    assert_eq!((v["poll"]["options"][0]["no"].as_u64(), v["poll"]["options"][2]["yes"].as_u64(), v["poll"]["answered"].as_u64()), (Some(1), Some(1), Some(1)), "{v}");

    // Eve, from another address, sees Dana's name and answers, never an address.
    let (st, v) = e.call_from(random_ip(), None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": "Eve", "email": "eve@example.org", "answers": answers(&[(opts[2], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let names: Vec<&str> = v["poll"]["participants"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Dana", "Eve"]);
    assert!(!v["poll"]["participants"].to_string().contains("@"), "{v}");
    // An answer to an option of no poll of this one is refused.
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": dana, "answers": answers(&[(999_999, "yes")]) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::BAD_REQUEST, "POLL_INVALID"));

    // Hidden answers: only counts and one's own.
    let (st, _) = e.alice("PUT", &format!("/api/calendar/polls/{id}"), Some(json!({ "calendar_id": 1, "title": "Planning", "time_zone": "UTC", "show_votes": false, "options": times() }))).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/me"), Some(json!({ "ref": dana }))).await;
    assert_eq!(v["participants"].as_array().map(Vec::len), Some(0), "{v}");
    assert_eq!(v["options"][2]["yes"], 2, "the times and answers were kept");
    assert_eq!(v["me"]["answers"][opts[2].to_string()], "yes");

    // Alice sees everyone, with addresses and whether they are confirmed.
    let (_, v) = e.alice("GET", &format!("/api/calendar/polls/{id}"), None).await;
    let eve = v["participants"].as_array().unwrap().iter().find(|p| p["name"] == "Eve").unwrap().clone();
    assert_eq!((eve["email"].is_null(), eve["email_pending"].as_bool()), (true, Some(true)), "{eve}");
    let (_, v) = e.alice("GET", "/api/calendar/polls", None).await;
    assert_eq!((v["polls"][0]["participants"].as_u64(), v["polls"][0]["answered"].as_u64()), (Some(2), Some(2)), "{v}");

    // Deleted: the link answers as one that never was.
    let (st, _) = e.alice("DELETE", &format!("/api/calendar/polls/{id}"), None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = e.call(None, "GET", &format!("/api/public/poll/{slug}"), None).await;
    assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, "POLL_NOT_FOUND"));
}

#[tokio::test]
async fn the_list_marks_a_poll_waiting_for_its_time_and_shows_the_time_picked() {
    let e = env().await;
    let (_, id, opts) = e.poll(json!({})).await;
    let listed = |v: &Value| v["polls"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
    let (_, v) = e.alice("GET", "/api/calendar/polls", None).await;
    assert_eq!((listed(&v)["waiting"].as_bool(), listed(&v)["picked"].is_null()), (Some(false), true), "voting: {v}");

    // Voting ended without a time, and the times are ahead: alice has one to pick.
    let (st, _) = e.alice("POST", &format!("/api/calendar/polls/{id}/close"), None).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = e.alice("GET", "/api/calendar/polls", None).await;
    assert_eq!(listed(&v)["waiting"], true, "{v}");

    let (st, _) = e.alice("POST", &format!("/api/calendar/polls/{id}/pick"), Some(json!({ "option": opts[1] }))).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = e.alice("GET", "/api/calendar/polls", None).await;
    let p = listed(&v);
    assert_eq!((p["waiting"].as_bool(), p["picked"]["start"].as_str()), (Some(false), Some(at(10, 10).as_str())), "{v}");
}

#[tokio::test]
async fn a_personal_link_answers_only_for_its_own_participant() {
    let e = env().await;
    let (slug, id, opts) = e.poll(json!({ "audience": "invited", "deadline": at(5, 12) })).await;
    let dana = e.invite(id, "Dana", "dana@example.org").await;
    let eve = e.invite(id, "Eve", "eve@example.org").await;
    let (_, _, text) = e.outbox().into_iter().find(|(to, _, _)| to.contains("dana@example.org")).unwrap();
    assert!(text.contains("https://rave.example.com/p/") && text.contains("personal"), "{text}");

    // Nobody else gets in: no view, no answer without a personal link.
    let (st, v) = e.call(None, "GET", &format!("/api/public/poll/{slug}"), None).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "POLL_NOT_INVITED"));
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": "Mallory", "answers": answers(&[(opts[0], "yes")]) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "POLL_NOT_INVITED"));
    let (st, v) = e.call(Some(&e.carol), "GET", &format!("/api/my-polls/{slug}"), None).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "POLL_NOT_INVITED"), "a user not invited neither");

    // Dana's link is Dana.
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/me"), Some(json!({ "ref": dana }))).await;
    assert_eq!((st, v["me"]["name"].as_str(), v["me"]["invited"].as_bool()), (StatusCode::OK, Some("Dana"), Some(true)), "{v}");
    // Her id with Eve's token (or any other) is nobody.
    let (dana_id, _) = dana.split_once('.').unwrap();
    let (_, eve_token) = eve.split_once('.').unwrap();
    for forged in [format!("{dana_id}.{eve_token}"), format!("{dana_id}.{}", "A".repeat(43))] {
        let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": forged, "answers": answers(&[(opts[0], "no")]) }))).await;
        assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, "POLL_BAD_TOKEN"), "{forged}");
    }
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": eve, "answers": answers(&[(opts[1], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = e.alice("GET", &format!("/api/calendar/polls/{id}"), None).await;
    let answered: Vec<(&str, bool)> = v["participants"].as_array().unwrap().iter().map(|p| (p["name"].as_str().unwrap(), p["answered_at"].is_i64())).collect();
    assert_eq!(answered, [("Dana", false), ("Eve", true)]);

    // A participant comments; someone without a link cannot; too long is refused.
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/comments"), Some(json!({ "ref": eve, "body": "<b>Tuesday</b> suits me" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["comments"][0]["name"].as_str(), v["comments"][0]["body"].as_str()), (Some("Eve"), Some("<b>Tuesday</b> suits me")), "kept as text");
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/comments"), Some(json!({ "body": "spam" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "POLL_NOT_INVITED"));
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/comments"), Some(json!({ "ref": eve, "body": "x".repeat(1001) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::BAD_REQUEST, "POLL_INVALID"));

    // Sent again: a new link, the old one stops.
    let pid: i64 = dana_id.parse().unwrap();
    let (st, _) = e.alice("POST", &format!("/api/calendar/polls/{id}/participants/{pid}/resend"), None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/me"), Some(json!({ "ref": dana }))).await;
    assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, "POLL_BAD_TOKEN"));
    let (_, _, text) = e.outbox().into_iter().rev().find(|(to, _, _)| to.contains("dana@example.org")).unwrap();
    let (st, _) = e.call(None, "POST", &format!("/api/public/poll/{slug}/me"), Some(json!({ "ref": reference(&text, "k") }))).await;
    assert_eq!(st, StatusCode::OK);
    // Another user's poll id is not alice's to change.
    let (st, _) = e.call(Some(&e.bob), "POST", &format!("/api/calendar/polls/{id}/participants"), Some(json!({ "email": "x@example.org" }))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn signed_in_users_see_their_own_busy_times_hold_yes_and_get_the_invitation() {
    let e = env().await;
    let (slug, id, opts) = e.poll(json!({})).await;
    // Bob is busy at the first time; alice has a private event at the second.
    let (st, _) = e.call(Some(&e.bob), "POST", "/api/calendar/events", Some(json!({ "title": "Dentist", "start_time": at(10, 9).trim_end_matches('Z'), "end_time": at(10, 10).trim_end_matches('Z'), "time_zone": "UTC" }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, _) = e.alice("POST", "/api/calendar/events", Some(json!({ "title": "Secret", "start_time": at(10, 10).trim_end_matches('Z'), "end_time": at(10, 11).trim_end_matches('Z'), "time_zone": "UTC" }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, v) = e.call(Some(&e.bob), "GET", &format!("/api/my-polls/{slug}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["busy"], json!([opts[0]]), "bob's own busy time only: {v}");
    assert!(!v.to_string().contains("Secret") && !v.to_string().contains("Dentist"), "{v}");

    // Bob answers as himself and holds his Yes times.
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-polls/{slug}/vote"), Some(json!({ "answers": answers(&[(opts[0], "no"), (opts[1], "yes"), (opts[2], "yes")]), "hold": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["poll"]["me"]["user"].as_bool(), v["poll"]["me"]["hold"].as_bool()), (Some(true), Some(true)), "{v}");
    let holds: Vec<_> = e.bob_events().into_iter().filter(|e| e.3 == "poll").collect();
    assert_eq!(holds.len(), 2, "{holds:?}");
    assert!(holds.iter().all(|h| h.1 == "tentative" && h.0 == "Planning"));
    // His holds do not count as busy against the poll itself.
    let (_, v) = e.call(Some(&e.bob), "GET", &format!("/api/my-polls/{slug}"), None).await;
    assert_eq!(v["busy"], json!([opts[0]]));

    // Alice picks the third time: the event with bob invited; bob's holds go.
    let (st, v) = e.alice("POST", &format!("/api/calendar/polls/{id}/pick"), Some(json!({ "option": opts[2] }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["status"].as_str(), v["chosen_option"].as_i64()), (Some("decided"), Some(opts[2])), "{v}");
    let mine = Env::events_in(&e.t.db());
    let ev = mine.iter().find(|x| x.3 == "poll").unwrap();
    assert!(ev.2.contains(BOB) && ev.1 == "confirmed", "{ev:?}");
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1)]);
    assert!(e.bob_events().iter().all(|x| x.3 != "poll"), "holds gone");
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-polls/{slug}/vote"), Some(json!({ "answers": answers(&[(opts[0], "yes")]) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::CONFLICT, "POLL_CLOSED"));

    // Reopened: the event is cancelled, the votes stay, the holds come back.
    let (st, v) = e.alice("POST", &format!("/api/calendar/polls/{id}/reopen"), None).await;
    assert_eq!((st, v["status"].as_str()), (StatusCode::OK, Some("open")), "{v}");
    assert!(Env::events_in(&e.t.db()).iter().all(|x| x.3 != "poll"));
    assert_eq!(e.itip().last().unwrap().0, "CANCEL");
    assert_eq!(v["options"][2]["yes"], 1);
    assert_eq!(e.bob_events().iter().filter(|x| x.3 == "poll").count(), 2);
}

#[tokio::test]
async fn a_deleted_organisers_polls_leave_no_holds_in_voters_calendars() {
    let e = env().await;
    let (slug, _, opts) = e.poll(json!({})).await;
    let (st, v) = e.call(Some(&e.bob), "POST", &format!("/api/my-polls/{slug}/vote"), Some(json!({ "answers": answers(&[(opts[1], "yes")]), "hold": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(e.bob_events().iter().filter(|x| x.3 == "poll").count(), 1);
    let ctx = crate::users::shutdown::UserServices::from_app(&e.t.services);
    crate::users::shutdown::delete_user_data(&ctx, &e.t.hash).await.unwrap();
    assert!(e.bob_events().iter().all(|x| x.3 != "poll"), "the hold went with her poll");
    let (st, _) = e.call(Some(&e.bob), "GET", &format!("/api/my-polls/{slug}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_poll_picks_its_time_once_everyone_required_answered() {
    let e = env().await;
    let (slug, id, opts) = e.poll(json!({ "audience": "invited", "auto_pick": true })).await;
    let dana = e.invite(id, "Dana", "dana@example.org").await;
    let eve = e.invite(id, "Eve", "eve@example.org").await;
    let (st, _) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": dana, "answers": answers(&[(opts[0], "yes"), (opts[1], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = e.alice("GET", &format!("/api/calendar/polls/{id}"), None).await;
    assert_eq!(v["status"], "open", "Eve has not answered");
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": eve, "answers": answers(&[(opts[0], "maybe"), (opts[1], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["poll"]["status"].as_str(), v["poll"]["chosen"].as_i64()), (Some("decided"), Some(opts[1])), "If need be is not Yes: {v}");
    assert_eq!(e.itip(), [("REQUEST".to_string(), 2)], "both invited at once");
    assert!(e.outbox().iter().any(|(to, s, _)| to.contains(ALICE) && s.starts_with("Time picked")), "alice hears it");
}

#[tokio::test]
async fn addresses_typed_with_the_link_count_once_confirmed() {
    let e = env().await;
    let (slug, id, opts) = e.poll(json!({})).await;
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": "Mallory Forged", "email": "victim@example.org", "answers": answers(&[(opts[0], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["poll"]["me"]["email_pending"], true);
    let (to, subject, text) = e.outbox().last().unwrap().clone();
    assert!(to.contains("victim@example.org") && subject.starts_with("Confirm your address"), "{subject}");
    assert!(!text.contains("Mallory"), "none of the voter's words: {text}");
    let c_ref = reference(&text, "c");
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/verify"), Some(json!({ "ref": format!("{}.{}", c_ref.split('.').next().unwrap(), "B".repeat(43)) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, "POLL_BAD_TOKEN"));

    // Picked before the address is confirmed: not invited there.
    let (st, v) = e.alice("POST", &format!("/api/calendar/polls/{id}/pick"), Some(json!({ "option": opts[0] }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(e.itip().is_empty(), "nobody to invite");
    let (st, _) = e.alice("POST", &format!("/api/calendar/polls/{id}/reopen"), None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = e.call(None, "POST", &format!("/api/public/poll/{slug}/verify"), Some(json!({ "ref": c_ref }))).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = e.alice("POST", &format!("/api/calendar/polls/{id}/pick"), Some(json!({ "option": opts[0] }))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1)]);
    let ev = Env::events_in(&e.t.db()).into_iter().find(|x| x.3 == "poll").unwrap();
    assert!(ev.2.contains("victim@example.org"), "{ev:?}");
}

#[tokio::test]
async fn a_voter_changing_their_address_back_and_forth_gets_no_more_mails_than_the_caps() {
    let e = env().await;
    let (slug, _, opts) = e.poll(json!({})).await;
    let uri = format!("/api/public/poll/{slug}/vote");
    let vote = |reference: Option<String>, email: &str| {
        let mut body = json!({ "name": "Dana", "email": email, "answers": answers(&[(opts[0], "yes")]) });
        if let Some(r) = reference {
            body["ref"] = json!(r);
        }
        e.call(None, "POST", &uri, Some(body))
    };
    let (st, v) = vote(None, "a@example.org").await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let dana = v["ref"].as_str().unwrap().to_string();
    // Each change mails the new address, though only one waits at a time.
    for email in ["b@example.org", "a@example.org", "b@example.org"] {
        let (st, v) = vote(Some(dana.clone()), email).await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    let confirmations = || e.outbox().iter().filter(|(_, s, _)| s.starts_with("Confirm your address")).count();
    assert_eq!(confirmations(), 4);
    // Two mails to a mailbox a day: a third is refused (within the client's 10 an hour).
    let (st, v) = vote(Some(dana.clone()), "a@example.org").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "POLL_BUSY"), "{v}");
    let (st, v) = vote(Some(dana.clone()), "a+x@example.org").await;
    assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "POLL_BUSY"), "the same mailbox: {v}");
    assert_eq!(confirmations(), 4);
}

#[tokio::test]
async fn new_participants_with_the_link_are_limited_per_client() {
    let e = env().await;
    let (slug, _, opts) = e.poll(json!({})).await;
    let ip = random_ip();
    for i in 0..6 {
        let (st, v) = e.call_from(ip, None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": format!("Voter {i}"), "answers": answers(&[(opts[0], "yes")]) }))).await;
        if i < 5 {
            assert_eq!(st, StatusCode::OK, "{v}");
        } else {
            assert_eq!((st, code(&v)), (StatusCode::TOO_MANY_REQUESTS, "POLL_BUSY"), "{v}");
        }
    }
    let (st, _) = e.call_from(random_ip(), None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": "Someone else", "answers": answers(&[(opts[0], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "another client is not held up");
    // A name is needed; a bad address is refused.
    let (st, v) = e.call_from(random_ip(), None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": " ", "answers": [] }))).await;
    assert_eq!((st, code(&v)), (StatusCode::BAD_REQUEST, "POLL_INVALID"));
    let (st, v) = e.call_from(random_ip(), None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": "X", "email": "not an address", "answers": [] }))).await;
    assert_eq!((st, code(&v)), (StatusCode::BAD_REQUEST, "POLL_INVALID"));
}

#[tokio::test]
async fn without_public_pages_only_users_of_this_server_take_part() {
    let e = env_with(|c| c.calendar_public_pages = false).await;
    let (slug, id, opts) = e.poll(json!({})).await;
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": "Dana", "answers": answers(&[(opts[0], "yes")]) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "POLL_PUBLIC_OFF"));
    let (st, v) = e.alice("POST", &format!("/api/calendar/polls/{id}/participants"), Some(json!({ "email": "dana@example.org" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::FORBIDDEN, "POLL_PUBLIC_OFF"));
    // A user of this server can still be invited, and answers signed in.
    let (st, v) = e.alice("POST", &format!("/api/calendar/polls/{id}/participants"), Some(json!({ "email": CAROL }))).await;
    assert_eq!((st, v["user_login"].as_str()), (StatusCode::CREATED, Some(CAROL)), "{v}");
    let (st, v) = e.call(Some(&e.carol), "POST", &format!("/api/my-polls/{slug}/vote"), Some(json!({ "answers": answers(&[(opts[0], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["poll"]["me"]["invited"], true, "the invited row, not a new one");
}

#[tokio::test]
async fn the_sweep_reminds_closes_and_removes_old_polls() {
    let e = env().await;
    let (slug, id, opts) = e.poll(json!({ "audience": "invited", "deadline": at(7, 12) })).await;
    let dana = e.invite(id, "Dana", "dana@example.org").await;
    let _eve = e.invite(id, "Eve", "eve@example.org").await;
    let (st, _) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": dana, "answers": answers(&[(opts[0], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK);
    let services = e.t.services.base();
    let due_now = |slug: String| {
        let db = e.t.services.server_db.clone();
        async move {
            crate::db::server::with_server_db(&db, move |c| c.execute("UPDATE poll_links SET due_at = 0 WHERE slug = ?1", [slug]).map_err(crate::db::DbError::from)).await.unwrap();
        }
    };
    let now = Utc::now().timestamp();

    // A day before the deadline: Eve (who has not answered) is reminded, once.
    e.t.db().execute("UPDATE polls SET deadline = ?1, created_at = ?2 WHERE id = ?3", rusqlite::params![now + 3600, now - 5 * 86_400, id]).unwrap();
    due_now(slug.clone()).await;
    rave_calendar_app::polls::sweep::run_once(&services).await;
    let reminders: Vec<String> = e.outbox().into_iter().filter(|(_, s, _)| s.starts_with("Reminder")).map(|(to, _, _)| to).collect();
    assert_eq!(reminders.len(), 1, "{reminders:?}");
    assert!(reminders[0].contains("eve@example.org"));
    due_now(slug.clone()).await;
    rave_calendar_app::polls::sweep::run_once(&services).await;
    assert_eq!(e.outbox().iter().filter(|(_, s, _)| s.starts_with("Reminder")).count(), 1, "once");

    // At the deadline it closes, and alice is told to pick.
    e.t.db().execute("UPDATE polls SET deadline = ?1 WHERE id = ?2", rusqlite::params![now - 60, id]).unwrap();
    due_now(slug.clone()).await;
    rave_calendar_app::polls::sweep::run_once(&services).await;
    let (_, v) = e.alice("GET", &format!("/api/calendar/polls/{id}"), None).await;
    assert_eq!(v["status"], "closed", "{v}");
    assert!(e.outbox().iter().any(|(to, s, _)| to.contains(ALICE) && s.starts_with("Meeting poll closed")));
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": dana, "answers": answers(&[(opts[1], "yes")]) }))).await;
    assert_eq!((st, code(&v)), (StatusCode::CONFLICT, "POLL_CLOSED"));

    // 90 days after its last time it goes, with its address.
    e.t.db().execute("UPDATE poll_options SET start_at = ?1, end_at = ?1 + 3600 WHERE poll_id = ?2", rusqlite::params![now - 100 * 86_400, id]).unwrap();
    e.t.db().execute("UPDATE polls SET created_at = ?1 WHERE id = ?2", rusqlite::params![now - 120 * 86_400, id]).unwrap();
    due_now(slug.clone()).await;
    rave_calendar_app::polls::sweep::run_once(&services).await;
    let (st, _) = e.alice("GET", &format!("/api/calendar/polls/{id}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let s = slug.clone();
    let left = crate::db::server::with_server_db(&e.t.services.server_db, move |c| rave_calendar_app::polls::store::owner_of(c, &s)).await.unwrap();
    assert!(left.is_none());
}

#[tokio::test]
async fn each_participant_reads_the_language_they_answered_in() {
    let e = env().await;
    let (slug, id, opts) = e.poll(json!({})).await;
    // Invited, never opened the page: alice's language (English).
    let finn = e.invite(id, "Finn", "finn@example.net").await;
    // Dana answers on the page in German and gives her address.
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "name": "Dana", "email": "dana@example.org", "language": "de", "answers": answers(&[(opts[0], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (to, subject, text) = e.outbox().last().unwrap().clone();
    assert!(to.contains("dana@example.org"), "{to}");
    assert_eq!(subject, "Bitte bestätige deine Adresse: Planning");
    assert!(text.starts_with("Hallo,\r\n\r\nDiese Adresse wurde in der Terminumfrage „Planning“ angegeben") && text.contains("Wenn du das nicht warst"), "{text}");
    let (st, _) = e.call(None, "POST", &format!("/api/public/poll/{slug}/verify"), Some(json!({ "ref": reference(&text, "c") }))).await;
    assert_eq!(st, StatusCode::OK);

    // The picked time: one invitation per language.
    let (st, _) = e.alice("POST", &format!("/api/calendar/polls/{id}/pick"), Some(json!({ "option": opts[0] }))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(e.itip(), [("REQUEST".to_string(), 1), ("REQUEST".to_string(), 1)]);
    let mails = e.outbox();
    let to_dana = mails.iter().find(|m| m.0.contains("dana@example.org") && m.1.starts_with("Termin gewählt")).unwrap();
    assert!(!to_dana.0.contains("finn") && to_dana.2.contains("Der Termin für „Planning“ steht fest: "), "{to_dana:?}");
    let to_finn = mails.iter().find(|m| m.0.contains("finn@example.net") && m.1 == "Meeting time picked: Planning").unwrap();
    assert!(to_finn.2.contains("The time for \"Planning\" is picked: "), "{to_finn:?}");

    // Reopened: the cancellations too.
    let (st, _) = e.alice("POST", &format!("/api/calendar/polls/{id}/reopen"), None).await;
    assert_eq!(st, StatusCode::OK);
    let mails = e.outbox();
    assert!(mails.iter().any(|m| m.0.contains("dana@example.org") && m.1 == "Termin abgesagt: Planning"), "{mails:?}");
    assert!(mails.iter().any(|m| m.0.contains("finn@example.net") && m.1 == "Meeting time cancelled: Planning"), "{mails:?}");

    // Finn answers through his link in French: his link sent again is in French.
    let (st, v) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": finn, "language": "fr", "answers": answers(&[(opts[1], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = e.alice("GET", &format!("/api/calendar/polls/{id}"), None).await;
    let pid = v["participants"].as_array().unwrap().iter().find(|p| p["name"] == "Finn").unwrap()["id"].as_i64().unwrap();
    let (st, _) = e.alice("POST", &format!("/api/calendar/polls/{id}/participants/{pid}/resend"), None).await;
    assert_eq!(st, StatusCode::OK);
    let (to, subject, text) = e.outbox().last().unwrap().clone();
    assert!(to.contains("finn@example.net") && subject == "Sondage de date : Planning", "{to} {subject}");
    assert!(text.starts_with("Bonjour Finn,\r\n") && text.contains("Le lien est personnel"), "{text}");
    // A language Rave lacks changes nothing (the link sent again answers now).
    let finn = reference(&text, "k");
    let (st, _) = e.call(None, "POST", &format!("/api/public/poll/{slug}/vote"), Some(json!({ "ref": finn, "language": "tlh", "answers": answers(&[(opts[1], "yes")]) }))).await;
    assert_eq!(st, StatusCode::OK);
    let kept: Option<String> = e.t.db().query_row("SELECT language FROM poll_participants WHERE id = ?1", [pid], |r| r.get(0)).unwrap();
    assert_eq!(kept.as_deref(), Some("fr"));
}
