//! The daily mail to people outside Rave about new files
//! (`files::external_digest`, `routes::files_external_digest`): what is new
//! goes once a night as the sharer's mail, nothing new or no way to send it
//! is no mail, their switch, and the link in the mail that turns it off.

use super::*;
use crate::files::external as ext;
use crate::files::external_digest as digest;
use crate::routes::files_external_digest::run;
use chrono::{TimeZone, Utc};
use serde_json::json;

const ALICE: &str = "alice@example.com";
const GUEST: &str = "bookkeeper@outside.example";
const PASSWORD: &str = "correct horse battery";

type Auth = (String, String, String);

struct Env {
    t: TestEnv,
    app: Router,
    services: AppServices,
    alice: Auth,
    smtp: Arc<MockSmtpClient>,
}

/// Alice can send without a session (her default identity sends through a
/// server of its own) unless `relay` is false.
async fn env(relay: bool) -> Env {
    let smtp = Arc::new(MockSmtpClient::new());
    let mut t = TestEnv::builder(ALICE)
        .config(|c| {
            c.files_enabled = true;
            c.webauthn_rp_origin = Some("https://mail.example.com".into());
            c.smtp_host = None;
            c.identity_smtp_enabled = true;
            c.fetch_allow_private_hosts = true;
        })
        .build();
    t.services.smtp_client = smtp.clone();
    let services = t.services.clone();
    let a = t.hash.clone();
    crate::db::server::with_server_db(&services.server_db, move |c| crate::db::server::record_login(c, ALICE, &a, 1)).await.unwrap();
    if relay {
        seed_relay_identity(&t.data, &t.hash, "alice@sales.example.com", "Alice Sales");
    }
    let app = create_router(services.clone());
    Env { alice: t.auth.clone(), t, app, services, smtp }
}

fn auth_from(h: &axum::http::HeaderMap, body: &serde_json::Value) -> Auth {
    let (mut browser, mut token) = (String::new(), String::new());
    let account = body["account"]["id"].as_str().unwrap().to_string();
    for c in h.get_all("set-cookie") {
        let first = c.to_str().unwrap().split(';').next().unwrap();
        if let Some(v) = first.strip_prefix("rav_browser=") {
            browser = v.to_string();
        } else if let Some(v) = first.strip_prefix(&format!("rav_session_{account}=")) {
            token = v.to_string();
        }
    }
    (browser, account, token)
}

/// Tomorrow (plus `days`) at `hour`:30 on the server's clock (Alice has no
/// saved time zone).
fn night(days: i64, hour: u32) -> chrono::DateTime<Utc> {
    let d = chrono::Local::now().date_naive() + chrono::Duration::days(1 + days);
    chrono::Local.from_local_datetime(&d.and_hms_opt(hour, 30, 0).unwrap()).earliest().unwrap().with_timezone(&Utc)
}

impl Env {
    async fn raw(&self, who: Option<&Auth>, method: &str, uri: &str, csrf: bool, body: Option<serde_json::Value>) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
        if csrf {
            req = req.header("x-requested-with", "XMLHttpRequest");
        }
        if let Some(a) = who {
            for (n, v) in auth_headers(&a.0, &a.1, &a.2) {
                req = req.header(n, v);
            }
        }
        // The sign-in routes' per-address limit is not what these tests are about.
        let app = if uri.starts_with("/api/auth/external/") { create_router(self.services.clone()) } else { self.app.clone() };
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = app.oneshot(req.body(body).unwrap()).await.unwrap();
        let (s, h) = (res.status(), res.headers().clone());
        (s, h, res.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    async fn json(&self, who: Option<&Auth>, method: &str, uri: &str, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value) {
        let (s, _, b) = self.raw(who, method, uri, true, body).await;
        (s, serde_json::from_slice(&b).unwrap_or(serde_json::Value::Null))
    }

    async fn upload(&self, parent: Option<i64>, name: &str) -> i64 {
        let boundary = "XboundaryX";
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(format!("%PDF {name}").as_bytes());
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let q = parent.map(|p| format!("?parent={p}")).unwrap_or_default();
        let mut req = Request::builder()
            .method("POST")
            .uri(format!("/api/files{q}"))
            .header("x-requested-with", "XMLHttpRequest")
            .header("content-type", format!("multipart/form-data; boundary={boundary}"));
        for (n, v) in auth_headers(&self.alice.0, &self.alice.1, &self.alice.2) {
            req = req.header(n, v);
        }
        let res = self.app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
        let s = res.status();
        let v: serde_json::Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert!(s.is_success(), "{v}");
        v["files"][0]["id"].as_i64().unwrap()
    }

    async fn server<T: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Connection) -> Result<T, crate::db::DbError> + Send + 'static) -> T {
        crate::db::server::with_server_db(&self.services.server_db, f).await.unwrap()
    }

    /// Alice shares `item` with the guest, who chooses a password: (their
    /// id, their session, the share).
    async fn guest(&self, item: i64) -> (String, Auth, String) {
        let (s, v) = self.json(Some(&self.alice), "POST", &format!("/api/files/{item}/external-shares"), Some(json!({ "name": "Book Keeper", "email": GUEST }))).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        let id = v["person"]["id"].as_str().unwrap().to_string();
        let share = v["share"]["id"].as_str().unwrap().to_string();
        let token = crate::files::sharing::new_token();
        let (i, hash) = (id.clone(), crate::files::sharing::token_sha256(&token));
        assert!(self.server(move |c| ext::set_invite(c, &i, &hash, crate::files::now() + 3600)).await);
        let (s, h, b) = self.raw(None, "POST", "/api/auth/external/onboard", true, Some(json!({ "token": token, "password": PASSWORD }))).await;
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(s, StatusCode::CREATED, "{v}");
        (id, auth_from(&h, &v), share)
    }

    async fn sent_at(&self, id: &str) -> Option<i64> {
        let id = id.to_string();
        self.server(move |c| {
            c.query_row("SELECT digest_sent_at FROM external_user_inviters WHERE user_id = ?1", [id], |r| r.get(0)).map_err(crate::db::DbError::from)
        })
        .await
    }

    /// Alice's activity lines about the guest: event names.
    async fn activity(&self) -> Vec<String> {
        let (_, v) = self.json(Some(&self.alice), "GET", "/api/files/external-people", None).await;
        v["people"][0]["activity"].as_array().unwrap().iter().map(|a| a["event"].as_str().unwrap().to_string()).collect()
    }

    fn key(&self) -> Vec<u8> {
        crate::link_proxy::load_or_create_key_file(&self.services.config.data_dir, digest::KEY_FILE).unwrap()
    }
}

/// Waits until the clock is in the next whole second.
async fn next_second() {
    let now = chrono::Utc::now();
    let left = 1_000 - i64::from(now.timestamp_subsec_millis());
    tokio::time::sleep(std::time::Duration::from_millis(left as u64 + 20)).await;
}

#[tokio::test]
async fn new_files_go_once_a_night_as_the_sharers_mail() {
    let e = env(true).await;
    let (_, v) = e.json(Some(&e.alice), "POST", "/api/files/folders", Some(json!({ "name": "Receipts" }))).await;
    let folder = v["id"].as_i64().unwrap();
    e.upload(Some(folder), "old.pdf").await;
    // Times are whole seconds, and a file of the share's (or the sign-in's)
    // second counts as new: share it in a later second, so old.pdf is older.
    next_second().await;
    let (id, guest, share) = e.guest(folder).await;
    let sent_before = e.smtp.sent_count();

    // Nothing added since: no mail.
    assert_eq!(run(&e.services, night(0, 3)).await, 0);
    assert_eq!(e.smtp.sent_count(), sent_before);
    assert_eq!(e.sent_at(&id).await, None, "nothing marked: nothing went");

    // Two new files, one of them already seen by the guest.
    e.upload(Some(folder), "january.pdf").await;
    let seen = e.upload(Some(folder), "february.pdf").await;
    let (s, _) = e.json(Some(&guest), "POST", &format!("/api/files/shared-with-me/{share}/seen"), Some(json!({ "file_ids": [seen] }))).await;
    assert_eq!(s, StatusCode::OK);

    // Not in the mail's hour.
    assert_eq!(run(&e.services, night(0, 14)).await, 0);
    // In it: one mail from Alice's own route.
    assert_eq!(run(&e.services, night(0, 3)).await, 1);
    assert_eq!(e.smtp.sent_count(), sent_before + 1);
    let m = e.smtp.last_sent().unwrap();
    assert_eq!((m.from.as_str(), m.to.clone(), m.reply_to.as_deref()), ("\"Alice Sales\" <alice@sales.example.com>", vec![GUEST.to_string()], Some("alice@sales.example.com")));
    assert_eq!(m.subject, "alice@sales.example.com shared a new file with you");
    let text = &m.text_body;
    assert!(text.contains("\"Receipts\" (1 new):\n  - january.pdf\n"), "{text}");
    assert!(!text.contains("february.pdf") && !text.contains("old.pdf"), "seen and older files are not new: {text}");
    assert!(text.contains(&format!("https://mail.example.com/guest#new={share}")), "{text}");
    let off = format!("https://mail.example.com/api/auth/external/digest-off?u={id}&t={}", digest::off_token(&e.key(), &id));
    assert!(text.contains(&off), "{text}");
    assert!(e.sent_at(&id).await.is_some());
    assert!(e.activity().await.contains(&"external_digest".to_string()));

    // Once that night; the next night, nothing new since the mail: none.
    assert_eq!(run(&e.services, night(0, 3) + chrono::Duration::minutes(20)).await, 0);
    assert_eq!(run(&e.services, night(1, 3)).await, 0);
    assert_eq!(e.smtp.sent_count(), sent_before + 1);

    // Turned off by Alice (or blocked): no mail even with something new.
    e.server({
        let id = id.clone();
        move |c| c.execute("UPDATE external_user_inviters SET digest_sent_at = NULL WHERE user_id = ?1", [id]).map(|_| ()).map_err(crate::db::DbError::from)
    })
    .await;
    let (s, _) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/disable"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(run(&e.services, night(2, 3)).await, 0);
    let (s, _) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/enable"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(run(&e.services, night(2, 3)).await, 1, "on again: what is still new goes");
}

#[tokio::test]
async fn without_a_way_to_send_as_the_sharer_nothing_goes_and_it_is_tried_again() {
    let e = env(false).await;
    let (_, v) = e.json(Some(&e.alice), "POST", "/api/files/folders", Some(json!({ "name": "Receipts" }))).await;
    let folder = v["id"].as_i64().unwrap();
    let (id, _, _) = e.guest(folder).await;
    e.upload(Some(folder), "january.pdf").await;
    assert_eq!(run(&e.services, night(0, 3)).await, 0);
    assert_eq!(e.smtp.sent_count(), 0);
    assert_eq!(e.sent_at(&id).await, None, "not marked: the next night tries again");
    seed_relay_identity(&e.t.data, &e.t.hash, "alice@sales.example.com", "Alice Sales");
    assert_eq!(run(&e.services, night(1, 3)).await, 1);
}

#[tokio::test]
async fn their_switch_and_the_link_that_turns_it_off() {
    let e = env(true).await;
    let (_, v) = e.json(Some(&e.alice), "POST", "/api/files/folders", Some(json!({ "name": "Receipts" }))).await;
    let folder = v["id"].as_i64().unwrap();
    let (id, guest, _) = e.guest(folder).await;
    e.upload(Some(folder), "january.pdf").await;

    // Their switch, in their Settings: on by default.
    assert_eq!(e.json(Some(&guest), "GET", "/api/external/digest", None).await, (StatusCode::OK, json!({ "on": true })));
    let (s, v) = e.json(Some(&guest), "PUT", "/api/external/digest", Some(json!({ "on": false }))).await;
    assert_eq!((s, v), (StatusCode::OK, json!({ "on": false })));
    assert_eq!(e.json(Some(&guest), "GET", "/api/external/digest", None).await.1, json!({ "on": false }));
    assert!(e.activity().await.contains(&"external_digest_off".to_string()));
    assert_eq!(run(&e.services, night(0, 3)).await, 0, "off: no mail");
    e.json(Some(&guest), "PUT", "/api/external/digest", Some(json!({ "on": true }))).await;
    // Not for users of this server.
    let (s, _) = e.json(Some(&e.alice), "GET", "/api/external/digest", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // The link: a wrong token, or another account's, changes nothing.
    let token = digest::off_token(&e.key(), &id);
    let uri = |u: &str, t: &str| format!("/api/auth/external/digest-off?u={u}&t={t}");
    for (u, t) in [(id.as_str(), "00".repeat(32)), (id.as_str(), String::new()), ("someoneelse", token.clone()), ("", token.clone())] {
        let (s, _, b) = e.raw(None, "POST", &uri(u, &t), false, None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{u} {t}: {}", String::from_utf8_lossy(&b));
    }
    assert_eq!(e.json(Some(&guest), "GET", "/api/external/digest", None).await.1, json!({ "on": true }));
    // Opening it (as a mail scanner would) only asks.
    let (s, h, b) = e.raw(None, "GET", &uri(&id, &token), false, None).await;
    let page = String::from_utf8(b).unwrap();
    assert_eq!(s, StatusCode::OK, "{page}");
    assert!(page.contains("<form method=\"post\">") && page.contains(GUEST), "{page}");
    assert_eq!(h.get("cache-control").unwrap(), "no-store");
    assert_eq!(e.json(Some(&guest), "GET", "/api/external/digest", None).await.1, json!({ "on": true }));
    // Its form (a plain post, no session) turns it off.
    let (s, _, b) = e.raw(None, "POST", &uri(&id, &token), false, None).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    assert_eq!(e.json(Some(&guest), "GET", "/api/external/digest", None).await.1, json!({ "on": false }));
    assert_eq!(run(&e.services, night(0, 3)).await, 0);
    let (s, _, b) = e.raw(None, "GET", &uri(&id, &token), false, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(String::from_utf8(b).unwrap().contains("does not get the daily mail"));
}
