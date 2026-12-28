//! People outside Rave (`files::external`, `routes::files_external`)
//! through the router: inviting, the onboarding link, signing in (wrong
//! passwords, lockout, an address that is a mailbox here), the isolation of
//! their sessions (every route of the route table), turning them off and
//! removing them, the server switch, tags they may set and what is new.

use super::*;
use crate::error::codes;
use crate::files::external as ext;
use serde_json::json;

const ALICE: &str = "alice@example.com";
const BOB: &str = "bob@example.com";
const GUEST: &str = "bookkeeper@outside.example";
const PASSWORD: &str = "correct horse battery";

/// (browser id, account id, token)
type Auth = (String, String, String);

struct Env {
    t: TestEnv,
    app: Router,
    services: AppServices,
    alice: Auth,
    bob: Auth,
    alice_hash: String,
    /// This test's slowdown of wrong passwords (not the server-wide one,
    /// which the tests running at once would share).
    slow: Arc<crate::routes::files_external::Slowdown>,
}

async fn env(change: impl FnOnce(&mut AppConfig)) -> Env {
    env_smtp(change, Arc::new(MockSmtpClient::new())).await
}

/// [`env`] whose mail goes to `smtp`.
async fn env_smtp(change: impl FnOnce(&mut AppConfig), smtp: Arc<MockSmtpClient>) -> Env {
    let t = TestEnv::builder(ALICE)
        .files(true)
        .config(|c| c.webauthn_rp_origin = Some("https://mail.example.com".into()))
        .config(change)
        .smtp(smtp)
        .build();
    let (bob, bob_hash) = t.add_user(BOB);
    let services = t.services.clone();
    let a = t.hash.clone();
    crate::db::server::with_server_db(&services.server_db, move |c| {
        crate::db::server::record_login(c, ALICE, &a, 1)?;
        crate::db::server::record_login(c, BOB, &bob_hash, 1)
    })
    .await
    .unwrap();
    let app = create_router(services.clone());
    Env { alice: t.auth.clone(), alice_hash: t.hash.clone(), t, app, services, bob, slow: Default::default() }
}

fn headers_of(a: &Auth) -> Vec<(&'static str, String)> {
    auth_headers(&a.0, &a.1, &a.2)
}

fn code(v: &serde_json::Value) -> &str {
    v["error"]["code"].as_str().unwrap_or("")
}

/// The cookies a sign-in set: (browser id, account id, token).
fn auth_from(h: &axum::http::HeaderMap, body: &serde_json::Value) -> Auth {
    let mut browser = String::new();
    let mut token = String::new();
    let account = body["account"]["id"].as_str().unwrap().to_string();
    for c in h.get_all("set-cookie") {
        let c = c.to_str().unwrap();
        let first = c.split(';').next().unwrap();
        if let Some(v) = first.strip_prefix("rav_browser=") {
            browser = v.to_string();
        } else if let Some(v) = first.strip_prefix(&format!("rav_session_{account}=")) {
            token = v.to_string();
        }
    }
    (browser, account, token)
}

impl Env {
    async fn send(&self, who: Option<&Auth>, method: &str, uri: &str, extra: &[(&str, String)], body: Body) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let mut req = Request::builder().method(method).uri(uri).header("x-requested-with", "XMLHttpRequest");
        if let Some(a) = who {
            for (n, v) in headers_of(a) {
                req = req.header(n, v);
            }
        }
        for (n, v) in extra {
            if *n == "x-test-ip" {
                let addr: std::net::SocketAddr = format!("{v}:1234").parse().unwrap();
                req = req.extension(axum::extract::ConnectInfo(addr));
            } else {
                req = req.header(*n, v.as_str());
            }
        }
        // The sign-in routes' per-address limit is not what these tests are
        // about: a router of their own for each such request.
        let app = if uri.starts_with("/api/auth/external/") { create_router(self.services.clone()).layer(axum::Extension(self.slow.clone())) } else { self.app.clone() };
        let res = app.oneshot(req.body(body).unwrap()).await.unwrap();
        let (s, h) = (res.status(), res.headers().clone());
        (s, h, res.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    async fn json(&self, who: Option<&Auth>, method: &str, uri: &str, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value) {
        let (s, v, _) = self.json_h(who, method, uri, body, &[]).await;
        (s, v)
    }

    async fn json_h(
        &self,
        who: Option<&Auth>,
        method: &str,
        uri: &str,
        body: Option<serde_json::Value>,
        extra: &[(&str, String)],
    ) -> (StatusCode, serde_json::Value, axum::http::HeaderMap) {
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let mut extra = extra.to_vec();
        extra.push(("content-type", "application/json".into()));
        let (s, h, b) = self.send(who, method, uri, &extra, body).await;
        (s, serde_json::from_slice(&b).unwrap_or(serde_json::Value::Null), h)
    }

    async fn upload(&self, parent: Option<i64>, name: &str, data: &[u8]) -> i64 {
        let boundary = "XboundaryX";
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let ct = format!("multipart/form-data; boundary={boundary}");
        let q = parent.map(|p| format!("?parent={p}")).unwrap_or_default();
        let (status, _, bytes) = self.send(Some(&self.alice), "POST", &format!("/api/files{q}"), &[("content-type", ct)], Body::from(body)).await;
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(status.is_success(), "{v}");
        v["files"][0]["id"].as_i64().unwrap()
    }

    async fn folder(&self, name: &str) -> i64 {
        let (status, v) = self.json(Some(&self.alice), "POST", "/api/files/folders", Some(json!({ "name": name }))).await;
        assert!(status.is_success(), "{v}");
        v["id"].as_i64().unwrap()
    }

    async fn server<T: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Connection) -> Result<T, crate::db::DbError> + Send + 'static) -> T {
        crate::db::server::with_server_db(&self.services.server_db, f).await.unwrap()
    }

    /// Alice shares `id` with the guest; the person's id.
    async fn invite(&self, id: i64) -> String {
        let (status, v) = self.json(Some(&self.alice), "POST", &format!("/api/files/{id}/external-shares"), Some(json!({ "name": "Book Keeper", "email": GUEST }))).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        v["person"]["id"].as_str().unwrap().to_string()
    }

    /// A live onboarding link for the person, as the mail would carry.
    async fn link_for(&self, id: &str) -> String {
        let token = crate::files::sharing::new_token();
        let (id, hash) = (id.to_string(), crate::files::sharing::token_sha256(&token));
        assert!(self.server(move |c| ext::set_invite(c, &id, &hash, crate::files::now() + 3600)).await);
        token
    }

    /// The guest chooses their password from a link and is signed in.
    async fn onboard(&self, id: &str) -> Auth {
        let token = self.link_for(id).await;
        let (s, v, h) = self.json_h(None, "POST", "/api/auth/external/onboard", Some(json!({ "token": token, "password": PASSWORD })), &[]).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        assert_eq!(v["account"]["external"], true);
        auth_from(&h, &v)
    }

    async fn login(&self, password: &str, ip: &str) -> (StatusCode, serde_json::Value, axum::http::HeaderMap) {
        self.json_h(None, "POST", "/api/auth/external/login", Some(json!({ "email": GUEST, "password": password })), &[("x-test-ip", ip.to_string())]).await
    }
}

#[tokio::test]
async fn invite_onboard_sign_in_and_read_only_shared_files() {
    let e = env(|_| {}).await;
    let folder = e.folder("Receipts").await;
    let file = e.upload(Some(folder), "receipt.pdf", b"%PDF receipt").await;
    let (status, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{folder}/external-shares"), Some(json!({ "name": "Book Keeper", "email": "BookKeeper@Outside.Example" }))).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    assert_eq!(v["share"]["external"], true);
    assert_eq!(v["share"]["login"], GUEST);
    assert_eq!(v["person"]["status"], "invited");
    assert_eq!(v["sent"], false, "no mail server in the test");
    assert_eq!(v["mailError"]["code"], codes::EXTERNAL_NO_SENDER, "{v}");
    let id = v["person"]["id"].as_str().unwrap().to_string();

    // No password yet: no sign-in.
    assert_eq!(e.login(PASSWORD, "10.0.0.1").await.0, StatusCode::UNAUTHORIZED);

    // The link: what it is for, then the password from it (once).
    let token = e.link_for(&id).await;
    let (s, v) = e.json(None, "POST", "/api/auth/external/invitation", Some(json!({ "token": token }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((v["valid"].as_bool(), v["email"].as_str(), v["invited_by"][0].as_str()), (Some(true), Some(GUEST), Some(ALICE)));
    let (s, v) = e.json(None, "POST", "/api/auth/external/onboard", Some(json!({ "token": token, "password": "short" }))).await;
    assert_eq!((s, code(&v)), (StatusCode::BAD_REQUEST, codes::EXTERNAL_BAD_PASSWORD));
    let (s, v, h) = e.json_h(None, "POST", "/api/auth/external/onboard", Some(json!({ "token": token, "password": PASSWORD })), &[]).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let guest = auth_from(&h, &v);
    let (s, v) = e.json(None, "POST", "/api/auth/external/onboard", Some(json!({ "token": token, "password": PASSWORD }))).await;
    assert_eq!((s, code(&v)), (StatusCode::BAD_REQUEST, codes::EXTERNAL_INVITE_INVALID), "single use");
    let (_, v) = e.json(None, "POST", "/api/auth/external/invitation", Some(json!({ "token": token }))).await;
    assert_eq!(v["valid"], false);

    // Shared with me, and the file in it.
    let (s, v) = e.json(Some(&guest), "GET", "/api/auth/session", None).await;
    assert_eq!((s, v["user"]["external"].as_bool()), (StatusCode::OK, Some(true)));
    let (s, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let share = v["items"][0]["id"].as_str().unwrap().to_string();
    let (s, v) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}"), None).await;
    assert_eq!((s, v["items"][0]["name"].as_str()), (StatusCode::OK, Some("receipt.pdf")));
    let (s, _, b) = e.send(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/content?file={file}"), &[], Body::empty()).await;
    assert_eq!((s, b.as_slice()), (StatusCode::OK, b"%PDF receipt".as_slice()));

    // Nothing else: their own Files, uploads, taking the share off the list.
    for (m, uri) in [("GET", "/api/files".to_string()), ("POST", "/api/files/folders".into()), ("DELETE", format!("/api/files/shares/{share}")), ("GET", format!("/api/files/{file}/content"))] {
        let (s, v) = e.json(Some(&guest), m, &uri, Some(json!({}))).await;
        assert_eq!((s, code(&v)), (StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED), "{m} {uri}");
    }

    // No data directory was ever made for them.
    assert!(!std::path::Path::new(&e.t.data).join(ext::hash_of(&id)).exists());

    // Signing in with the password works; the person's list says active.
    let (s, v, _) = e.login(PASSWORD, "10.0.0.2").await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    let p = &v["people"][0];
    assert_eq!((p["status"].as_str(), p["shares"].as_array().unwrap().len()), (Some("active"), 1));
    assert!(p["last_login_at"].as_i64().is_some());
    assert!(p["activity"].as_array().unwrap().iter().any(|a| a["event"] == "external_sign_in"));
}

#[tokio::test]
async fn wrong_passwords_lock_a_source_and_answers_do_not_tell_addresses_apart() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.txt", b"x").await;
    let id = e.invite(file).await;
    e.onboard(&id).await;
    let (s, v, _) = e.json_h(None, "POST", "/api/auth/external/login", Some(json!({ "email": "nobody@outside.example", "password": PASSWORD })), &[("x-test-ip", "10.1.0.1".into())]).await;
    assert_eq!((s, code(&v)), (StatusCode::UNAUTHORIZED, codes::INVALID_CREDENTIALS));
    for _ in 0..ext::MAX_FAILURES {
        let (s, v, _) = e.login("wrong password!", "10.1.0.2").await;
        assert_eq!((s, code(&v)), (StatusCode::UNAUTHORIZED, codes::INVALID_CREDENTIALS));
    }
    let (s, _, _) = e.login(PASSWORD, "10.1.0.2").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "the source is locked out, the right password too");
    let (s, _, _) = e.login(PASSWORD, "10.1.0.3").await;
    assert_eq!(s, StatusCode::CREATED, "another source is not");
}

#[tokio::test]
async fn a_mailbox_address_never_is_an_external_account() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.txt", b"x").await;
    // Inviting a user of this server: share with them as a user.
    for addr in [BOB, "Bob@Example.com", ALICE] {
        let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{file}/external-shares"), Some(json!({ "name": "B", "email": addr }))).await;
        assert_eq!((s, code(&v)), (StatusCode::CONFLICT, codes::EXTERNAL_IS_USER), "{addr}");
    }
    // A guest whose address later signs in as a mailbox: the mailbox wins.
    let id = e.invite(file).await;
    let guest = e.onboard(&id).await;
    e.server(|c| crate::db::server::record_login(c, GUEST, &crate::auth::user_data::hash_email(GUEST), 5)).await;
    let (s, v, _) = e.login(PASSWORD, "10.2.0.1").await;
    assert_eq!((s, code(&v)), (StatusCode::UNAUTHORIZED, codes::INVALID_CREDENTIALS));
    let (s, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    assert_eq!((s, code(&v)), (StatusCode::UNAUTHORIZED, "ACCOUNT_SESSION_EXPIRED"), "its session ends");

    // And the mail sign-in never looks at external accounts: a browser with
    // one cannot add a mailbox account either way round.
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.txt", b"x").await;
    let id = e.invite(file).await;
    let token = e.link_for(&id).await;
    let cookies = format!("rav_browser={}", e.alice.0);
    let (s, v, _) = e.json_h(None, "POST", "/api/auth/external/onboard", Some(json!({ "token": token, "password": PASSWORD })), &[("cookie", cookies.clone())]).await;
    assert_eq!((s, v["signed_in"].as_bool()), (StatusCode::OK, Some(false)), "the password is set, no session in a mailbox browser");
    let (s, v, _) = e.json_h(None, "POST", "/api/auth/external/login", Some(json!({ "email": GUEST, "password": PASSWORD })), &[("cookie", cookies)]).await;
    assert_eq!((s, code(&v)), (StatusCode::CONFLICT, codes::EXTERNAL_MIXED_BROWSER));
}

#[tokio::test]
async fn disabling_removing_and_resending() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.txt", b"x").await;
    let id = e.invite(file).await;
    let guest = e.onboard(&id).await;
    // Bob cannot see or touch Alice's person.
    let (s, _) = e.json(Some(&e.bob), "POST", &format!("/api/files/external-people/{id}/disable"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, v) = e.json(Some(&e.bob), "GET", "/api/files/external-people", None).await;
    assert_eq!(v["people"].as_array().unwrap().len(), 0);

    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/disable"), None).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("off")));
    let (s, _) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "no inviter left on: signed out");
    let (s, v, _) = e.login(PASSWORD, "10.3.0.1").await;
    assert_eq!((s, code(&v)), (StatusCode::FORBIDDEN, codes::ACCOUNT_DISABLED));
    e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/enable"), None).await;
    let (s, v, h) = e.login(PASSWORD, "10.3.0.1").await;
    assert_eq!(s, StatusCode::CREATED);
    let guest = auth_from(&h, &v);

    // Bob shares too; Alice turning them off hides only Alice's share.
    let bob_file = {
        let (status, v) = e.json(Some(&e.bob), "POST", "/api/files/folders", Some(json!({ "name": "Bob's" }))).await;
        assert!(status.is_success(), "{v}");
        v["id"].as_i64().unwrap()
    };
    let (s, v) = e.json(Some(&e.bob), "POST", &format!("/api/files/{bob_file}/external-shares"), Some(json!({ "name": "BK", "email": GUEST }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["person"]["id"], id.as_str(), "the same account");
    e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/disable"), None).await;
    let (s, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    assert_eq!(s, StatusCode::OK);
    let owners: Vec<&str> = v["items"].as_array().unwrap().iter().map(|i| i["owner"].as_str().unwrap()).collect();
    assert_eq!(owners, vec![BOB]);

    // Resend needs them on; with no mail server it fails, saying so.
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/resend"), None).await;
    assert_eq!((s, code(&v)), (StatusCode::FORBIDDEN, codes::EXTERNAL_ACCOUNT_DISABLED));
    e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/enable"), None).await;
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/resend"), None).await;
    assert_eq!((s, code(&v)), (StatusCode::BAD_GATEWAY, codes::EXTERNAL_NO_SENDER));

    // Alice removes them: her share goes, the account stays (Bob's).
    let (s, v) = e.json(Some(&e.alice), "DELETE", &format!("/api/files/external-people/{id}"), None).await;
    assert_eq!((s, v["account_deleted"].as_bool()), (StatusCode::OK, Some(false)));
    let i = id.clone();
    assert!(e.server(move |c| ext::by_id(c, &i)).await.is_some());
    let (s, v) = e.json(Some(&e.bob), "DELETE", &format!("/api/files/external-people/{id}"), None).await;
    assert_eq!((s, v["account_deleted"].as_bool()), (StatusCode::OK, Some(true)));
    let i = id.clone();
    assert!(e.server(move |c| ext::by_id(c, &i)).await.is_none());
    let (s, _) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn invitation_links_never_point_where_the_request_says() {
    // No public address configured: the Origin header of whoever shares must
    // not become the host of the one-time link (Bob could otherwise point
    // Alice's bookkeeper's link at his own site and choose their password).
    let e = env(|c| c.webauthn_rp_origin = None).await;
    let file = e.upload(None, "a.txt", b"x").await;
    let evil = [("origin", "https://evil.example".to_string())];
    let (s, v, _) = e
        .json_h(Some(&e.alice), "POST", &format!("/api/files/{file}/external-shares"), Some(json!({ "name": "BK", "email": GUEST })), &evil)
        .await;
    assert_eq!((s, code(&v)), (StatusCode::SERVICE_UNAVAILABLE, codes::EXTERNAL_DISABLED), "{v}");
    assert!(e.server(|c| ext::by_email(c, GUEST)).await.is_none(), "nothing made");

    // Nor for a link sent again to a person Bob shares with too.
    let (a, b) = (e.alice_hash.clone(), crate::auth::user_data::hash_email(BOB));
    let id = e
        .server(move |c| {
            let ext::Invited::Ok { user, .. } = ext::invite(c, GUEST, "BK", &a, ALICE, 1)? else { unreachable!() };
            ext::invite(c, GUEST, "BK", &b, BOB, 1)?;
            Ok(user.id)
        })
        .await;
    let (s, v, _) = e.json_h(Some(&e.bob), "POST", &format!("/api/files/external-people/{id}/resend"), None, &evil).await;
    assert_eq!((s, code(&v)), (StatusCode::SERVICE_UNAVAILABLE, codes::EXTERNAL_DISABLED), "{v}");
    let i = id.clone();
    assert_eq!(e.server(move |c| ext::by_id(c, &i)).await.unwrap().invite_expires_at, None, "no link made");
}

#[tokio::test]
async fn activity_of_one_person_leaves_out_an_address_that_only_starts_alike() {
    let e = env(|_| {}).await;
    let (a, b) = (e.upload(None, "a.txt", b"a").await, e.upload(None, "b.txt", b"b").await);
    e.invite(a).await;
    let longer = format!("{GUEST}.org");
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{b}/external-shares"), Some(json!({ "name": "Other", "email": longer }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    let person = v["people"].as_array().unwrap().iter().find(|p| p["email"] == GUEST).unwrap().clone();
    let details: Vec<&str> = person["activity"].as_array().unwrap().iter().filter_map(|a| a["detail"].as_str()).collect();
    assert!(!details.is_empty() && details.iter().all(|d| !d.contains(&longer)), "{details:?}");
}

#[tokio::test]
async fn changing_the_password_ends_the_other_sessions() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.txt", b"x").await;
    let id = e.invite(file).await;
    let first = e.onboard(&id).await;
    let (_, v, h) = e.login(PASSWORD, "10.4.0.1").await;
    let second = auth_from(&h, &v);
    // Set the password a second back so the sessions are clearly older.
    let i = id.clone();
    e.server(move |c| c.execute("UPDATE external_users SET password_set_at = password_set_at - 5 WHERE id = ?1", [i]).map_err(crate::db::DbError::from)).await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let (s, v) = e.json(Some(&second), "POST", "/api/external/password", Some(json!({ "current_password": "wrong one!!", "new_password": "a new long password" }))).await;
    assert_eq!((s, code(&v)), (StatusCode::UNAUTHORIZED, codes::INVALID_CREDENTIALS));
    let (s, v, h) = e.json_h(Some(&second), "POST", "/api/external/password", Some(json!({ "current_password": PASSWORD, "new_password": "a new long password" })), &[]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let third = auth_from(&h, &v);
    for old in [&first, &second] {
        assert_eq!(e.json(Some(old), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(e.json(Some(&third), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::OK);
    assert_eq!(e.login(PASSWORD, "10.4.0.2").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(e.login("a new long password", "10.4.0.2").await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn the_switch_turns_invitations_and_sessions_off() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.txt", b"x").await;
    let id = e.invite(file).await;
    let guest = e.onboard(&id).await;
    // The same services with the feature off.
    let mut config = (*e.services.config).clone();
    config.files_external_users = false;
    let services = AppServices { config: Arc::new(config), ..e.services.clone() };
    let app = create_router(services);
    let call = |method: &'static str, uri: String, who: Option<Auth>, body: serde_json::Value| {
        let app = app.clone();
        async move {
            let mut req = Request::builder().method(method).uri(uri).header("x-requested-with", "x").header("content-type", "application/json");
            if let Some(a) = who {
                for (n, v) in headers_of(&a) {
                    req = req.header(n, v);
                }
            }
            let res = app.oneshot(req.body(Body::from(body.to_string())).unwrap()).await.unwrap();
            let s = res.status();
            let b = res.into_body().collect().await.unwrap().to_bytes();
            (s, serde_json::from_slice::<serde_json::Value>(&b).unwrap_or_default())
        }
    };
    let (s, v) = call("POST", format!("/api/files/{file}/external-shares"), Some(e.alice.clone()), json!({ "name": "X", "email": "x@outside.example" })).await;
    assert_eq!((s, code(&v)), (StatusCode::NOT_FOUND, codes::EXTERNAL_DISABLED));
    let (s, v) = call("POST", "/api/auth/external/login".into(), None, json!({ "email": GUEST, "password": PASSWORD })).await;
    assert_eq!((s, code(&v)), (StatusCode::NOT_FOUND, codes::EXTERNAL_DISABLED));
    let (s, _) = call("GET", "/api/files/shared-with-me".into(), Some(guest), json!({})).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn allowed_tags_new_files_and_seen() {
    let e = env(|_| {}).await;
    let (booked, private) = ("tag-booked".to_string(), "tag-private".to_string());
    {
        let conn = rusqlite::Connection::open(std::path::Path::new(&e.t.data).join(&e.alice_hash).join("db.sqlite")).unwrap();
        crate::db::tags::create_tag(&conn, &booked, "Booked", "#00aa00").unwrap();
        crate::db::tags::create_tag(&conn, &private, "Private", "#aa0000").unwrap();
    }
    let folder = e.folder("Receipts").await;
    let old = e.upload(Some(folder), "old.pdf", b"old").await;
    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let share = v["items"][0]["id"].as_str().unwrap().to_string();

    // No tags allowed yet.
    let (s, v) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/marks"), None).await;
    assert_eq!((s, v["allowed_tags"].as_array().unwrap().len()), (StatusCode::OK, 0));
    let (s, _) = e.json(Some(&guest), "PUT", &format!("/api/files/shared-with-me/{share}/tags/{booked}?file={old}"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Alice allows Booked; the guest sets it, never Private.
    let (s, v) = e.json(Some(&e.alice), "PUT", &format!("/api/files/shares/{share}/tags"), Some(json!({ "tag_ids": [booked] }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = e.json(Some(&e.bob), "PUT", &format!("/api/files/shares/{share}/tags"), Some(json!({ "tag_ids": [] }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "only the owner");
    let (s, v) = e.json(Some(&guest), "PUT", &format!("/api/files/shared-with-me/{share}/tags/{booked}?file={old}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = e.json(Some(&guest), "PUT", &format!("/api/files/shared-with-me/{share}/tags/{private}?file={old}"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, v) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/marks"), None).await;
    assert_eq!(v["allowed_tags"][0]["name"], "Booked");
    assert_eq!(v["tags"][old.to_string()], json!([booked]));
    // In Alice's own Files, with who set it in her log.
    let (_, v) = e.json(Some(&e.alice), "GET", &format!("/api/files/{old}"), None).await;
    assert!(v.to_string().contains("Booked"), "{v}");
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    let act = &v["people"][0]["activity"];
    assert!(act.as_array().unwrap().iter().any(|a| a["event"] == "external_tag_added" && a["detail"].as_str().unwrap().contains(GUEST)), "{act}");

    // New since the last visit: what came after it, until marked seen.
    let i = id.clone();
    e.server(move |c| c.execute("UPDATE external_users SET previous_login_at = ?2 WHERE id = ?1", rusqlite::params![i, crate::files::now() - 1]).map_err(crate::db::DbError::from)).await;
    // `old` was made before: backdate it in Alice's database.
    {
        let conn = rusqlite::Connection::open(std::path::Path::new(&e.t.data).join(&e.alice_hash).join("db.sqlite")).unwrap();
        conn.execute("UPDATE files SET created_at = 1 WHERE id = ?1", [old]).unwrap();
    }
    let fresh = e.upload(Some(folder), "new.pdf", b"new").await;
    // Times are whole seconds: one added in the second of the last sign-in
    // is new, not missed.
    let at: i64 = rusqlite::Connection::open(std::path::Path::new(&e.t.data).join(&e.alice_hash).join("db.sqlite"))
        .unwrap()
        .query_row("SELECT created_at FROM files WHERE id = ?1", [fresh], |r| r.get(0))
        .unwrap();
    let i = id.clone();
    e.server(move |c| c.execute("UPDATE external_users SET previous_login_at = ?2 WHERE id = ?1", rusqlite::params![i, at]).map_err(crate::db::DbError::from)).await;
    let (_, v) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/new"), None).await;
    let names: Vec<&str> = v["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["new.pdf"]);
    let (_, v) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/marks"), None).await;
    assert_eq!(v["new"], json!([fresh]));
    let (s, _) = e.json(Some(&guest), "POST", &format!("/api/files/shared-with-me/{share}/seen"), Some(json!({ "file_ids": [fresh, 999999] }))).await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/new"), None).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 0);
    let (_, v) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/marks"), None).await;
    assert_eq!(v["seen"], json!([fresh]));
}

/// Every route behind the session middleware, in the route table, refuses a
/// session of a person outside Rave unless `auth::external_scope` lists it;
/// the listed ones are not refused by it.
#[tokio::test]
async fn every_route_but_the_allowed_refuses_an_external_session() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.txt", b"x").await;
    let id = e.invite(file).await;
    let guest = e.onboard(&id).await;
    let table = include_str!("route_table.txt");
    let (mut refused, mut allowed, mut checked) = (0, 0, 0);
    for line in table.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let line = match line.strip_prefix('[') {
            Some(r) => {
                let (feature, rest) = r.split_once("] ").unwrap();
                if (feature == "matrix" && !cfg!(feature = "matrix")) || (feature == "stickers" && !cfg!(feature = "stickers")) {
                    continue;
                }
                rest
            }
            None => line,
        };
        let mut parts = line.split(" | ");
        let head = parts.next().unwrap();
        let layers = parts.next().unwrap_or("");
        let (method, path) = head.split_once(' ').unwrap();
        if !layers.split(' ').any(|l| l == "auth" || l == "auth_allow_password_change") || !path.starts_with("/api/") {
            continue;
        }
        checked += 1;
        let method = if method == "ANY" { "GET" } else { method };
        if [("POST", "/api/auth/logout"), ("POST", "/api/external/sessions/sign-out-others")].contains(&(method, path)) {
            // Allowed, and it would end the session the walk goes on with.
            allowed += 1;
            continue;
        }
        let uri: String = path
            .split('/')
            .map(|s| if s.starts_with('{') { format!("p-{}", s.trim_matches(|c| c == '{' || c == '}' || c == '*')) } else { s.to_string() })
            .collect::<Vec<_>>()
            .join("/");
        let (s, _, b) = e.send(Some(&guest), method, &uri, &[("content-type", "application/json".into())], Body::from("{}")).await;
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
        let m = axum::http::Method::from_bytes(method.as_bytes()).unwrap();
        if crate::auth::external_scope::allowed(&m, path) {
            allowed += 1;
            assert_ne!(code(&v), codes::EXTERNAL_NOT_ALLOWED, "{method} {path} is allowed");
            assert_ne!(s, StatusCode::UNAUTHORIZED, "{method} {path}: the session holds");
        } else {
            refused += 1;
            assert_eq!((s, code(&v)), (StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED), "{method} {path} must refuse an external session");
        }
    }
    assert_eq!(allowed, crate::auth::external_scope::ALLOWED.len(), "every allowed route is in the table");
    assert!(refused > 300, "{refused} of {checked}");
    // The session still works after all that (nothing signed it out).
    assert_eq!(e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::OK);
    // And the OIDC link callback's lookup never finds it.
    assert!(crate::auth::middleware::session_from_headers(
        &e.services.store,
        &{
            let mut h = axum::http::HeaderMap::new();
            h.insert("cookie", format!("rav_browser={}; rav_session_{}={}", guest.0, guest.1, guest.2).parse().unwrap());
            h
        },
        &guest.1
    )
    .is_none());
}

// ---------------------------------------------------------------------------
// Their page: listing, details, search, previews, zips (`routes::files_guest`)
// ---------------------------------------------------------------------------

/// The names in a zip.
fn zip_names(bytes: &[u8]) -> Vec<String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    names.sort();
    names
}

/// Every guest route stays within the share's subtree: Alice's other files,
/// another guest's share, a trashed item and a share taken back are out of
/// reach by id, by folder and by search.
#[tokio::test]
async fn the_guest_routes_reach_only_what_is_shared() {
    let e = env(|_| {}).await;
    let folder = e.folder("Receipts").await;
    let inside = e.upload(Some(folder), "invoice-march.txt", b"march invoice").await;
    let (s, v) = e.json(Some(&e.alice), "POST", "/api/files/folders", Some(json!({ "name": "Sub", "parent_id": folder }))).await;
    assert!(s.is_success(), "{v}");
    let sub = v["id"].as_i64().unwrap();
    let deep = e.upload(Some(sub), "invoice-deep.txt", b"deep invoice").await;
    let trashed = e.upload(Some(folder), "invoice-trashed.txt", b"gone").await;
    let other_folder = e.folder("Private").await;
    let secret = e.upload(Some(other_folder), "invoice-secret.txt", b"secret").await;
    let loose = e.upload(None, "invoice-loose.txt", b"loose").await;
    assert!(e.json(Some(&e.alice), "DELETE", &format!("/api/files/{trashed}"), None).await.0.is_success());

    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let share = v["items"][0]["id"].as_str().unwrap().to_string();
    // Another person outside Rave with a share of the other folder.
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{other_folder}/external-shares"), Some(json!({ "name": "Other", "email": "other@outside.example" }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let other = e.onboard(v["person"]["id"].as_str().unwrap()).await;
    let (_, v) = e.json(Some(&other), "GET", "/api/files/shared-with-me", None).await;
    let other_share = v["items"][0]["id"].as_str().unwrap().to_string();

    // What is theirs.
    let base = format!("/api/files/shared-with-me/{share}");
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/items"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let names: Vec<&str> = v["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Sub", "invoice-march.txt"], "folders first, nothing trashed");
    assert_eq!(v["fields"], true);
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/items?folder={sub}"), None).await;
    assert_eq!((s, v["items"][0]["name"].as_str()), (StatusCode::OK, Some("invoice-deep.txt")));
    assert_eq!(v["path"].as_array().unwrap().len(), 2);
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/details?file={deep}"), None).await;
    assert_eq!((s, v["versions"].as_u64()), (StatusCode::OK, Some(1)), "{v}");
    assert!(v.get("notes").is_none() && !v.to_string().contains("note"), "never notes: {v}");
    // The text the owner's search read from it (read or still waiting).
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/text?file={deep}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(["pending", "ready", "none"].contains(&v["state"].as_str().unwrap()), "{v}");
    if v["state"] == "ready" {
        assert_eq!(v["text"], "deep invoice");
    }
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/search?q=invoice"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let mut found: Vec<&str> = v["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap()).collect();
    found.sort();
    assert_eq!(found, ["invoice-deep.txt", "invoice-march.txt"]);
    // A search's words are only words: no operator reaches elsewhere.
    for q in [format!("in:{other_folder} invoice"), "folder:Private invoice".into(), "is:trash invoice".into()] {
        let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/search?q={}", q.replace(':', "%3A").replace(' ', "%20")), None).await;
        assert!(v["items"].as_array().unwrap().iter().all(|i| [inside, deep].contains(&i["id"].as_i64().unwrap())), "{q}: {v}");
    }
    let (s, h, b) = e.send(Some(&guest), "GET", &format!("{base}/zip"), &[], Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    assert!(h.get("content-disposition").unwrap().to_str().unwrap().starts_with("attachment"));
    assert_eq!(zip_names(&b), ["Receipts/Sub/invoice-deep.txt", "Receipts/invoice-march.txt"], "under the folder's own name");
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/zip?files={inside},{sub}&check=1"), None).await;
    assert_eq!((s, v["files"].as_u64()), (StatusCode::OK, Some(2)), "{v}");

    // Not theirs, by id, by folder, through another share.
    for f in [secret, loose, trashed, other_folder, folder + 10_000] {
        for route in ["details", "text", "preview.pdf", "preview.jpg", "video.mp4", "thumb", "content"] {
            let (s, _, _) = e.send(Some(&guest), "GET", &format!("{base}/{route}?file={f}"), &[], Body::empty()).await;
            assert!(s == StatusCode::NOT_FOUND || s == StatusCode::BAD_REQUEST, "{route} {f}: {s}");
            assert_ne!(s, StatusCode::OK);
        }
        let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/items?folder={f}"), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "items of {f}");
        let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/zip?files={f}&check=1"), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "zip of {f}");
        let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/zip?files={inside},{f}&check=1"), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "zip with {f}");
        let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/zip?folder={f}&check=1"), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "zip of folder {f}");
    }
    for route in ["items", "details?file=1", "text?file=1", "search?q=invoice", "filters", "zip", "preview.pdf?file=1", "thumb?file=1"] {
        let (s, _) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{other_share}/{route}"), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "another guest's share: {route}");
    }

    // Taken back: nothing of it answers any more.
    let (s, _) = e.json(Some(&e.alice), "DELETE", &format!("/api/files/shares/{share}"), None).await;
    assert!(s.is_success());
    for route in ["items", &format!("details?file={inside}"), &format!("text?file={inside}"), "search?q=invoice", "filters", "zip?check=1", &format!("thumb?file={inside}")] {
        let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/{route}"), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "a share taken back: {route}");
    }
}

/// A document's page count goes out with the owner's list and the
/// recipient's items, search and details; nothing for one not counted.
#[tokio::test]
async fn page_counts_go_with_the_lists() {
    let e = env(|_| {}).await;
    let folder = e.folder("Letters").await;
    let counted = e.upload(Some(folder), "letter-long.pdf", b"%PDF-1.4 long letter").await;
    let other = e.upload(Some(folder), "letter-short.pdf", b"%PDF-1.4 short letter").await;
    let alice = e.alice_hash.clone();
    crate::db::pool::with_user_db(&e.services.db_pool_manager, &alice, move |c| {
        let sha: String = c
            .query_row("SELECT v.sha256 FROM files f JOIN file_versions v ON v.id = f.current_version_id WHERE f.id = ?1", [counted], |r| r.get(0))
            .map_err(crate::db::DbError::from)?;
        crate::files::db::set_pages(c, &sha, 12).map_err(|e| format!("{e:?}"))
    })
    .await
    .unwrap();
    let (_, v) = e.json(Some(&e.alice), "GET", &format!("/api/files?parent={folder}"), None).await;
    let pages = |v: &serde_json::Value, id: i64| v["items"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap().get("pages").cloned();
    assert_eq!(pages(&v, counted), Some(json!(12)), "{v}");
    assert_eq!(pages(&v, other), None);

    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let base = format!("/api/files/shared-with-me/{}", v["items"][0]["id"].as_str().unwrap());
    let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/items"), None).await;
    assert_eq!((pages(&v, counted), pages(&v, other)), (Some(json!(12)), None), "{v}");
    let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/search?q=letter"), None).await;
    assert_eq!(pages(&v, counted), Some(json!(12)), "{v}");
    let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/details?file={counted}"), None).await;
    assert_eq!(v["item"]["pages"], 12, "{v}");
}

/// The grid's thumbnails, the previews and the zip as the web app asks for
/// them: a link (`apiLinkUrl`) with the cookie and `account_id` in the
/// query, no headers. A PDF's thumbnail is its first page as a JPEG, a
/// picture's a picture; never the 400 an unknown `account_id` was.
#[tokio::test]
async fn links_with_the_account_in_the_query_reach_thumbnails_previews_and_zips() {
    let jpeg = crate::files::thumbs::test_support::fake_worker();
    let e = env(|_| {}).await;
    let folder = e.folder("Receipts").await;
    let pdf = e.upload(Some(folder), "receipt.pdf", &crate::ocr::pdf_thumb::tests::fixture("page.pdf")).await;
    let mut png = Vec::new();
    image::RgbImage::from_pixel(40, 20, image::Rgb([20, 120, 200])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let photo = e.upload(Some(folder), "photo.png", &png).await;
    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let base = format!("/api/files/shared-with-me/{}", v["items"][0]["id"].as_str().unwrap());
    let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/items"), None).await;
    let etag = |id: i64| v["items"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap()["etag"].as_str().unwrap().to_string();
    // A link: only the cookies, the account in the query.
    let link = |path: &str| {
        let req = Request::builder().method("GET").uri(format!("{path}{}account_id={}", if path.contains('?') { "&" } else { "?" }, guest.1));
        let cookie = headers_of(&guest).into_iter().find(|(n, _)| *n == "cookie").unwrap().1;
        let app = e.app.clone();
        async move {
            let res = app.oneshot(req.header("cookie", cookie).body(Body::empty()).unwrap()).await.unwrap();
            let (s, h) = (res.status(), res.headers().clone());
            (s, h, res.into_body().collect().await.unwrap().to_bytes().to_vec())
        }
    };

    let (s, h, b) = link(&format!("{base}/thumb?file={pdf}&v={}", etag(pdf))).await;
    // PDF pages come from the worker in every build (`render::available` is about HEIC).
    assert_eq!((s, h["content-type"].to_str().unwrap()), (StatusCode::OK, "image/jpeg"), "{}", String::from_utf8_lossy(&b));
    assert_eq!(b, jpeg, "the first page");
    assert!(h["cache-control"].to_str().unwrap().contains("immutable"), "the list's etag: kept for good");
    let (s, h, b) = link(&format!("{base}/thumb?file={photo}&v={}", etag(photo))).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    assert!(h["content-type"].to_str().unwrap().starts_with("image/"), "{h:?}");
    assert!(image::load_from_memory(&b).is_ok(), "a picture");

    // The other links of the page: the preview, the file, the zips.
    // (No office converter in these tests: past the query, to the handler's own answer.)
    let (s, _, b) = link(&format!("{base}/preview.pdf?file={pdf}")).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{}", String::from_utf8_lossy(&b));
    assert!(String::from_utf8_lossy(&b).contains("Office previews are not enabled"));
    let (s, _, _) = link(&format!("{base}/content?file={pdf}&view=1")).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, b) = link(&format!("{base}/zip")).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    assert_eq!(zip_names(&b), ["Receipts/photo.png", "Receipts/receipt.pdf"]);
    let (s, _, b) = link(&format!("{base}/zip?files={photo}")).await;
    assert_eq!((s, zip_names(&b)), (StatusCode::OK, vec!["photo.png".to_string()]));
    // Still only known fields.
    let (s, _, _) = link(&format!("{base}/thumb?file={pdf}&version=1")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "no older versions");
}

/// Per share, the owner turns the document fields off: listing, details,
/// search and its filters leave them out and refuse to filter on them.
#[tokio::test]
async fn the_owner_can_hide_the_document_fields_of_a_share() {
    let e = env(|_| {}).await;
    let folder = e.folder("Ledger").await;
    let file = e.upload(Some(folder), "bill.txt", b"a bill").await;
    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let share = v["items"][0]["id"].as_str().unwrap().to_string();
    let base = format!("/api/files/shared-with-me/{share}");
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    assert_eq!(v["people"][0]["shares"][0]["show_fields"], true, "on by default");

    // Only the owner, never the guest or another user.
    for who in [&guest, &e.bob] {
        let (s, _) = e.json(Some(who), "PUT", &format!("/api/files/shares/{share}/fields"), Some(json!({ "show": false }))).await;
        assert!(s == StatusCode::NOT_FOUND || s == StatusCode::FORBIDDEN, "{s}");
    }
    let (s, v) = e.json(Some(&e.alice), "PUT", &format!("/api/files/shares/{share}/fields"), Some(json!({ "show": false }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    assert_eq!(v["people"][0]["shares"][0]["show_fields"], false);
    // The switch is not one of the tags they may set.
    assert_eq!(v["people"][0]["shares"][0]["tag_ids"], json!([]));
    let (s, _) = e.json(Some(&guest), "PUT", &format!("{base}/tags/{}?file={file}", ext::FIELDS_HIDDEN), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/items"), None).await;
    assert_eq!(v["fields"], false);
    assert!(v["items"][0]["document"].is_null(), "{v}");
    let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/details?file={file}"), None).await;
    assert_eq!((v["fields_shown"].as_bool(), v["fields"].as_array().map(Vec::len)), (Some(false), Some(0)), "{v}");
    assert!(v["item"]["document"].is_null());
    let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/filters"), None).await;
    assert_eq!((v["fields"].as_bool(), v["correspondents"].as_array().map(Vec::len)), (Some(false), Some(0)));
    let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/search?correspondent=Acme"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "no filtering on hidden fields");
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/search?q=bill&sort=date"), None).await;
    assert_eq!((s, v["fields"].as_bool()), (StatusCode::OK, Some(false)), "{v}");

    // On again.
    assert_eq!(e.json(Some(&e.alice), "PUT", &format!("/api/files/shares/{share}/fields"), Some(json!({ "show": true }))).await.0, StatusCode::OK);
    let (_, v) = e.json(Some(&guest), "GET", &format!("{base}/items"), None).await;
    assert_eq!(v["fields"], true);
}

/// Their signed-in browsers: only their own, one signed out by id, all the
/// others at once (this one goes on with a new session).
#[tokio::test]
async fn a_guest_sees_and_ends_only_their_own_sessions() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.txt", b"x").await;
    let id = e.invite(file).await;
    let first = e.onboard(&id).await;
    let (_, v, h) = e.login(PASSWORD, "10.6.0.1").await;
    let second = auth_from(&h, &v);
    let (_, v, h) = e.login(PASSWORD, "10.6.0.2").await;
    let third = auth_from(&h, &v);

    let (s, v, _) = e.json_h(Some(&second), "GET", "/api/external/sessions", None, &[("user-agent", "Mozilla/5.0 (X11; Linux x86_64) Firefox/140.0".into())]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let list = v["sessions"].as_array().unwrap();
    assert_eq!(list.len(), 3, "{v}");
    assert_eq!(list.iter().filter(|s| s["current"] == true).count(), 1);
    assert_eq!(list[0]["current"], true, "this one first");
    assert!(list[0]["user_agent"].as_str().unwrap().contains("Firefox"), "{v}");
    let current = list[0]["id"].as_str().unwrap().to_string();

    // Not for a mailbox user; no other person's ids; not this one.
    let (s, v) = e.json(Some(&e.alice), "GET", "/api/external/sessions", None).await;
    assert_eq!((s, code(&v)), (StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED));
    let alice_session = e.services.store.user_sessions(&e.alice_hash).into_iter().next().unwrap().id;
    let (s, _) = e.json(Some(&second), "DELETE", &format!("/api/external/sessions/{alice_session}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(e.json(Some(&e.alice), "GET", "/api/files", None).await.0, StatusCode::OK, "Alice is still signed in");
    let (s, _) = e.json(Some(&second), "DELETE", &format!("/api/external/sessions/{current}"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // One other, by id.
    let (_, v) = e.json(Some(&first), "GET", "/api/external/sessions", None).await;
    let first_id = v["sessions"][0]["id"].as_str().unwrap().to_string();
    let (s, _) = e.json(Some(&second), "DELETE", &format!("/api/external/sessions/{first_id}"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(e.json(Some(&first), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(e.json(Some(&third), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::OK);

    // Every other: the third ends, this browser goes on with its new session.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let (s, v, h) = e.json_h(Some(&second), "POST", "/api/external/sessions/sign-out-others", Some(json!({})), &[]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let renewed = auth_from(&h, &v);
    assert_eq!(e.json(Some(&third), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(e.json(Some(&renewed), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::OK);
    let (_, v) = e.json(Some(&renewed), "GET", "/api/external/sessions", None).await;
    assert_eq!(v["sessions"].as_array().unwrap().len(), 1, "{v}");
    // The password still works.
    assert_eq!(e.login(PASSWORD, "10.6.0.3").await.0, StatusCode::CREATED);
}

// ---------------------------------------------------------------------------
// Their own listener (FILES_EXTERNAL_BIND)
// ---------------------------------------------------------------------------

const EXT_URL: &str = "https://files.example.com";

fn with_listener(c: &mut AppConfig) {
    c.files_external_bind = Some("127.0.0.1:3012".into());
    c.files_external_url = Some(format!("{EXT_URL}/"));
}

/// The cookies the listener set, by the names the browser keeps (`__Host-`
/// in front when Secure, which these tests' https origin makes them).
fn ext_auth_from(h: &axum::http::HeaderMap, body: &serde_json::Value) -> Auth {
    let (mut browser, mut token) = (String::new(), String::new());
    let account = body["account"]["id"].as_str().unwrap().to_string();
    for c in h.get_all("set-cookie") {
        let c = c.to_str().unwrap();
        assert!(c.starts_with("__Host-ext_") && c.contains("; Secure") && c.contains("Path=/"), "{c}");
        let first = c.split(';').next().unwrap().trim_start_matches("__Host-").to_string();
        if let Some(v) = first.strip_prefix("ext_rav_browser=") {
            browser = v.to_string();
        } else if let Some(v) = first.strip_prefix(&format!("ext_rav_session_{account}=")) {
            token = v.to_string();
        }
    }
    (browser, account, token)
}

fn ext_headers(a: &Auth) -> Vec<(&'static str, String)> {
    vec![("cookie", format!("__Host-ext_rav_browser={}; __Host-ext_rav_session_{}={}", a.0, a.1, a.2)), ("x-active-account", a.1.clone())]
}

impl Env {
    /// A request to the listener of people outside Rave (a router of its own
    /// each time: its sign-in limit is not what these tests are about).
    async fn ext(&self, headers: Vec<(&'static str, String)>, method: &str, uri: &str, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value, axum::http::HeaderMap) {
        self.ext_on(&self.ext_router(), headers, method, uri, body).await
    }

    /// Their listener's router (a new one: rate limits not shared with
    /// earlier requests).
    fn ext_router(&self) -> Router {
        create_external_router(self.services.clone()).layer(axum::Extension(self.slow.clone()))
    }

    /// [`Env::ext`] through `app`, for a test sending many requests (a
    /// router takes long to build in a debug build).
    async fn ext_on(&self, app: &Router, headers: Vec<(&'static str, String)>, method: &str, uri: &str, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value, axum::http::HeaderMap) {
        let mut req = Request::builder().method(method).uri(uri).header("x-requested-with", "XMLHttpRequest").header("content-type", "application/json");
        for (n, v) in headers {
            req = req.header(n, v);
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let (s, h) = (res.status(), res.headers().clone());
        let b = res.into_body().collect().await.unwrap().to_bytes();
        (s, serde_json::from_slice(&b).unwrap_or(serde_json::Value::Null), h)
    }

    async fn ext_onboard(&self, id: &str) -> Auth {
        let token = self.link_for(id).await;
        let (s, v, h) = self.ext(vec![], "POST", "/api/auth/external/onboard", Some(json!({ "token": token, "password": PASSWORD }))).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        ext_auth_from(&h, &v)
    }
}

#[tokio::test]
async fn the_listener_has_only_their_routes() {
    let e = env(with_listener).await;
    let app = e.ext_router();
    let table = include_str!("route_table.txt");
    let (mut absent, mut served) = (0, 0);
    for line in table.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let line = line.strip_prefix('[').and_then(|r| r.split_once("] ")).map_or(line, |(_, rest)| rest);
        let head = line.split(" | ").next().unwrap();
        let (method, path) = head.split_once(' ').unwrap();
        let method = if method == "ANY" { "GET" } else { method };
        let uri: String = path
            .split('/')
            .map(|s| if s.starts_with('{') { format!("p-{}", s.trim_matches(|c| c == '{' || c == '}' || c == '*')) } else { s.to_string() })
            .collect::<Vec<_>>()
            .join("/");
        let m = axum::http::Method::from_bytes(method.as_bytes()).unwrap();
        let (s, v, _) = e.ext_on(&app, vec![], method, &uri, Some(json!({}))).await;
        if crate::auth::external_scope::on_listener(&m, path) {
            served += 1;
            assert_ne!(s, StatusCode::NOT_FOUND, "{method} {path} is theirs: {v}");
        } else if path.starts_with("/guest") {
            served += 1;
        } else {
            absent += 1;
            assert_eq!(s, StatusCode::NOT_FOUND, "{method} {path} must be absent on their listener");
            assert!(v.is_null(), "{method} {path}: no route answered ({v})");
        }
    }
    assert_eq!(served, crate::auth::external_scope::ALLOWED.len() + crate::auth::external_scope::LISTENER_PUBLIC.len() + 2);
    assert!(absent > 300, "{absent}");
    // Pages of the app are not there either; the root goes to their page.
    assert_eq!(e.ext(vec![], "GET", "/mail", None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(e.ext(vec![], "GET", "/sw.js", None).await.0, StatusCode::NOT_FOUND);
    let (s, _, h) = e.ext(vec![], "GET", "/", None).await;
    assert_eq!((s, h.get("location").unwrap().to_str().unwrap()), (StatusCode::SEE_OTHER, "/guest"));
    // Health says no more than that they can sign in there.
    let (_, v, _) = e.ext(vec![], "GET", "/api/health", None).await;
    let caps: Vec<&str> = v["capabilities"].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
    assert_eq!(caps[..2], ["files_external", "files_external_signin"]);
    assert!(caps[2..].iter().all(|c| crate::routes::health::LISTENER_PREVIEWS.contains(c)), "only which previews it can show: {caps:?}");
}

#[tokio::test]
async fn the_listener_keeps_its_sessions_and_sign_in_apart() {
    let e = env(with_listener).await;
    let file = e.upload(None, "ledger.pdf", b"%PDF ledger").await;
    let id = e.invite(file).await;
    // The links in the mails point at their listener.
    assert_eq!(crate::routes::files_external::public_base(&e.services).as_deref(), Some(EXT_URL));

    // A mailbox user cannot sign in there: no mailbox sign-in route, and
    // their address is refused by the external one.
    assert_eq!(e.ext(vec![], "POST", "/api/auth/login", Some(json!({ "email": ALICE, "password": "pw" }))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(e.ext(vec![], "POST", "/api/auth/external/login", Some(json!({ "email": ALICE, "password": "pw" }))).await.0, StatusCode::UNAUTHORIZED);
    // Nor does Alice's session work there (its cookies are not read).
    let alice_there: Vec<_> = headers_of(&e.alice);
    assert_eq!(e.ext(alice_there, "GET", "/api/files/shared-with-me", None).await.0, StatusCode::UNAUTHORIZED);

    // On the main listener people outside Rave do not sign in (only there).
    let token = e.link_for(&id).await;
    let (s, v) = e.json(None, "POST", "/api/auth/external/onboard", Some(json!({ "token": token, "password": PASSWORD }))).await;
    assert_eq!((s, code(&v)), (StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED));
    let guest = e.ext_onboard(&id).await;
    assert_eq!(e.ext(ext_headers(&guest), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::OK);
    let (s, v) = e.json(None, "POST", "/api/auth/external/login", Some(json!({ "email": GUEST, "password": PASSWORD }))).await;
    assert_eq!((s, code(&v)), (StatusCode::FORBIDDEN, codes::EXTERNAL_NOT_ALLOWED));

    // Their session is not taken on the main listener, by any cookie names.
    assert_eq!(e.json_h(None, "GET", "/api/files/shared-with-me", None, &ext_headers(&guest)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::UNAUTHORIZED);
    // ... and still works where it belongs.
    assert_eq!(e.ext(ext_headers(&guest), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::OK);
    // Everything else is absent there, signed in or not.
    assert_eq!(e.ext(ext_headers(&guest), "GET", "/api/files", None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_session_ends_after_its_longest_time() {
    let e = env(|c| c.files_external_max_hours = 0).await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;
    let guest = e.onboard(&id).await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let (s, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{v}");
}

#[tokio::test]
async fn downloads_are_in_the_owners_log() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "invoice.pdf", b"%PDF invoice").await;
    let id = e.invite(file).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let share = v["items"][0]["id"].as_str().unwrap().to_string();
    let (s, _, body) = e.send(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/content"), &[], Body::empty()).await;
    assert_eq!((s, body.as_slice()), (StatusCode::OK, b"%PDF invoice".as_slice()));
    // A ranged request that goes on is the same download.
    e.send(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/content"), &[("range", "bytes=5-".into())], Body::empty()).await;
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    let downloads: Vec<_> = v["people"][0]["activity"].as_array().unwrap().iter().filter(|a| a["event"] == "external_download").collect();
    assert_eq!(downloads.len(), 1, "{v}");
    assert!(downloads[0]["detail"].as_str().unwrap().contains("\"invoice.pdf\""));

    // Ranges that take the file from its first byte are downloads too (a
    // suffix as long as the file, the start spelled another way), but the
    // same file by the same person is noted once in the window.
    let mut served = vec![];
    for range in ["bytes=-12", "bytes=00-", "bytes=0-3", "bytes=99-"] {
        let (s, _, body) = e.send(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}/content"), &[("range", range.into())], Body::empty()).await;
        if s.is_success() {
            assert!(body.starts_with(b"%PDF"), "{range}: {s}");
            served.push(range);
        }
    }
    assert!(served.contains(&"bytes=-12") && served.contains(&"bytes=0-3"), "{served:?}");
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    let n = v["people"][0]["activity"].as_array().unwrap().iter().filter(|a| a["event"] == "external_download").count();
    assert_eq!(n, 1, "the same file again within the window is not noted again ({served:?}): {v}");
}

/// The file itself is a download whatever the request says (`view=1` is
/// only the page's), noted once a while; its text and previews are views;
/// thumbnails are not noted.
#[tokio::test]
async fn whole_files_are_downloads_and_text_and_previews_views() {
    let e = env(|_| {}).await;
    let folder = e.folder("Shared").await;
    let file = e.upload(Some(folder), "notes.txt", b"meeting notes").await;
    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let share = v["items"][0]["id"].as_str().unwrap().to_string();
    let base = format!("/api/files/shared-with-me/{share}");
    let events = |v: &serde_json::Value, kind: &str| v["people"][0]["activity"].as_array().unwrap().iter().filter(|a| a["event"] == kind).count();

    for _ in 0..2 {
        let (s, _, body) = e.send(Some(&guest), "GET", &format!("{base}/content?file={file}&view=1"), &[], Body::empty()).await;
        assert_eq!((s, body.as_slice()), (StatusCode::OK, b"meeting notes".as_slice()));
    }
    for _ in 0..2 {
        let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/text?file={file}"), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    e.send(Some(&guest), "GET", &format!("{base}/thumb?file={file}"), &[], Body::empty()).await;
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    assert_eq!(events(&v, "external_download"), 1, "the whole file, view=1 or not, once in the window: {v}");
    assert_eq!(events(&v, "external_preview"), 1, "the text twice: one view: {v}");
}

#[test]
fn only_a_range_from_past_the_first_byte_continues_a_download() {
    use crate::routes::files_share::continues_download;
    let h = |s: &'static str| axum::http::HeaderValue::from_static(s);
    for yes in ["bytes=5-", "bytes=1-9", " bytes=100-200 "] {
        assert!(continues_download(Some(&h(yes))), "{yes}");
    }
    for no in ["bytes=0-", "bytes=00-", "bytes=-5", "bytes=5-6,0-4", "bytes=x-", "items=5-", "bytes=5"] {
        assert!(!continues_download(Some(&h(no))), "{no}");
    }
    assert!(!continues_download(None));
}

#[tokio::test]
async fn the_listeners_cookies_are_host_only_when_secure() {
    // https (the tests' origin): `__Host-ext_…`, as checked by ext_onboard.
    let e = env(with_listener).await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;
    let guest = e.ext_onboard(&id).await;
    assert_eq!(e.ext(ext_headers(&guest), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::OK);
    // The cookie without `__Host-` (as a browser that kept an older one has
    // it) still reads.
    let plain = vec![("cookie", format!("ext_rav_browser={}; ext_rav_session_{}={}", guest.0, guest.1, guest.2)), ("x-active-account", guest.1.clone())];
    assert_eq!(e.ext(plain, "GET", "/api/files/shared-with-me", None).await.0, StatusCode::OK);

    // Plain http (COOKIE_SECURE=false): no Secure, so no `__Host-`.
    let e = env(|c| {
        with_listener(c);
        c.cookie_secure = "false".into();
        c.webauthn_rp_origin = Some("http://mail.example.com".into());
    })
    .await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;
    let token = e.link_for(&id).await;
    let (s, v, h) = e.ext(vec![], "POST", "/api/auth/external/onboard", Some(json!({ "token": token, "password": PASSWORD }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let account = v["account"]["id"].as_str().unwrap().to_string();
    let names: Vec<String> = h.get_all("set-cookie").iter().map(|c| c.to_str().unwrap().split('=').next().unwrap().to_string()).collect();
    assert_eq!(names, vec!["ext_rav_browser".to_string(), format!("ext_rav_session_{account}")]);
}

#[tokio::test]
async fn no_turn_for_a_password_check_is_a_503_that_counts_nothing() {
    use crate::files::password_checks::PasswordChecks;
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;
    let guest = e.onboard(&id).await;
    let busy = Arc::new(PasswordChecks::new(0, std::time::Duration::from_millis(10)));
    let send = |uri: &str, body: serde_json::Value, who: Option<&Auth>| {
        let mut req = Request::builder().method("POST").uri(uri).header("x-requested-with", "XMLHttpRequest").header("content-type", "application/json");
        for (n, v) in who.map(headers_of).unwrap_or_default() {
            req = req.header(n, v);
        }
        let app = create_router(e.services.clone()).layer(axum::Extension(busy.clone())).layer(axum::Extension(e.slow.clone()));
        app.oneshot(req.body(Body::from(body.to_string())).unwrap())
    };
    for (uri, body, who) in [
        ("/api/auth/external/login", json!({ "email": GUEST, "password": "wrong password" }), None),
        ("/api/auth/external/onboard", json!({ "token": e.link_for(&id).await, "password": PASSWORD }), None),
        ("/api/external/password", json!({ "current_password": "wrong password", "new_password": "another long one" }), Some(&guest)),
    ] {
        let res = send(uri, body, who).await.unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE, "{uri}");
        assert_eq!(res.headers()["retry-after"], "2", "{uri}");
        let v: serde_json::Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(code(&v), codes::EXTERNAL_BUSY, "{uri}");
    }
    // Not counted as wrong passwords, and the link still works.
    let n: i64 = e.server(|c| c.query_row("SELECT COUNT(*) FROM external_user_lockouts", [], |r| r.get(0)).map_err(crate::db::DbError::from)).await;
    assert_eq!(n, 0);
    assert_eq!(e.slow.delay(GUEST, std::time::Instant::now() + std::time::Duration::from_secs(1)), std::time::Duration::ZERO);
}

#[tokio::test]
async fn a_wrong_password_for_an_unknown_address_is_counted_like_any_other() {
    let e = env(|_| {}).await;
    let (s, _, _) = e.json_h(None, "POST", "/api/auth/external/login", Some(json!({ "email": "nobody@outside.example", "password": "wrong password" })), &[("x-test-ip", "10.9.0.1".into())]).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let n: i64 = e
        .server(|c| {
            c.query_row("SELECT failed_count FROM external_user_lockouts WHERE user_id = ?1 AND source = '10.9.0.1'", [ext::UNKNOWN_ACCOUNT], |r| r.get(0))
                .map_err(crate::db::DbError::from)
        })
        .await;
    assert_eq!(n, 1, "the same database work as a wrong password for an account");
}

#[tokio::test]
async fn wrong_passwords_from_anywhere_slow_an_address_down_until_a_sign_in() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;
    e.onboard(&id).await;
    let now = std::time::Instant::now;
    for i in 0..crate::routes::files_external::FREE_FAILURES {
        assert_eq!(e.login("wrong password", &format!("10.8.0.{i}")).await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(e.slow.delay(GUEST, now()), std::time::Duration::ZERO, "the first few are free");
    assert_eq!(e.login("wrong password", "10.8.1.1").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(e.slow.delay(GUEST, now()), crate::routes::files_external::SLOWDOWN_STEP, "counted across sources");
    // An unknown address is slowed down the same way.
    for i in 0..=crate::routes::files_external::FREE_FAILURES {
        let body = json!({ "email": "nobody@outside.example", "password": "wrong password" });
        e.json_h(None, "POST", "/api/auth/external/login", Some(body), &[("x-test-ip", format!("10.8.2.{i}"))]).await;
    }
    assert_eq!(e.slow.delay("nobody@outside.example", now()), crate::routes::files_external::SLOWDOWN_STEP);
    // A sign-in (after its wait) starts it over; it never locks.
    let started = now();
    assert_eq!(e.login(PASSWORD, "10.8.1.2").await.0, StatusCode::CREATED);
    assert!(started.elapsed() >= crate::routes::files_external::SLOWDOWN_STEP, "the sign-in waited");
    assert_eq!(e.slow.delay(GUEST, now()), std::time::Duration::ZERO);
}

#[test]
fn the_slowdown_grows_to_its_cap_and_is_forgotten() {
    use crate::routes::files_external::{FREE_FAILURES, SLOWDOWN_FORGET, SLOWDOWN_MAX, SLOWDOWN_STEP, Slowdown};
    let s = Slowdown::default();
    let t = std::time::Instant::now();
    for _ in 0..FREE_FAILURES + 2 {
        s.failed("a@example.net", t);
    }
    assert_eq!(s.delay("a@example.net", t), SLOWDOWN_STEP * 2);
    assert_eq!(s.delay("b@example.net", t), std::time::Duration::ZERO, "per address");
    for _ in 0..50 {
        s.failed("a@example.net", t);
    }
    assert_eq!(s.delay("a@example.net", t), SLOWDOWN_MAX);
    assert_eq!(s.delay("a@example.net", t + SLOWDOWN_FORGET), std::time::Duration::ZERO, "forgotten after a quiet while");
    s.failed("a@example.net", t + SLOWDOWN_FORGET);
    assert_eq!(s.delay("a@example.net", t + SLOWDOWN_FORGET), std::time::Duration::ZERO, "counting starts over");
    s.succeeded("a@example.net");
    assert_eq!(s.delay("a@example.net", t), std::time::Duration::ZERO);
}

#[tokio::test]
async fn a_guest_whose_inviters_accounts_are_all_disabled_cannot_sign_in() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;
    let guest = e.onboard(&id).await;
    let alice = e.alice_hash.clone();
    e.server(move |c| c.execute("UPDATE users SET disabled_at = 1 WHERE user_hash = ?1", [alice]).map(|_| ()).map_err(crate::db::DbError::from)).await;
    assert_eq!(e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await.0, StatusCode::UNAUTHORIZED, "the session ends");
    let (s, v, _) = e.login(PASSWORD, "10.7.0.1").await;
    let (_, wrong, _) = e.login("wrong password", "10.7.0.2").await;
    assert_eq!((s, &v), (StatusCode::UNAUTHORIZED, &wrong), "the same 401 as a wrong password");
    let alice = e.alice_hash.clone();
    e.server(move |c| c.execute("UPDATE users SET disabled_at = NULL WHERE user_hash = ?1", [alice]).map(|_| ()).map_err(crate::db::DbError::from)).await;
    assert_eq!(e.login(PASSWORD, "10.7.0.1").await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn the_link_is_sent_again_only_a_few_times_a_while() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;
    let uri = format!("/api/files/external-people/{id}/resend");
    for _ in 0..crate::routes::files_external::MAX_RESENDS {
        // No mail server in the tests: tried, and said so.
        let (s, v) = e.json(Some(&e.alice), "POST", &uri, None).await;
        assert_eq!((s, code(&v)), (StatusCode::BAD_GATEWAY, codes::EXTERNAL_NO_SENDER));
    }
    let (s, v, h) = e.json_h(Some(&e.alice), "POST", &uri, None, &[]).await;
    assert_eq!((s, code(&v)), (StatusCode::TOO_MANY_REQUESTS, codes::EXTERNAL_RESEND_LIMIT));
    let wait: i64 = h["retry-after"].to_str().unwrap().parse().unwrap();
    assert!(wait > 0 && wait <= crate::routes::files_external::RESEND_WINDOW_SECS, "{wait}");
}

#[tokio::test]
async fn another_inviter_sees_only_what_happened_since_they_invited() {
    let e = env(|_| {}).await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;
    e.onboard(&id).await;
    // All of that was a while ago.
    let i = id.clone();
    e.server(move |c| {
        c.execute(
            "UPDATE external_users SET created_at = created_at - 100, password_set_at = password_set_at - 100, last_login_at = last_login_at - 100 WHERE id = ?1",
            [&i],
        )
        .and_then(|_| c.execute("UPDATE external_user_inviters SET created_at = created_at - 100 WHERE user_id = ?1", [&i]))
        .map(|_| ())
        .map_err(crate::db::DbError::from)
    })
    .await;
    let bob_file = {
        let (status, v) = e.json(Some(&e.bob), "POST", "/api/files/folders", Some(json!({ "name": "Bob's" }))).await;
        assert!(status.is_success(), "{v}");
        v["id"].as_i64().unwrap()
    };
    let (s, v) = e.json(Some(&e.bob), "POST", &format!("/api/files/{bob_file}/external-shares"), Some(json!({ "name": "Bob's name for them", "email": GUEST }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let p = &v["person"];
    assert_eq!(p["name"], GUEST, "Alice's name for them is not shown: {p}");
    assert_eq!(p["status"], "invited", "nor that they have a password: {p}");
    assert!(p["last_login_at"].is_null() && p["invite_expires_at"].is_null(), "{p}");
    assert_eq!(p["shares"].as_array().unwrap().len(), 1, "only Bob's share");
    // Alice still sees her own.
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/external-people", None).await;
    assert_eq!((v["people"][0]["name"].as_str(), v["people"][0]["status"].as_str()), (Some("Book Keeper"), Some("active")));
    // Once they sign in (and so see Bob's share too), Bob sees that.
    assert_eq!(e.login(PASSWORD, "10.6.0.1").await.0, StatusCode::CREATED);
    let (_, v) = e.json(Some(&e.bob), "GET", "/api/files/external-people", None).await;
    let p = &v["people"][0];
    assert_eq!(p["status"], "active", "{p}");
    assert!(p["last_login_at"].is_i64(), "{p}");
}

/// The inviter's mail goes out as their own mail does: without SMTP_HOST (the
/// default stack) and with no route for the login address, through the
/// default identity's Send through and from its address; nothing to send
/// through is said, not hidden.
#[tokio::test]
async fn mails_go_through_the_default_identity_without_smtp_host() {
    let smtp = Arc::new(MockSmtpClient::new());
    let e = env_smtp(
        |c| {
            c.smtp_host = None;
            c.identity_smtp_enabled = true;
            c.fetch_allow_private_hosts = true;
        },
        smtp.clone(),
    )
    .await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;

    // Nothing to send through: shared, the reason given, no link made.
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{file}/external-shares"), Some(json!({ "name": "Book Keeper", "email": GUEST }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!((v["sent"].as_bool(), v["mailError"]["code"].as_str()), (Some(false), Some(codes::EXTERNAL_NO_SENDER)), "{v}");
    assert!(v["person"]["invite_expires_at"].is_null(), "no link that nobody got: {v}");
    let id = v["person"]["id"].as_str().unwrap().to_string();
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/resend"), None).await;
    assert_eq!((s, code(&v)), (StatusCode::BAD_GATEWAY, codes::EXTERNAL_NO_SENDER));
    assert_eq!(smtp.sent_count(), 0);

    // With a default identity that sends through a server of its own.
    seed_relay_identity(&e.t.data, &e.alice_hash, "alice@sales.example.com", "Alice Sales");
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/resend"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["invite_expires_at"].as_i64().is_some(), "{v}");
    let m = smtp.last_sent().unwrap();
    assert_eq!((m.from.as_str(), m.reply_to.as_deref(), m.to.clone()), ("\"Alice Sales\" <alice@sales.example.com>", Some("alice@sales.example.com"), vec![GUEST.to_string()]));
    assert_eq!(m.subject, "alice@sales.example.com shared files with you");
    assert!(m.text_body.contains("alice@sales.example.com has invited you") && m.text_body.contains("https://mail.example.com/guest#invite="), "{}", m.text_body);
    let used = smtp.used.lock().unwrap().clone();
    assert_eq!(used, vec![("relay.example.com".to_string(), 587, "alice@sales.example.com".to_string(), false)]);

    // A note about a second share goes the same way.
    let other = e.upload(None, "b.pdf", b"%PDF b").await;
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{other}/external-shares"), Some(json!({ "name": "Book Keeper", "email": GUEST }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["sent"], true, "{v}");
    assert!(v.get("mailError").is_none(), "{v}");
    assert_eq!(smtp.sent_count(), 2);
    assert_eq!(smtp.last_sent().unwrap().subject, "alice@sales.example.com shared \"b.pdf\" with you");
}

/// With SMTP_HOST set, the configured server and the login address, as
/// before, even when the default identity has a route of its own; a server
/// that refuses is reported with its reason.
#[tokio::test]
async fn mails_use_the_configured_server_when_there_is_one() {
    let smtp = Arc::new(MockSmtpClient::new());
    let e = env_smtp(
        |c| {
            c.smtp_host = Some("smtp.example.com".into());
            c.identity_smtp_enabled = true;
            c.fetch_allow_private_hosts = true;
        },
        smtp.clone(),
    )
    .await;
    seed_relay_identity(&e.t.data, &e.alice_hash, "alice@sales.example.com", "Alice Sales");
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{file}/external-shares"), Some(json!({ "name": "Book Keeper", "email": GUEST }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["sent"], true, "{v}");
    let m = smtp.last_sent().unwrap();
    assert_eq!((m.from.as_str(), m.reply_to.as_deref()), (ALICE, Some(ALICE)));
    assert!(m.text_body.contains(&format!("{ALICE} has shared \"a.pdf\"")), "{}", m.text_body);
    let used = smtp.used.lock().unwrap().clone();
    assert_eq!(used, vec![("smtp.example.com".to_string(), 587, ALICE.to_string(), false)]);

    // The server refusing: shared, and why it was not mailed.
    let failing = Arc::new(MockSmtpClient::new().with_error(SmtpError::Rejected("550 relay denied".into())));
    let e = env_smtp(|c| c.smtp_host = Some("smtp.example.com".into()), failing).await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{file}/external-shares"), Some(json!({ "name": "Book Keeper", "email": GUEST }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!((v["sent"].as_bool(), v["mailError"]["code"].as_str()), (Some(false), Some(codes::EXTERNAL_MAIL_FAILED)), "{v}");
    assert!(v["mailError"]["detail"].as_str().unwrap().contains("550 relay denied"), "{v}");
    let id = v["person"]["id"].as_str().unwrap().to_string();
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/resend"), None).await;
    assert_eq!((s, code(&v)), (StatusCode::BAD_GATEWAY, codes::EXTERNAL_MAIL_FAILED));
    assert!(v["error"]["detail"].as_str().unwrap().contains("550 relay denied"), "{v}");
}

/// A person outside Rave sees who shared as the mail to them came from (the
/// identity's name and address), never the inviter's login: on the
/// onboarding page, in their account and on every share. Shares from before
/// that was kept show the default identity; with nothing at all, the login.
#[tokio::test]
async fn the_person_sees_the_sharer_as_the_mail_came_from() {
    let smtp = Arc::new(MockSmtpClient::new());
    let e = env_smtp(
        |c| {
            c.smtp_host = None;
            c.identity_smtp_enabled = true;
            c.fetch_allow_private_hosts = true;
        },
        smtp.clone(),
    )
    .await;
    let file = e.upload(None, "a.pdf", b"%PDF").await;
    let id = e.invite(file).await;

    // Nothing sent, no identity: the login is all there is.
    assert_eq!(invited_by(&e, e.link_for(&id).await).await, json!([ALICE]));

    // A default identity: a share from before the sender was kept shows it.
    {
        let conn = test_open_db(&e.t.data, &e.alice_hash);
        crate::db::identities::create_identity(
            &conn,
            &crate::db::identities::CreateIdentity { display_name: "Alice Example".into(), email: "alice@example.org".into(), signature_html: String::new(), is_default: true },
        )
        .unwrap();
    }
    assert_eq!(invited_by(&e, e.link_for(&id).await).await, json!(["Alice Example (alice@example.org)"]));

    // The mail goes out from an identity with a route of its own: that name
    // and address is who Alice is to the person from now on, even after
    // another identity becomes the default.
    seed_relay_identity(&e.t.data, &e.alice_hash, "alice@sales.example.com", "Alice Sales");
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/external-people/{id}/resend"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(smtp.last_sent().unwrap().from, "\"Alice Sales\" <alice@sales.example.com>");
    {
        let conn = test_open_db(&e.t.data, &e.alice_hash);
        crate::db::identities::create_identity(
            &conn,
            &crate::db::identities::CreateIdentity { display_name: "Alice Home".into(), email: "alice@home.example.org".into(), signature_html: String::new(), is_default: true },
        )
        .unwrap();
    }
    const WHO: &str = "Alice Sales (alice@sales.example.com)";
    assert_eq!(invited_by(&e, e.link_for(&id).await).await, json!([WHO]));
    let guest = e.onboard(&id).await;
    let (_, me) = e.json(Some(&guest), "GET", "/api/external/me", None).await;
    assert_eq!(me["shared_by"], json!([WHO]));
    let (_, list) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    assert_eq!(list["items"][0]["owner"], WHO);
    let share = list["items"][0]["id"].as_str().unwrap().to_string();
    let (_, one) = e.json(Some(&guest), "GET", &format!("/api/files/shared-with-me/{share}"), None).await;
    assert_eq!(one["owner"], WHO);
    for v in [&me, &list, &one] {
        assert!(!v.to_string().contains(ALICE), "the login never shows: {v}");
    }

    // Users of this server still see the login.
    let (s, v) = e.json(Some(&e.alice), "POST", &format!("/api/files/{file}/shares"), Some(json!({ "login": BOB }))).await;
    assert!(s.is_success(), "{v}");
    let (_, v) = e.json(Some(&e.bob), "GET", "/api/files/shared-with-me", None).await;
    assert_eq!(v["items"][0]["owner"], ALICE);
}

/// Who the onboarding page says invited the person with `token`.
async fn invited_by(e: &Env, token: String) -> serde_json::Value {
    let (s, v) = e.json(None, "POST", "/api/auth/external/invitation", Some(json!({ "token": token }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["invited_by"].clone()
}

/// A share's search finds its own text matches however the owner's other
/// files rank: the index is searched among the share's files only, and
/// nothing of the rest is counted.
#[tokio::test]
async fn a_share_search_finds_its_files_when_unshared_ones_rank_higher() {
    let e = env(|_| {}).await;
    let folder = e.folder("Shared").await;
    let shared = e.upload(Some(folder), "letter.txt", b"A long letter about many things, the garden, the roof, and once the word budget.").await;
    let private = e.folder("Private").await;
    for i in 0..5 {
        e.upload(Some(private), &format!("plan-{i}.txt"), format!("budget budget budget budget {i}").as_bytes()).await;
    }
    let indexer = crate::files::text::Indexer::new(
        e.services.search_engine.clone(),
        e.services.db_pool_manager.clone(),
        e.t.data.clone(),
        e.services.config.files_dir().map(str::to_string),
    );
    indexer.settle(&e.alice_hash, &crate::search::extract::Extractor::new(Some(crate::search::extract::tests::builtin()), None)).await;
    let (_, v) = e.json(Some(&e.alice), "GET", "/api/files/search?q=budget", None).await;
    let owner: Vec<i64> = v["items"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect();
    assert_eq!(owner.len(), 6, "{v}");
    assert_eq!(owner.last(), Some(&shared), "the shared file ranks last for the owner: {v}");

    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let base = format!("/api/files/shared-with-me/{}", v["items"][0]["id"].as_str().unwrap());
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/search?q=budget"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let found: Vec<i64> = v["items"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect();
    assert_eq!((found, v["total"].as_u64()), (vec![shared], Some(1)), "{v}");
}

/// A zip reads the share once: a pick inside another pick is in it once,
/// and folders count towards its limit even without files in them.
#[tokio::test]
async fn zip_picks_inside_others_count_once_and_empty_folders_count_too() {
    let e = env(|_| {}).await;
    let folder = e.folder("Shared").await;
    let top = e.upload(Some(folder), "top.txt", b"top").await;
    let (_, v) = e.json(Some(&e.alice), "POST", "/api/files/folders", Some(json!({ "name": "Sub", "parent_id": folder }))).await;
    let sub = v["id"].as_i64().unwrap();
    let deep = e.upload(Some(sub), "deep.txt", b"deep").await;
    let (_, v) = e.json(Some(&e.alice), "POST", "/api/files/folders", Some(json!({ "name": "Many", "parent_id": folder }))).await;
    let many = v["id"].as_i64().unwrap();
    for i in 0..45 {
        let (s, v) = e.json(Some(&e.alice), "POST", "/api/files/folders", Some(json!({ "name": format!("Empty {i}"), "parent_id": many }))).await;
        assert!(s.is_success(), "{v}");
    }
    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let base = format!("/api/files/shared-with-me/{}", v["items"][0]["id"].as_str().unwrap());

    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/zip?files={sub},{deep},{top}&check=1"), None).await;
    assert_eq!((s, v["files"].as_u64()), (StatusCode::OK, Some(2)), "deep.txt once, in Sub: {v}");
    let (s, _, b) = e.send(Some(&guest), "GET", &format!("{base}/zip?files={deep},{sub},{top}"), &[], Body::empty()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(zip_names(&b), ["Sub/deep.txt", "top.txt"]);

    // 46 folders and no file: past the rows a zip may look at.
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/zip?folder={many}&check=1"), None).await;
    assert_eq!((s, code(&v)), (StatusCode::PAYLOAD_TOO_LARGE, codes::FILES_ZIP_TOO_LARGE), "{v}");
    let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/zip?files={sub},{many}&check=1"), None).await;
    assert_eq!((s, code(&v)), (StatusCode::PAYLOAD_TOO_LARGE, codes::FILES_ZIP_TOO_LARGE), "{v}");
}

/// Search, its filters and zips are limited per session: a burst, then a
/// few a second.
#[tokio::test]
async fn heavy_share_reads_are_limited_per_session() {
    let e = env(|_| {}).await;
    let folder = e.folder("Shared").await;
    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let base = format!("/api/files/shared-with-me/{}", v["items"][0]["id"].as_str().unwrap());
    let mut limited = None;
    for i in 0..100 {
        let (s, v) = e.json(Some(&guest), "GET", &format!("{base}/filters"), None).await;
        if s == StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(code(&v), codes::RATE_LIMITED);
            limited = Some(i);
            break;
        }
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    assert!(limited.is_some_and(|i| i >= 60), "{limited:?}");
    // Listing is not limited.
    let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/items"), None).await;
    assert_eq!(s, StatusCode::OK);
}

/// The payment details found in a file of the share, read-only: only while
/// the share shows document fields, only for the share's files, and never
/// written to the file's fields.
#[tokio::test]
async fn a_guest_sees_payment_details_only_with_the_fields_and_writes_nothing() {
    let e = env(|_| {}).await;
    let folder = e.folder("Bills").await;
    let statement = e.upload(Some(folder), "statement.txt", "Example Energi AB\nAtt betala 250,00 kr\nBankgiro 5050-5056\nOCR 1234567890128\n".as_bytes()).await;
    let letter = e.upload(Some(folder), "letter.txt", "Hej!\nAtt betala 99,00 kr".as_bytes()).await;
    let outside = e.upload(None, "other.txt", "Att betala 10,00 kr".as_bytes()).await;
    let indexer = crate::files::text::Indexer::new(
        e.services.search_engine.clone(),
        e.services.db_pool_manager.clone(),
        e.t.data.clone(),
        e.services.config.files_dir().map(str::to_string),
    );
    indexer.settle(&e.alice_hash, &crate::search::extract::Extractor::new(Some(crate::search::extract::tests::builtin()), None)).await;
    let id = e.invite(folder).await;
    let guest = e.onboard(&id).await;
    let (_, v) = e.json(Some(&guest), "GET", "/api/files/shared-with-me", None).await;
    let share = v["items"][0]["id"].as_str().unwrap().to_string();
    let base = format!("/api/files/shared-with-me/{share}");

    let (s, p) = e.json(Some(&guest), "GET", &format!("{base}/payment?file={statement}"), None).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let roles: Vec<&str> = p["items"].as_array().unwrap().iter().map(|i| i["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["amount", "account", "reference"], "{p}");
    assert_eq!(p["items"][1]["copy"], "5050-5056");
    assert!(p["items"].as_array().unwrap().iter().all(|i| i["saved"] == false && i["other"].is_null()), "nothing about the owner's fields: {p}");
    // A weak find is shown, and stays out of the fields.
    let (s, p) = e.json(Some(&guest), "GET", &format!("{base}/payment?file={letter}"), None).await;
    assert_eq!((s, p["items"][0]["role"].as_str()), (StatusCode::OK, Some("amount")), "{p}");
    let (_, d) = e.json(Some(&e.alice), "GET", &format!("/api/files/{letter}/document"), None).await;
    assert_eq!(d["fields"], json!([]), "{d}");

    // Not the share's, or a folder: not found.
    for f in [outside, folder + 10_000] {
        let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/payment?file={f}"), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{f}");
    }
    let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/payment?file={folder}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "the shared folder itself");

    // The owner hides the fields: gone.
    assert_eq!(e.json(Some(&e.alice), "PUT", &format!("/api/files/shares/{share}/fields"), Some(json!({ "show": false }))).await.0, StatusCode::OK);
    let (s, _) = e.json(Some(&guest), "GET", &format!("{base}/payment?file={statement}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
