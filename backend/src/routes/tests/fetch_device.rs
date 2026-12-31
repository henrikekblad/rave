//! Sign in with Microsoft with a code (`fetch::oauth_device`) through the
//! router, against a fake Microsoft: the code is shown, Rave polls the token
//! endpoint itself (pending, slow_down, declined, expired, Microsoft not
//! answering), saves the account for the user, session and start that began
//! it, and renews it with the public client, its tenant and no secret.

use super::*;
use crate::fetch::fake::{service, FakeRemote};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

/// One answer of the fake: HTTP status (0: the connection is closed without
/// an answer), JSON body, and how long it takes (`Duration::MAX`: until the
/// test opens the fake's gate).
#[derive(Clone)]
struct Answer(u16, String, Duration);

/// A fake login.microsoftonline.com: `…/devicecode` answers `device`,
/// `…/token` the answers in `token` one after another (the last one again
/// and again). Every request is noted, with when it came.
struct FakeMicrosoft {
    url: String,
    seen: Arc<Mutex<Vec<(Instant, String)>>>,
    gate: Arc<tokio::sync::Semaphore>,
}

fn is_token(request: &str) -> bool {
    request.lines().next().is_some_and(|l| l.contains("/token "))
}

impl FakeMicrosoft {
    fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().map(|(_, r)| r.clone()).collect()
    }

    fn token_requests(&self) -> Vec<String> {
        self.requests().into_iter().filter(|r| is_token(r)).collect()
    }

    fn token_times(&self) -> Vec<Instant> {
        self.seen.lock().unwrap().iter().filter(|(_, r)| is_token(r)).map(|(t, _)| *t).collect()
    }
}

async fn fake_microsoft(device: Answer, token: Vec<Answer>) -> FakeMicrosoft {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let token = Arc::new(Mutex::new(VecDeque::from(token)));
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let held = Arc::clone(&gate);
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
            log.lock().unwrap().push((Instant::now(), request.clone()));
            let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
            let Answer(status, body, delay) = if path.ends_with("/devicecode") {
                device.clone()
            } else {
                let mut answers = token.lock().unwrap();
                if answers.len() > 1 { answers.pop_front().unwrap() } else { answers.front().cloned().unwrap() }
            };
            let held = Arc::clone(&held);
            tokio::spawn(async move {
                if delay == Duration::MAX {
                    let _ = held.acquire().await.map(|p| p.forget());
                } else {
                    tokio::time::sleep(delay).await;
                }
                if status == 0 {
                    return; // dropped: no answer at all
                }
                let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    FakeMicrosoft { url, seen, gate }
}

fn device_code() -> Answer {
    Answer(
        200,
        r#"{"device_code":"the-device-code","user_code":"ABCD-EFGH","verification_uri":"https://microsoft.com/devicelogin","expires_in":900,"interval":1,"message":"..."}"#.into(),
        Duration::ZERO,
    )
}

fn pending() -> Answer {
    Answer(400, r#"{"error":"authorization_pending","error_description":"AADSTS70016: OAuth 2.0 device flow error. Authorization is pending."}"#.into(), Duration::ZERO)
}

fn error(code: &str) -> Answer {
    Answer(400, format!(r#"{{"error":"{code}","error_description":"..."}}"#), Duration::ZERO)
}

fn tokens(email: &str) -> Answer {
    use base64::Engine;
    let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!(r#"{{"preferred_username":"{email}"}}"#));
    Answer(200, format!(r#"{{"token_type":"Bearer","access_token":"access-1","expires_in":3600,"refresh_token":"refresh-1","id_token":"h.{claims}.s"}}"#), Duration::ZERO)
}

/// Held until the test opens the fake's gate.
fn held(a: Answer) -> Answer {
    Answer(a.0, a.1, Duration::MAX)
}

struct Setup {
    data: TempDir,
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

/// The public client at the fake Microsoft (tenant `common`).
fn device_client(ms: &FakeMicrosoft) -> crate::fetch::oauth_device::DeviceClient {
    crate::fetch::oauth_device::DeviceClient {
        provider: crate::fetch::oauth::Provider {
            id: "microsoft",
            client_id: "public-id".into(),
            client_secret: String::new(),
            redirect_uri: String::new(),
            auth_url: String::new(),
            token_url: format!("{}/common/oauth2/v2.0/token", ms.url),
            scope: crate::fetch::oauth::MICROSOFT_SCOPE,
            imap_host: "outlook.office365.com",
            imap_port: 993,
        },
        devicecode_url: format!("{}/common/oauth2/v2.0/devicecode", ms.url),
        tenant: "common".into(),
    }
}

/// The admin's own app at the fake Microsoft (redirect flow).
fn admin_app(ms: &FakeMicrosoft) -> crate::fetch::oauth::Provider {
    crate::fetch::oauth::Provider {
        id: "microsoft",
        client_id: "admin-id".into(),
        client_secret: "admin-secret".into(),
        redirect_uri: "https://rave.example/api/fetch-accounts/oauth/microsoft/callback".into(),
        auth_url: format!("{}/organizations/oauth2/v2.0/authorize", ms.url),
        token_url: format!("{}/organizations/oauth2/v2.0/token", ms.url),
        scope: crate::fetch::oauth::MICROSOFT_SCOPE,
        imap_host: "outlook.office365.com",
        imap_port: 993,
    }
}

/// A server offering the device sign-in with the fake Microsoft (`ms`;
/// none: not offered), and `email` signed in; `admin`: the admin's own app
/// too (redirect flow, for accounts moving between the two). Each test has
/// its own user: starting is limited per user.
fn setup_with(email: &str, ms: Option<&FakeMicrosoft>, admin: bool) -> Setup {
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
        svc.ms_device = Some(device_client(ms));
        svc.ms_login_base = ms.url.clone();
        if admin {
            svc.oauth = vec![admin_app(ms)];
        }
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
    Setup { data, app, store, svc, pool, user, auth }
}

fn setup(email: &str, ms: Option<&FakeMicrosoft>) -> Setup {
    setup_with(email, ms, false)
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

/// Start a device sign-in: its id and the answer.
async fn start(s: &Setup, auth: (&str, &str, &str), options: &str) -> (u64, serde_json::Value) {
    let (status, body) = call(&s.app, "POST", DEVICE, auth, options).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (body["id"].as_u64().expect("a start id"), body)
}

async fn state_of(s: &Setup, auth: (&str, &str, &str), id: u64) -> serde_json::Value {
    let (status, body) = call(&s.app, "GET", &format!("{DEVICE}?id={id}"), auth, "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn cancel(s: &Setup, auth: (&str, &str, &str), id: u64) -> serde_json::Value {
    call(&s.app, "DELETE", &format!("{DEVICE}?id={id}"), auth, "").await.1
}

/// Ask how the sign-in stands until it is neither pending nor finishing.
async fn outcome(s: &Setup, auth: (&str, &str, &str), id: u64) -> serde_json::Value {
    for _ in 0..500 {
        let body = state_of(s, auth, id).await;
        if body["state"] != "pending" && body["state"] != "finishing" {
            return body;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("still waiting");
}

async fn accounts(s: &Setup) -> serde_json::Value {
    call(&s.app, "GET", "/api/fetch-accounts", s.auth(), "").await.1["accounts"].clone()
}

#[tokio::test]
async fn a_device_sign_in_adds_the_account_and_renews_without_a_secret() {
    let ms = fake_microsoft(device_code(), vec![pending(), error("slow_down"), pending(), tokens("anna@outlook.example")]).await;
    let s = setup("device-ok@example.com", Some(&ms));

    let (_, list) = call(&s.app, "GET", "/api/fetch-accounts", s.auth(), "").await;
    assert_eq!((&list["oauth"], &list["oauth_device"]), (&serde_json::json!(["microsoft"]), &serde_json::json!(["microsoft"])));
    // Nothing started yet, and no id: none.
    assert_eq!(call(&s.app, "GET", DEVICE, s.auth(), "").await.1["state"], "none");

    let (id, started) = start(&s, s.auth(), r#"{"fetch_spam":true,"send":false}"#).await;
    assert_eq!(started["state"], "pending");
    assert_eq!((&started["user_code"], &started["verification_uri"]), (&serde_json::json!("ABCD-EFGH"), &serde_json::json!("https://microsoft.com/devicelogin")));
    assert!(!started.to_string().contains("the-device-code"), "the device code stays on the server: {started}");

    let done = outcome(&s, s.auth(), id).await;
    assert_eq!(done, serde_json::json!({ "id": id, "state": "connected", "email": "anna@outlook.example" }));
    // The outcome stays readable for a while; another id is not this start.
    assert_eq!(state_of(&s, s.auth(), id).await["state"], "connected");
    assert_eq!(state_of(&s, s.auth(), id + 1000).await["state"], "none");

    // Asked once for a code with the public client and the mail scopes; polled until signed in.
    let seen = ms.requests();
    let asked = seen.iter().find(|r| r.contains("/devicecode ")).unwrap();
    assert!(asked.starts_with("POST /common/oauth2/v2.0/devicecode "), "{asked}");
    assert!(asked.contains("client_id=public-id") && asked.contains("IMAP.AccessAsUser.All") && asked.contains("offline_access"), "{asked}");
    assert!(!asked.contains("graph.microsoft.com"), "mail only: no calendar consent asked");
    let polls = ms.token_requests();
    assert_eq!(polls.len(), 4, "pending, slow_down, pending, signed in");
    assert!(polls.iter().all(|r| r.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code") && r.contains("device_code=the-device-code")));
    assert!(seen.iter().all(|r| !r.contains("client_secret")), "a public client sends no secret");
    // slow_down: five seconds (here 5 × 5 ms) more between polls from then on.
    let t = ms.token_times();
    assert!(t[2] - t[1] >= Duration::from_millis(30), "after slow_down: {:?}", t[2] - t[1]);

    let list = accounts(&s).await;
    let acct = &list[0];
    assert_eq!((acct["auth"].as_str(), acct["username"].as_str(), acct["host"].as_str()), (Some("microsoft"), Some("anna@outlook.example"), Some("outlook.office365.com")));
    assert_eq!(acct["fetch_spam"], true);
    assert!(!list.to_string().contains("refresh-1"));
    let account = acct["id"].as_i64().unwrap();
    let stored = s.svc.load(&s.user, account).await.unwrap();
    assert_eq!((stored.oauth_client_id.as_deref(), stored.oauth_tenant.as_deref()), (Some("public-id"), Some("common")), "the client and tenant are kept");

    // Renewed with the refresh token and the public client's id, at its tenant, no secret.
    s.svc.cache_token(&s.user, account, "stale", -1000);
    let before = ms.token_requests().len();
    let (status, _) = call(&s.app, "POST", &format!("/api/fetch-accounts/{account}/fetch"), s.auth(), "").await;
    assert_eq!(status, StatusCode::OK);
    let renewals: Vec<String> = ms.token_requests().into_iter().skip(before).collect();
    assert_eq!(renewals.len(), 1);
    let r = &renewals[0];
    assert!(r.starts_with("POST /common/oauth2/v2.0/token "), "{r}");
    assert!(r.contains("grant_type=refresh_token") && r.contains("refresh_token=refresh-1") && r.contains("client_id=public-id"), "{r}");
    assert!(!r.contains("client_secret"));
    // Naming the Outlook mail scopes: without them Microsoft may answer with a
    // token for another resource, which IMAP refuses.
    assert!(r.contains(OUTLOOK_SCOPE_FORM), "{r}");

    // The calendar's Graph token too: the public client, the Graph scope, no secret.
    let before = ms.token_requests().len();
    assert_eq!(s.svc.graph_access_token(&s.user, account).await, Ok("access-1".to_string()));
    let graph: Vec<String> = ms.token_requests().into_iter().skip(before).collect();
    assert_eq!(graph.len(), 1);
    assert!(graph[0].starts_with("POST /common/oauth2/v2.0/token ") && graph[0].contains("client_id=public-id"), "{}", graph[0]);
    assert!(graph[0].contains("scope=https%3A%2F%2Fgraph.microsoft.com%2FCalendars.ReadWrite") && !graph[0].contains("client_secret"), "{}", graph[0]);

    // Still renewed with the public client, at the tenant it signed in at,
    // once the device sign-in is no longer offered.
    let mut bare = service(Arc::clone(&s.pool), FakeRemote::new(), None);
    bare.ms_login_base = ms.url.clone();
    let p = bare.renewal_client(&stored).expect("renewed with the client kept");
    assert_eq!((p.client_id.as_str(), p.client_secret.as_str()), ("public-id", ""));
    assert_eq!(p.token_url, format!("{}/common/oauth2/v2.0/token", ms.url));
}

#[tokio::test]
async fn declined_and_expired_codes_end_the_sign_in() {
    for (answer, state) in [
        ("authorization_declined", "declined"),
        ("access_denied", "declined"),
        ("expired_token", "expired"),
        ("unauthorized_client", "failed:refused"),
        ("invalid_client", "failed:refused"),
        // Rave's request was wrong, not the app refused: a plain failure.
        ("invalid_scope", "failed:failed"),
        ("invalid_grant", "failed:failed"),
    ] {
        let ms = fake_microsoft(device_code(), vec![pending(), error(answer)]).await;
        let s = setup(&format!("device-{answer}@example.com"), Some(&ms));
        let (id, _) = start(&s, s.auth(), "{}").await;
        let done = outcome(&s, s.auth(), id).await;
        let got = match done["reason"].as_str() {
            Some(reason) => format!("{}:{reason}", done["state"].as_str().unwrap_or_default()),
            None => done["state"].as_str().unwrap_or_default().to_string(),
        };
        assert_eq!(got, state, "{answer}: {done}");
        assert_eq!(ms.token_requests().len(), 2, "{answer}: no more polls after it ended");
        assert_eq!(accounts(&s).await, serde_json::json!([]), "{answer}: nothing saved");
        // Start over: a new start with its own id.
        let (again, body) = start(&s, s.auth(), "{}").await;
        assert!(again > id && body["state"] == "pending");
        assert_eq!(cancel(&s, s.auth(), again).await["cancelled"], true);
    }
}

/// Microsoft not answering, or answering with a server error, does not end
/// the sign-in: Rave asks again (backing off) until the user signs in.
#[tokio::test]
async fn transient_errors_while_polling_are_retried() {
    let unavailable = Answer(503, "<html>Service Unavailable</html>".into(), Duration::ZERO);
    let dropped = Answer(0, String::new(), Duration::ZERO);
    let ms = fake_microsoft(device_code(), vec![pending(), unavailable, dropped, error("temporarily_unavailable"), error("server_error"), tokens("anna@outlook.example")]).await;
    let s = setup("device-transient@example.com", Some(&ms));
    let (id, _) = start(&s, s.auth(), "{}").await;
    assert_eq!(outcome(&s, s.auth(), id).await["state"], "connected");
    assert_eq!(ms.token_requests().len(), 6, "every failure asked again");
    // Backing off: each failure in a row waits twice as long as the one before.
    let t = ms.token_times();
    assert!(t[3] - t[2] >= Duration::from_millis(20) && t[4] - t[3] >= Duration::from_millis(40), "{:?} {:?}", t[3] - t[2], t[4] - t[3]);
    assert_eq!(accounts(&s).await[0]["username"], "anna@outlook.example");
}

/// Cancelled or replaced once Microsoft has signed the user in: the account
/// is saved whole (its identity too) and the browser is told so; cancelled
/// before, nothing is added.
#[tokio::test]
async fn cancel_or_replace_while_saving_never_leaves_half_an_account() {
    // Calendar on (for this very account): the mail token is asked for after
    // the sign-in, held until the test lets it go, while the sign-in is finishing.
    let ms = fake_microsoft(device_code(), vec![tokens("anna@outlook.example"), held(tokens("anna@outlook.example"))]).await;
    let s = setup("device-finishing@example.com", Some(&ms));
    let options = r#"{"calendar":true,"login_hint":"anna@outlook.example"}"#;
    let (id, _) = start(&s, s.auth(), options).await;
    // Generous waits (they end as soon as the state is reached): under a
    // loaded full run the poll took longer than a second once.
    for _ in 0..6000 {
        if state_of(&s, s.auth(), id).await["state"] == "finishing" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(state_of(&s, s.auth(), id).await["state"], "finishing");
    assert_eq!(cancel(&s, s.auth(), id).await, serde_json::json!({ "cancelled": false, "state": "finishing" }));
    // A new start replaces it for the browser, but does not stop the save.
    let (newer, _) = start(&s, s.auth(), "{}").await;
    assert_eq!(state_of(&s, s.auth(), id).await["state"], "none");
    assert_eq!(cancel(&s, s.auth(), newer).await["cancelled"], true);
    assert_eq!(accounts(&s).await, serde_json::json!([]), "not yet: Microsoft has not answered");
    // Let every held answer go (the newer start's poll may be waiting too).
    ms.gate.add_permits(16);
    let mut list = serde_json::json!([]);
    for _ in 0..3000 {
        list = accounts(&s).await;
        if list.as_array().is_some_and(|l| !l.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(list[0]["username"], "anna@outlook.example", "saved whole");
    // The identity is made right after the account row, in the same save: a
    // loaded full run saw the account before it, so wait for it as well.
    let count = || {
        test_open_db(s.data.path().to_str().unwrap(), &s.user)
            .query_row("SELECT COUNT(*) FROM identities WHERE lower(email) = 'anna@outlook.example'", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let mut identities = count();
    for _ in 0..3000 {
        if identities == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        identities = count();
    }
    assert_eq!(identities, 1, "its identity was made too");

    // Cancelled while waiting: nothing is added, even if the user signs in afterwards.
    let ms = fake_microsoft(device_code(), vec![pending(), pending(), pending(), pending(), tokens("bo@outlook.example")]).await;
    let s = setup("device-cancelled@example.com", Some(&ms));
    let (id, _) = start(&s, s.auth(), "{}").await;
    assert_eq!(cancel(&s, s.auth(), id).await["cancelled"], true);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(accounts(&s).await, serde_json::json!([]));
    assert!(ms.token_requests().len() <= 1, "polling stopped");
}

/// Another user, the same user in another session, or another start (a
/// second tab, a late cancel) neither sees a pending sign-in nor ends it, and
/// what it signs in goes to the user who started it.
#[tokio::test]
async fn a_pending_sign_in_belongs_to_the_session_and_start() {
    let ms = fake_microsoft(device_code(), vec![pending(), pending(), pending(), tokens("anna@outlook.example")]).await;
    let s = setup("device-owner@example.com", Some(&ms));
    let bob = setup_test_account(&s.store, "device-other@example.com");
    let bob = (bob.0.as_str(), bob.1.as_str(), bob.2.as_str());
    let other_browser = setup_test_account(&s.store, "device-owner@example.com");
    let other_browser = (other_browser.0.as_str(), other_browser.1.as_str(), other_browser.2.as_str());

    let (id, _) = start(&s, s.auth(), "{}").await;
    for who in [bob, other_browser] {
        assert_eq!(state_of(&s, who, id).await["state"], "none");
        assert_eq!(cancel(&s, who, id).await["cancelled"], false);
    }
    assert_eq!(cancel(&s, s.auth(), id + 1).await["cancelled"], false, "another start's id");
    assert_eq!(outcome(&s, s.auth(), id).await["state"], "connected");
    for who in [bob, other_browser] {
        assert_eq!(state_of(&s, who, id).await["state"], "none", "nor the outcome");
    }
    // Saved for the user who started it.
    assert_eq!(accounts(&s).await[0]["username"], "anna@outlook.example");

    // A second tab starts again: the first tab's start is gone for it, and its late cancel changes nothing.
    let (first, _) = start(&s, s.auth(), "{}").await;
    let (second, _) = start(&s, s.auth(), "{}").await;
    assert_eq!(state_of(&s, s.auth(), first).await["state"], "none");
    assert_eq!(cancel(&s, s.auth(), first).await["cancelled"], false);
    assert_eq!(state_of(&s, s.auth(), second).await["state"], "pending");
    assert_eq!(cancel(&s, s.auth(), second).await["cancelled"], true);
    assert_eq!(state_of(&s, s.auth(), second).await["state"], "none");
}

/// Calendar turned on, or "Sign in again" on a card, for one Microsoft
/// account: a sign-in as another account is refused (nothing added or
/// changed); calendar asks for Graph too and names the mail token's scope.
#[tokio::test]
async fn calendar_and_sign_in_again_must_be_the_same_account() {
    let ms = fake_microsoft(device_code(), vec![tokens("bo@outlook.example")]).await;
    let s = setup("device-calendar@example.com", Some(&ms));
    let (id, _) = start(&s, s.auth(), r#"{"calendar":true,"login_hint":"anna@outlook.example"}"#).await;
    assert_eq!(outcome(&s, s.auth(), id).await, serde_json::json!({ "id": id, "state": "failed", "reason": "other_account" }));
    let seen = ms.requests();
    let asked = seen.iter().find(|r| r.contains("/devicecode ")).unwrap();
    // One resource per sign-in (Microsoft refuses two with invalid_scope): Graph's calendar alone.
    let scope = asked.split("scope=").nth(1).unwrap().split('&').next().unwrap().trim();
    assert_eq!(scope, "https%3A%2F%2Fgraph.microsoft.com%2FCalendars.ReadWrite%20offline_access%20openid%20email", "{asked}");
    assert!(!asked.contains("outlook.office.com"), "{asked}");
    let polls = ms.token_requests();
    assert!(polls[1].contains("grant_type=refresh_token") && polls[1].contains("scope=offline_access%20openid%20email%20https%3A%2F%2Foutlook.office.com"), "{}", polls[1]);
    assert_eq!(accounts(&s).await, serde_json::json!([]));

    // Sign in again from anna's card, signed in at Microsoft as bo: refused.
    let (id, _) = start(&s, s.auth(), r#"{"sign_in_again":true,"login_hint":"anna@outlook.example"}"#).await;
    assert_eq!(outcome(&s, s.auth(), id).await["reason"], "other_account");
    assert_eq!(accounts(&s).await, serde_json::json!([]));
    // Adding an account (no sign_in_again): the address typed is a hint only (an alias may sign in).
    let (id, _) = start(&s, s.auth(), r#"{"login_hint":"anna@outlook.example"}"#).await;
    assert_eq!(outcome(&s, s.auth(), id).await["state"], "connected");
    assert_eq!(accounts(&s).await[0]["username"], "bo@outlook.example");
}

/// The admin's app's redirect sign-in, through the router.
async fn redirect_sign_in(s: &Setup) {
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/fetch-accounts/oauth/microsoft/start")
        .header("x-requested-with", "XMLHttpRequest")
        .header("content-type", "application/json");
    for (name, value) in auth_headers(s.auth.0.as_str(), s.auth.1.as_str(), s.auth.2.as_str()) {
        req = req.header(name, value);
    }
    let res = s.app.clone().oneshot(req.body(Body::from("{}")).unwrap()).await.unwrap();
    let cookie = res.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    let body: serde_json::Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let state = body["url"].as_str().unwrap().split("state=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let callback = Request::builder()
        .uri(format!("/api/fetch-accounts/oauth/microsoft/callback?code=c&state={state}"))
        .header("cookie", cookie)
        .body(Body::empty())
        .unwrap();
    let res = s.app.clone().oneshot(callback).await.unwrap();
    assert!(res.headers()["location"].to_str().unwrap().contains("fetch_oauth=connected"), "{:?}", res.headers());
}

async fn kept_client(s: &Setup, id: i64) -> (Option<String>, Option<String>) {
    let a = s.svc.load(&s.user, id).await.unwrap();
    (a.oauth_client_id, a.oauth_tenant)
}

/// The Outlook mail scopes as a token request names them (form-encoded).
const OUTLOOK_SCOPE_FORM: &str = "scope=offline_access%20openid%20email%20https%3A%2F%2Foutlook.office.com%2FIMAP.AccessAsUser.All%20https%3A%2F%2Foutlook.office.com%2FSMTP.Send";

/// The refresh-token renewals among the token requests from `before` on.
fn renewals_since(ms: &FakeMicrosoft, before: usize) -> Vec<String> {
    ms.token_requests().into_iter().skip(before).filter(|r| r.contains("grant_type=refresh_token")).collect()
}

/// The mail token renewed an hour after a sign-in names the Outlook scopes:
/// the refresh token also covers Graph once Calendar is consented, and a
/// renewal without a scope got a Graph token, which IMAP refused.
#[tokio::test]
async fn mail_renewal_names_the_outlook_scope_after_a_calendar_sign_in() {
    let ms = fake_microsoft(device_code(), vec![tokens("anna@outlook.example")]).await;
    let s = setup("device-calendar-renew@example.com", Some(&ms));
    let (id, _) = start(&s, s.auth(), r#"{"calendar":true,"login_hint":"anna@outlook.example"}"#).await;
    assert_eq!(outcome(&s, s.auth(), id).await["state"], "connected");
    let account = accounts(&s).await[0]["id"].as_i64().unwrap();

    s.svc.cache_token(&s.user, account, "stale", -1000);
    let before = ms.token_requests().len();
    let (status, _) = call(&s.app, "POST", &format!("/api/fetch-accounts/{account}/fetch"), s.auth(), "").await;
    assert_eq!(status, StatusCode::OK);
    let renewals = renewals_since(&ms, before);
    // The calendar's sync may renew its Graph token meanwhile; every renewal names its resource.
    assert!(renewals.iter().all(|r| r.contains("scope=")), "{renewals:?}");
    let mail: Vec<&String> = renewals.iter().filter(|r| !r.contains("graph.microsoft.com")).collect();
    assert_eq!(mail.len(), 1, "{renewals:?}");
    assert!(mail[0].contains(OUTLOOK_SCOPE_FORM) && mail[0].contains("client_id=public-id"), "{}", mail[0]);
}

/// The same for an account of the admin's app (redirect sign-in).
#[tokio::test]
async fn admin_app_mail_renewal_names_the_outlook_scope() {
    let ms = fake_microsoft(device_code(), vec![tokens("anna@outlook.example")]).await;
    let s = setup_with("admin-renew@example.com", Some(&ms), true);
    redirect_sign_in(&s).await;
    let account = accounts(&s).await[0]["id"].as_i64().unwrap();

    s.svc.cache_token(&s.user, account, "stale", -1000);
    let before = ms.token_requests().len();
    let (status, _) = call(&s.app, "POST", &format!("/api/fetch-accounts/{account}/fetch"), s.auth(), "").await;
    assert_eq!(status, StatusCode::OK);
    let renewals = renewals_since(&ms, before);
    assert_eq!(renewals.len(), 1, "{renewals:?}");
    let r = &renewals[0];
    assert!(r.starts_with("POST /organizations/oauth2/v2.0/token "), "{r}");
    assert!(r.contains("client_id=admin-id") && r.contains("client_secret=admin-secret"), "{r}");
    assert!(r.contains(OUTLOOK_SCOPE_FORM) && !r.contains("graph.microsoft.com"), "{r}");
}

/// An account of the admin's app signs in again with a code (it then renews
/// with the public client at its tenant), and back with the admin's app.
#[tokio::test]
async fn an_account_moves_between_the_admins_app_and_the_public_client() {
    let ms = fake_microsoft(device_code(), vec![tokens("anna@outlook.example")]).await;
    let s = setup_with("device-flip@example.com", Some(&ms), true);

    redirect_sign_in(&s).await;
    let id = accounts(&s).await[0]["id"].as_i64().unwrap();
    assert_eq!(kept_client(&s, id).await, (None, None), "the admin's app");

    let (start_id, _) = start(&s, s.auth(), r#"{"sign_in_again":true,"login_hint":"anna@outlook.example"}"#).await;
    assert_eq!(outcome(&s, s.auth(), start_id).await["state"], "connected");
    assert_eq!(accounts(&s).await.as_array().unwrap().len(), 1, "the same account, signed in again");
    assert_eq!(kept_client(&s, id).await, (Some("public-id".into()), Some("common".into())));
    let p = s.svc.renewal_client(&s.svc.load(&s.user, id).await.unwrap()).unwrap();
    assert_eq!((p.client_id.as_str(), p.client_secret.as_str()), ("public-id", ""));

    redirect_sign_in(&s).await;
    assert_eq!(kept_client(&s, id).await, (None, None), "back to the admin's app");
    let p = s.svc.renewal_client(&s.svc.load(&s.user, id).await.unwrap()).unwrap();
    assert_eq!((p.client_id.as_str(), p.client_secret.as_str()), ("admin-id", "admin-secret"));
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
}

/// Microsoft not starting because of Rave's own request (invalid_scope):
/// a plain failure with the error word, not "Microsoft refused the app".
#[tokio::test]
async fn a_wrong_request_at_the_start_is_no_refusal() {
    let ms = fake_microsoft(error("invalid_scope"), vec![pending()]).await;
    let s = setup("device-scope@example.com", Some(&ms));
    let (status, body) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "FETCH_PROTOCOL");
    assert!(body["error"]["detail"].as_str().unwrap().ends_with("invalid_scope"), "{body}");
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
    let mut last = 0;
    for _ in 0..5 {
        last = start(&s, s.auth(), "{}").await.0;
    }
    let (status, body) = call(&s.app, "POST", DEVICE, s.auth(), "{}").await;
    assert_eq!((status, &body["error"]["code"]), (StatusCode::TOO_MANY_REQUESTS, &serde_json::json!("RATE_LIMITED")));
    assert_eq!(ms.requests().iter().filter(|r| r.contains("/devicecode ")).count(), 5);
    cancel(&s, s.auth(), last).await;
}
