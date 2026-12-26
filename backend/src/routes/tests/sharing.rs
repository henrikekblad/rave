//! Sharing across kinds (`routes::sharing`) through the router with
//! three users: alice shares a calendar and a file with bob; carol is a user
//! of the server who shares nothing with either.
//!
//! The people suggestions list only who the user already shares with:
//! carol never appears for alice, whatever is typed, so the route is no way
//! to list the server's users.

use super::*;
use serde_json::{Value, json};

const ALICE: &str = "alice@example.com";
const BOB: &str = "bob@example.com";
const CAROL: &str = "carol@example.com";

type Auth = (String, String, String);

struct Env {
    _t: TestEnv,
    app: Router,
    services: AppServices,
    alice: (Auth, String),
    bob: (Auth, String),
    carol: (Auth, String),
}

async fn env() -> Env {
    let t = TestEnv::builder(ALICE).config(|c| c.files_enabled = true).build();
    let alice = (t.auth.clone(), t.hash.clone());
    let bob = t.add_user(BOB);
    let carol = t.add_user(CAROL);
    let services = t.services.clone();
    let logins = [(ALICE, alice.1.clone()), (BOB, bob.1.clone()), (CAROL, carol.1.clone())];
    crate::db::server::with_server_db(&services.server_db, move |c| {
        for (login, hash) in &logins {
            crate::db::server::record_login(c, login, hash, 1)?;
        }
        Ok::<_, crate::db::DbError>(())
    })
    .await
    .unwrap();
    let app = create_router(services.clone());
    Env { _t: t, app, services, alice, bob, carol }
}

impl Env {
    async fn call(&self, who: &(Auth, String), method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("x-requested-with", "XMLHttpRequest")
            .header("content-type", "application/json");
        for (name, value) in auth_headers(&who.0.0, &who.0.1, &who.0.2) {
            req = req.header(name, value);
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Alice's calendar `name`; its id.
    async fn calendar(&self, name: &str) -> i64 {
        let (status, v) = self.call(&self.alice, "POST", "/api/calendar/calendars", Some(json!({ "name": name, "color": "green" }))).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        v["id"].as_i64().unwrap()
    }

    /// Alice shares calendar `cal` with `login`; the share id.
    async fn share_calendar(&self, cal: i64, login: &str, role: &str) -> String {
        let (status, v) = self.call(&self.alice, "POST", &format!("/api/calendar/calendars/{cal}/members"), Some(json!({ "login": login, "role": role }))).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        v["share"].as_str().unwrap().to_string()
    }

    /// Alice makes a folder in Files; its id.
    async fn folder(&self, name: &str) -> i64 {
        let (status, v) = self.call(&self.alice, "POST", "/api/files/folders", Some(json!({ "name": name }))).await;
        assert!(status.is_success(), "{status} {v}");
        v["id"].as_i64().or_else(|| v["folder"]["id"].as_i64()).unwrap()
    }

    async fn people(&self, who: &(Auth, String), q: &str) -> Vec<String> {
        let (status, v) = self.call(who, "GET", &format!("/api/sharing/people?q={q}"), None).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["people"].as_array().unwrap().iter().map(|p| p["login"].as_str().unwrap().to_string()).collect()
    }
}

#[tokio::test]
async fn people_are_only_those_the_user_already_shares_with() {
    let e = env().await;
    // Nobody to suggest before anything is shared, even though bob and carol are users here.
    assert!(e.people(&e.alice, "").await.is_empty());
    assert!(e.people(&e.alice, "car").await.is_empty());

    let cal = e.calendar("Family").await;
    e.share_calendar(cal, BOB, "read").await;
    assert_eq!(e.people(&e.alice, "").await, [BOB]);
    // The member sees the owner; carol still sees nobody.
    assert_eq!(e.people(&e.bob, "").await, [ALICE]);
    assert!(e.people(&e.carol, "").await.is_empty());
    // Typing carol's login in full does not find her either.
    assert!(e.people(&e.alice, "carol%40example.com").await.is_empty());
    assert_eq!(e.people(&e.alice, "BO").await, [BOB]);

    // Where they share: the calendar, then a file too.
    let folder = e.folder("Plans").await;
    let (status, v) = e.call(&e.alice, "POST", &format!("/api/files/{folder}/shares"), Some(json!({ "login": BOB }))).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let (_, v) = e.call(&e.alice, "GET", "/api/sharing/people", None).await;
    assert_eq!(v["people"], json!([{ "login": BOB, "seen_in": ["calendar", "files"] }]));
}

/// Only administrators see who is in a shared mailbox: its members are not
/// suggested to each other.
#[tokio::test]
async fn shared_mailbox_members_are_not_suggested_to_each_other() {
    let e = env().await;
    crate::db::server::with_server_db(&e.services.server_db, |c| {
        c.execute_batch(
            "INSERT INTO shared_mailboxes (id, login, user_hash, name, password_enc, created_at, created_by)
                 VALUES (1, 'info@example.com', 'hinfo', 'Info', x'00', 1, 'admin@example.com');
             INSERT INTO shared_members (mailbox_id, login, role, state, added_at, added_by) VALUES
                 (1, 'alice@example.com', 'read', 'active', 1, 'admin@example.com'),
                 (1, 'carol@example.com', 'send', 'active', 1, 'admin@example.com');",
        )
        .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    assert!(e.people(&e.alice, "").await.is_empty());
    assert!(e.people(&e.carol, "c").await.is_empty());
    assert!(e.people(&e.bob, "").await.is_empty());
}

impl Env {
    async fn overview(&self, who: &(Auth, String)) -> Value {
        let (status, v) = self.call(who, "GET", "/api/sharing", None).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }
}

/// (kind, name, level) of a side of the overview.
fn rows(v: &Value, side: &str) -> Vec<(String, String, String)> {
    v[side]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["kind"].as_str().unwrap().to_string(), i["name"].as_str().unwrap().to_string(), i["level"].as_str().unwrap_or("").to_string()))
        .collect()
}

#[tokio::test]
async fn the_overview_lists_what_is_shared_with_the_user_and_by_them() {
    let e = env().await;
    let cal = e.calendar("Family").await;
    let share = e.share_calendar(cal, BOB, "write").await;
    let folder = e.folder("Plans").await;
    let (status, v) = e.call(&e.alice, "POST", &format!("/api/files/{folder}/shares"), Some(json!({ "login": BOB }))).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let file_share = v["id"].as_str().unwrap().to_string();

    let alice = e.overview(&e.alice).await;
    assert!(rows(&alice, "with_me").is_empty());
    assert_eq!(rows(&alice, "by_me"), [("calendar".into(), "Family".into(), String::new()), ("files".into(), "Plans".into(), String::new())]);
    let by_me = alice["by_me"].as_array().unwrap();
    assert_eq!(by_me[0]["id"], json!(cal.to_string()));
    assert_eq!(by_me[0]["people"], json!([{ "id": share, "who": BOB, "level": "edit", "raw_level": "write" }]));
    assert_eq!(by_me[1]["people"][0]["who"], BOB);
    assert_eq!(by_me[1]["place"], "folder");
    assert_eq!((alice["files_sharing"].as_bool(), alice["custom_server"].as_bool()), (Some(true), Some(false)));

    let bob = e.overview(&e.bob).await;
    assert_eq!(rows(&bob, "with_me"), [("calendar".into(), "Family".into(), "edit".into()), ("files".into(), "Plans".into(), "view".into())]);
    assert!(bob["with_me"].as_array().unwrap().iter().all(|i| i["available"] == true && i["owner"].as_str().is_some()));
    assert_eq!(bob["with_me"][0]["id"], json!(share));
    assert!(rows(&bob, "by_me").is_empty());
    let carol = e.overview(&e.carol).await;
    assert!(rows(&carol, "with_me").is_empty() && rows(&carol, "by_me").is_empty());

    // Leaving and taking off the list (each kind's own routes) show at once.
    let (status, _) = e.call(&e.bob, "DELETE", &format!("/api/calendar/shared/{share}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = e.call(&e.bob, "DELETE", &format!("/api/files/shares/{file_share}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(rows(&e.overview(&e.bob).await, "with_me").is_empty());
    assert!(rows(&e.overview(&e.alice).await, "by_me").is_empty());
}

#[tokio::test]
async fn a_disabled_owners_calendar_shows_as_unavailable() {
    let e = env().await;
    let cal = e.calendar("Family").await;
    e.share_calendar(cal, BOB, "read").await;
    let alice = e.alice.1.clone();
    crate::db::server::with_server_db(&e.services.server_db, move |c| {
        c.execute("UPDATE users SET disabled_at = 5 WHERE user_hash = ?1", [alice]).map(|_| ()).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let bob = e.overview(&e.bob).await;
    assert_eq!(bob["with_me"][0]["available"], false);
}

#[tokio::test]
async fn stopping_sharing_a_calendar_removes_every_member_and_logs_each() {
    let e = env().await;
    let cal = e.calendar("Family").await;
    e.share_calendar(cal, BOB, "read").await;
    e.share_calendar(cal, CAROL, "freebusy").await;
    // Only the owner, only their calendar.
    let (status, _) = e.call(&e.bob, "DELETE", &format!("/api/calendar/calendars/{cal}/members"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, v) = e.call(&e.alice, "DELETE", &format!("/api/calendar/calendars/{cal}/members"), None).await;
    assert_eq!((status, v["removed"].as_i64()), (StatusCode::OK, Some(2)));
    assert!(rows(&e.overview(&e.alice).await, "by_me").is_empty());
    assert!(rows(&e.overview(&e.bob).await, "with_me").is_empty());
    assert!(rows(&e.overview(&e.carol).await, "with_me").is_empty());
    let (_, v) = e.call(&e.alice, "GET", &format!("/api/calendar/calendars/{cal}/log"), None).await;
    let removed: Vec<&str> = v["log"].as_array().unwrap().iter().filter(|l| l["event"] == "removed").map(|l| l["detail"].as_str().unwrap()).collect();
    assert_eq!(removed.len(), 2, "{v}");
    // Again: nothing left to remove.
    let (status, v) = e.call(&e.alice, "DELETE", &format!("/api/calendar/calendars/{cal}/members"), None).await;
    assert_eq!((status, v["removed"].as_i64()), (StatusCode::OK, Some(0)));
}

#[tokio::test]
async fn the_overview_shows_shared_mailboxes_with_their_folder() {
    let e = env().await;
    crate::db::server::with_server_db(&e.services.server_db, |c| {
        c.execute_batch(
            "INSERT INTO shared_mailboxes (id, login, user_hash, name, password_enc, created_at, created_by)
                 VALUES (4, 'info@example.com', 'hinfo', 'Info', x'00', 1, 'admin@example.com');
             INSERT INTO shared_members (mailbox_id, login, role, state, added_at, added_by) VALUES
                 (4, 'bob@example.com', 'send', 'active', 1, 'admin@example.com');",
        )
        .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let bob = e.overview(&e.bob).await;
    assert_eq!(rows(&bob, "with_me"), [("mailbox".into(), "Info".into(), "edit".into())]);
    assert_eq!((bob["with_me"][0]["place"].as_str(), bob["with_me"][0]["owner"].as_str()), (Some("shared/info@example.com"), Some("info@example.com")));
    assert!(rows(&e.overview(&e.alice).await, "with_me").is_empty());
}
