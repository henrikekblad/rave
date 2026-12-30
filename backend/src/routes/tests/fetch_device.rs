//! Sign in with Microsoft with a code (`fetch::oauth_device`) through
//! the router, against a fake Microsoft: the code is shown, Rave polls the
//! token endpoint itself (pending, slow_down, declined, expired), saves the
//! account for the user and session that started, and renews it with the
//! public client and no secret.

use super::*;
use crate::fetch::fake::{service, FakeRemote};
use std::collections::VecDeque;
use std::sync::Mutex;

/// A fake login.microsoftonline.com: `/devicecode` answers `device`,
/// `/token` the answers in `token` one after another (the last one again
/// and again). Every request is noted.
struct FakeMicrosoft {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl FakeMicrosoft {
    fn token_requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|r| r.starts_with("POST /token")).cloned().collect()
    }
}

async fn fake_microsoft(device: (u16, String), token: Vec<(u16, String)>) -> FakeMicrosoft {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let token = Arc::new(Mutex::new(VecDeque::from(token)));
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            // The whole request: the headers, then Content-Length bytes of body.
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = sock.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let len = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    if body.len() >= len {
                        break;
                    }
                }
            }
            let request = String::from_utf8_lossy(&buf).to_string();
            log.lock().unwrap().push(request.clone());
            let (status, body) = if request.starts_with("POST /devicecode") {
                device.clone()
            } else {
                let mut answers = token.lock().unwrap();
                if answers.len() > 1 { answers.pop_front().unwrap() } else { answers.front().cloned().unwrap() }
            };
            let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    FakeMicrosoft { url, seen }
}

fn device_code() -> (u16, String) {
    (200, r#"{"device_code":"the-device-code","user_code":"ABCD-EFGH","verification_uri":"https://microsoft.com/devicelogin","expires_in":900,"interval":1,"message":"..."}"#.into())
}

fn pending() -> (u16, String) {
    (400, r#"{"error":"authorization_pending","error_description":"AADSTS70016: OAuth 2.0 device flow error. Authorization is pending."}"#.into())
}

fn error(code: &str) -> (u16, String) {
    (400, format!(r#"{{"error":"{code}","error_description":"..."}}"#))
}

fn tokens(email: &str) -> (u16, String) {
    use base64::Engine;
    let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!(r#"{{"preferred_username":"{email}"}}"#));
    (200, format!(r#"{{"token_type":"Bearer","access_token":"access-1","expires_in":3600,"refresh_token":"refresh-1","id_token":"h.{claims}.s"}}"#))
}

struct Setup {
    _data: TempDir,
    app: axum::Router,
    store: Arc<SessionStore>,
    svc: Arc<crate::fetch::FetchService>,
    pool: Arc<crate::db::pool::DbPoolManager>,
    user: String,
    auth: (String, String, String),
}

impl Setup {
    fn auth(&self) -> (&str, &str, &str) {
        (self.auth.0.as_str(), self.auth.1.as_str(), self.auth.2.as_str())
    }
}

/// A server offering the device sign-in with the fake Microsoft (`ms`;
/// none: not offered), and `email` signed in. Each test has its own user:
/// starting is limited per user.
fn setup(email: &str, ms: Option<&FakeMicrosoft>) -> Setup {
    let data = TempDir::new().unwrap();
    let dir = data.path().to_str().unwrap().to_string();
    let store = test_store();
    let auth = setup_test_account(&store, email);
    let user = crate::auth::user_data::hash_email(email);
    provision_user_db(&dir, &user);
    let pool = test_db_pool_manager(&dir);
    let remote = FakeRemote::new();
    remote.state.lock().unwrap().password = "access-1".into();
    let mut svc = service(Arc::clone(&pool), remote, None);
    if let Some(ms) = ms {
        svc.ms_device = Some(crate::fetch::oauth_device::DeviceClient {
            provider: crate::fetch::oauth::Provider {
                id: "microsoft",
                client_id: "public-id".into(),
                client_secret: String::new(),
                redirect_uri: String::new(),
                auth_url: String::new(),
                token_url: format!("{}/token", ms.url),
                scope: crate::fetch::oauth::MICROSOFT_SCOPE,
                imap_host: "outlook.office365.com",
                imap_port: 993,
            },
            devicecode_url: format!("{}/devicecode", ms.url),
        });
        svc.ms_token_url = format!("{}/token", ms.url);
    }
    svc.device_poll_unit = Duration::from_millis(5);
    let svc = Arc::new(svc);
    let app = create_router(AppServices {
        config: test_config_with_imap("/tmp", &dir),
        store: Arc::clone(&store),
        db_pool_manager: Arc::clone(&pool),
        search_engine: test_search_engine(&dir),
        fetch: Some(Arc::clone(&svc)),
        ..test_services("/tmp")
    });
    Setup { _data: data, app, store, svc, pool, user, auth }
}

async fn call(app: &axum::Router, method: &str, uri: &str, auth: (&str, &str, &str), body: &str) -> (StatusCode, serde_json::Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-requested-with", "XMLHttpRequest")
        .header("content-type", "application/json");
    for (name, value) in auth_headers(auth.0, auth.1, auth.2) {
        req = req.header(name, value);
    }
    let response = app.clone().oneshot(req.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
}

const DEVICE: &str = "/api/fetch-accounts/oauth/microsoft/device";

/// Ask how the sign-in stands until it is no longer pending.
async fn outcome(s: &Setup, auth: (&str, &str, &str)) -> serde_json::Value {
    for _ in 0..500 {
        let (status, body) = call(&s.app, "GET", DEVICE, auth, "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if body["state"] != "pending" {
            return body;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("still pending");
}

#[tokio::test]
async fn a_device_sign_in_adds_the_account_and_renews_without_a_secret() {
    let ms = fake_microsoft(device_code(), vec![pending(), error("slow_down"), pending(), tokens("anna@outlook.example")]).await;
    let s = setup("device-ok@example.com", Some(&ms));

    let (_, list) = call(&s.app, "GET", "/api/fetch-accounts", s.auth(), "").await;
    assert_eq!((&list["oauth"], &list["oauth_device"]), (&serde_json::json!(["microsoft"]), &serde_json::json!(["microsoft"])));
    // Nothing started yet.
    assert_eq!(call(&s.app, "GET", DEVICE, s.auth(), "").await.1["state"], "none");

    let (status, started) = call(&s.app, "POST", DEVICE, s.auth(), r#"{"fetch_spam":true,"send":false}"#).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["state"], "pending");
    assert_eq!((&started["user_code"], &started["verification_uri"]), (&serde_json::json!("ABCD-EFGH"), &serde_json::json!("https://microsoft.com/devicelogin")));
    assert!(!started.to_string().contains("the-device-code"), "the device code stays on the server: {started}");

    let done = outcome(&s, s.auth()).await;
    assert_eq!(done, serde_json::json!({ "state": "connected", "email": "anna@outlook.example" }));
    // The outcome stays readable for a while.
    assert_eq!(call(&s.app, "GET", DEVICE, s.auth(), "").await.1["state"], "connected");

    // Asked once for a code with the public client and the mail scopes; polled until signed in.
    let seen = ms.seen.lock().unwrap().clone();
    let asked = seen.iter().find(|r| r.starts_with("POST /devicecode")).unwrap();
    assert!(asked.contains("client_id=public-id") && asked.contains("IMAP.AccessAsUser.All") && asked.contains("offline_access"), "{asked}");
    assert!(!asked.contains("graph.microsoft.com"), "mail only: no calendar consent asked");
    let polls = ms.token_requests();
    assert_eq!(polls.len(), 4, "pending, slow_down, pending, signed in");
    assert!(polls.iter().all(|r| r.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code") && r.contains("device_code=the-device-code")));
    assert!(seen.iter().all(|r| !r.contains("client_secret")), "a public client sends no secret");

    let (_, list) = call(&s.app, "GET", "/api/fetch-accounts", s.auth(), "").await;
    let acct = &list["accounts"][0];
    assert_eq!((acct["auth"].as_str(), acct["username"].as_str(), acct["host"].as_str()), (Some("microsoft"), Some("anna@outlook.example"), Some("outlook.office365.com")));
    assert_eq!(acct["fetch_spam"], true);
    assert!(!list.to_string().contains("refresh-1"));
    let id = acct["id"].as_i64().unwrap();
    let stored = s.svc.load(&s.user, id).await.unwrap();
    assert_eq!(stored.oauth_client_id.as_deref(), Some("public-id"), "the client it signed in with is kept");

    // Renewed with the refresh token and the public client's id, no secret.
    s.svc.cache_token(&s.user, id, "stale", -1000);
    let before = ms.token_requests().len();
    let (status, _) = call(&s.app, "POST", &format!("/api/fetch-accounts/{id}/fetch"), s.auth(), "").await;
    assert_eq!(status, StatusCode::OK);
    let renewals: Vec<String> = ms.token_requests().into_iter().skip(before).collect();
    assert_eq!(renewals.len(), 1);
    assert!(renewals[0].contains("grant_type=refresh_token") && renewals[0].contains("refresh_token=refresh-1") && renewals[0].contains("client_id=public-id"), "{}", renewals[0]);
    assert!(!renewals[0].contains("client_secret"));

    // Still renewed with the public client once the device sign-in is no longer offered.
    let mut bare = service(Arc::clone(&s.pool), FakeRemote::new(), None);
    bare.ms_token_url = format!("{}/token", ms.url);
    let p = bare.renewal_client(&stored).expect("renewed with the client kept");
    assert_eq!((p.client_id.as_str(), p.client_secret.as_str()), ("public-id", ""));
}

#[tokio::test]
async fn declined_and_expired_codes_end_the_sign_in() {
    for (answer, state) in [("authorization_declined", "declined"), ("access_denied", "declined"), ("expired_token", "expired"), ("unauthorized_client", "failed:refused"), ("server_error", "failed:failed")] {
        let ms = fake_microsoft(device_code(), vec![pending(), error(answer)]).await;
        let s = setup(&format!("device-{answer}@example.com"), Some(&ms));
        let (status, _) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
        assert_eq!(status, StatusCode::OK);
        let done = outcome(&s, s.auth()).await;
        let got = match done["reason"].as_str() {
            Some(reason) => format!("{}:{reason}", done["state"].as_str().unwrap_or_default()),
            None => done["state"].as_str().unwrap_or_default().to_string(),
        };
        assert_eq!(got, state, "{answer}: {done}");
        assert_eq!(ms.token_requests().len(), 2, "{answer}: no more polls after it ended");
        let (_, list) = call(&s.app, "GET", "/api/fetch-accounts", s.auth(), "").await;
        assert_eq!(list["accounts"], serde_json::json!([]), "{answer}: nothing saved");
        // Start over: the old outcome goes, a new code comes.
        let (status, again) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
        assert_eq!((status, again["state"].as_str()), (StatusCode::OK, Some("pending")));
        let (_, cancelled) = call(&s.app, "DELETE", DEVICE, s.auth(), "").await;
        assert_eq!(cancelled["cancelled"], true);
    }
}

/// Another user, or the same user in another session, neither sees a
/// pending sign-in nor ends it, and what it signs in goes to the user who
/// started it.
#[tokio::test]
async fn a_pending_sign_in_belongs_to_the_session_that_started_it() {
    let ms = fake_microsoft(device_code(), vec![pending(), pending(), pending(), tokens("anna@outlook.example")]).await;
    let s = setup("device-owner@example.com", Some(&ms));
    let bob = setup_test_account(&s.store, "device-other@example.com");
    let bob = (bob.0.as_str(), bob.1.as_str(), bob.2.as_str());
    let other_browser = setup_test_account(&s.store, "device-owner@example.com");
    let other_browser = (other_browser.0.as_str(), other_browser.1.as_str(), other_browser.2.as_str());

    let (status, _) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
    assert_eq!(status, StatusCode::OK);
    for who in [bob, other_browser] {
        assert_eq!(call(&s.app, "GET", DEVICE, who, "").await.1["state"], "none");
        assert_eq!(call(&s.app, "DELETE", DEVICE, who, "").await.1["cancelled"], false);
    }
    assert_eq!(outcome(&s, s.auth()).await["state"], "connected");
    for who in [bob, other_browser] {
        assert_eq!(call(&s.app, "GET", DEVICE, who, "").await.1["state"], "none", "nor the outcome");
    }
    // Saved for the user who started it, not for the other user.
    let (_, list) = call(&s.app, "GET", "/api/fetch-accounts", s.auth(), "").await;
    assert_eq!(list["accounts"][0]["username"], "anna@outlook.example");

    // Cancelled by its own session: polling stops.
    let (_, _) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
    assert_eq!(call(&s.app, "DELETE", DEVICE, s.auth(), "").await.1["cancelled"], true);
    assert_eq!(call(&s.app, "GET", DEVICE, s.auth(), "").await.1["state"], "none");
}

/// Calendar turned on for a Microsoft account signed in with a code: the
/// Graph scope is asked for too, the mail token is asked for by name, and a
/// sign-in as another account is refused.
#[tokio::test]
async fn calendar_asks_for_graph_and_must_be_the_same_account() {
    let ms = fake_microsoft(device_code(), vec![tokens("bo@outlook.example")]).await;
    let s = setup("device-calendar@example.com", Some(&ms));
    let (status, _) = call(&s.app, "POST", DEVICE, s.auth(), r#"{"calendar":true,"login_hint":"anna@outlook.example"}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(outcome(&s, s.auth()).await, serde_json::json!({ "state": "failed", "reason": "other_account" }));
    let seen = ms.seen.lock().unwrap().clone();
    let asked = seen.iter().find(|r| r.starts_with("POST /devicecode")).unwrap();
    assert!(asked.contains("SMTP.Send%20https%3A%2F%2Fgraph.microsoft.com%2FCalendars.ReadWrite"), "{asked}");
    let polls = ms.token_requests();
    assert!(polls[1].contains("grant_type=refresh_token") && polls[1].contains("scope=offline_access%20openid%20email%20https%3A%2F%2Foutlook.office.com"), "{}", polls[1]);
    let (_, list) = call(&s.app, "GET", "/api/fetch-accounts", s.auth(), "").await;
    assert_eq!(list["accounts"], serde_json::json!([]));
}

/// Microsoft refusing the app at the start (the client id disabled, a
/// tenant that does not allow it): its own error, with the OAuth error code.
#[tokio::test]
async fn a_refusal_at_the_start_says_so() {
    let ms = fake_microsoft(error("unauthorized_client"), vec![pending()]).await;
    let s = setup("device-refused@example.com", Some(&ms));
    let (status, body) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!((&body["error"]["code"], &body["error"]["detail"]), (&serde_json::json!("FETCH_OAUTH_REFUSED"), &serde_json::json!("unauthorized_client")));
    assert_eq!(call(&s.app, "GET", DEVICE, s.auth(), "").await.1["state"], "none");
}

#[tokio::test]
async fn without_the_public_client_nothing_changes() {
    let s = setup("device-off@example.com", None);
    let (_, list) = call(&s.app, "GET", "/api/fetch-accounts", s.auth(), "").await;
    assert_eq!((&list["oauth"], &list["oauth_device"]), (&serde_json::json!([]), &serde_json::json!([])));
    let (status, body) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
    assert_eq!((status, &body["error"]["code"]), (StatusCode::BAD_REQUEST, &serde_json::json!("FETCH_INVALID")));
}

#[tokio::test]
async fn starting_is_limited_per_user() {
    let ms = fake_microsoft(device_code(), vec![pending()]).await;
    let s = setup("device-limit@example.com", Some(&ms));
    for _ in 0..5 {
        assert_eq!(call(&s.app, "POST", DEVICE, s.auth(), "{}").await.0, StatusCode::OK);
    }
    let (status, body) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
    assert_eq!((status, &body["error"]["code"]), (StatusCode::TOO_MANY_REQUESTS, &serde_json::json!("RATE_LIMITED")));
    assert_eq!(ms.seen.lock().unwrap().iter().filter(|r| r.starts_with("POST /devicecode")).count(), 5);
    call(&s.app, "DELETE", DEVICE, s.auth(), "").await;
}
