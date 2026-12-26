//! External accounts against a mock homeserver with an OAuth 2.0 server
//! (Matrix 1.15 next-gen auth): discovery, browser sign-in with dynamic
//! client registration and PKCE, the device-code grant, and the network
//! guard (with a simple guard of its own; the server tests its list of
//! private hosts with `Net`). No real homeserver is contacted.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::Mutex as AsyncMutex;

use super::*;
use crate::host::testing;
use crate::{Account, MatrixManager};

/// Public addresses, and loopback when `loopback`: as the server's list
/// with `127.0.0.1/32` in it, or with nothing.
struct TestGuard {
    loopback: bool,
}

impl AddressGuard for TestGuard {
    fn name_listed(&self, _: &str) -> bool {
        false
    }
    fn ip_allowed(&self, ip: IpAddr, listed_name: bool) -> bool {
        !self.is_non_public(ip) || listed_name || (self.loopback && ip.is_loopback())
    }
    fn is_non_public(&self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || v4.is_broadcast(),
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
        }
    }
}

fn guarded(loopback: bool) -> Net {
    Net::new(Arc::new(TestGuard { loopback }))
}

#[derive(Default)]
struct Mock {
    base: Mutex<String>,
    registrations: Mutex<Vec<Value>>,
    /// The device id asked for in the device-code scope.
    device_id: Mutex<Option<String>>,
    token_polls: AtomicUsize,
    deny: AtomicBool,
    code_verifiers: Mutex<Vec<String>>,
}

async fn spawn_mock() -> (String, Arc<Mock>) {
    let mock = Arc::new(Mock::default());
    let app = Router::new()
        .route("/.well-known/matrix/client", get(|State(m): State<Arc<Mock>>| async move {
            Json(json!({ "m.homeserver": { "base_url": m.base.lock().unwrap().clone() } }))
        }))
        .route("/_matrix/client/versions", get(|| async {
            Json(json!({ "versions": ["v1.11", "v1.15"], "unstable_features": { "org.matrix.simplified_msc3575": true } }))
        }))
        .route("/_matrix/client/v1/auth_metadata", get(metadata))
        .route("/_matrix/client/unstable/org.matrix.msc2965/auth_metadata", get(metadata))
        .route("/_matrix/client/v3/login", get(|| async { Json(json!({ "flows": [{ "type": "m.login.password" }] })) }))
        .route("/oauth2/registration", post(|State(m): State<Arc<Mock>>, Json(body): Json<Value>| async move {
            m.registrations.lock().unwrap().push(body);
            (StatusCode::CREATED, Json(json!({ "client_id": "mock-client", "client_id_issued_at": 1716375696 })))
        }))
        .route("/oauth2/device", post(|State(m): State<Arc<Mock>>, Form(f): Form<HashMap<String, String>>| async move {
            assert_eq!(f.get("client_id").map(String::as_str), Some("mock-client"));
            let scope = f.get("scope").cloned().unwrap_or_default();
            assert!(scope.split(' ').any(|s| s == "urn:matrix:client:api:*"), "{scope}");
            let device = scope.split(' ').find_map(|s| s.strip_prefix("urn:matrix:client:device:")).map(str::to_string);
            *m.device_id.lock().unwrap() = device;
            let base = m.base.lock().unwrap().clone();
            Json(json!({
                "device_code": "dev-code-1",
                "user_code": "ABCD-1234",
                "verification_uri": format!("{base}/link"),
                "verification_uri_complete": format!("{base}/link?code=ABCD-1234"),
                "expires_in": 600,
                "interval": 1,
            }))
        }))
        .route("/oauth2/token", post(token))
        .route("/_matrix/client/v3/account/whoami", get(|State(m): State<Arc<Mock>>, h: HeaderMap| async move {
            if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer at-1") {
                return (StatusCode::UNAUTHORIZED, Json(json!({ "errcode": "M_UNKNOWN_TOKEN", "error": "no" }))).into_response();
            }
            let device = m.device_id.lock().unwrap().clone();
            Json(json!({ "user_id": "@anna:example.org", "device_id": device })).into_response()
        }))
        .fallback(|| async { (StatusCode::NOT_FOUND, Json(json!({ "errcode": "M_UNRECOGNIZED", "error": "mock" }))) })
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    *mock.base.lock().unwrap() = base.clone();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, mock)
}

async fn metadata(State(m): State<Arc<Mock>>) -> Json<Value> {
    let base = m.base.lock().unwrap().clone();
    Json(json!({
        "issuer": format!("{base}/"),
        "authorization_endpoint": format!("{base}/oauth2/authorize"),
        "token_endpoint": format!("{base}/oauth2/token"),
        "registration_endpoint": format!("{base}/oauth2/registration"),
        "device_authorization_endpoint": format!("{base}/oauth2/device"),
        "revocation_endpoint": format!("{base}/oauth2/revoke"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query", "fragment"],
        "grant_types_supported": ["authorization_code", "refresh_token", "urn:ietf:params:oauth:grant-type:device_code"],
        "code_challenge_methods_supported": ["S256"],
        "prompt_values_supported": ["create"],
    }))
}

async fn token(State(m): State<Arc<Mock>>, Form(f): Form<HashMap<String, String>>) -> axum::response::Response {
    let tokens = Json(json!({ "access_token": "at-1", "refresh_token": "rt-1", "token_type": "Bearer", "expires_in": 300 }));
    match f.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            assert_eq!(f.get("code").map(String::as_str), Some("the-code"));
            assert_eq!(f.get("client_id").map(String::as_str), Some("mock-client"));
            m.code_verifiers.lock().unwrap().push(f.get("code_verifier").cloned().unwrap_or_default());
            tokens.into_response()
        }
        Some(DEVICE_GRANT) => {
            assert_eq!(f.get("device_code").map(String::as_str), Some("dev-code-1"));
            if m.deny.load(Ordering::SeqCst) {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": "access_denied" }))).into_response();
            }
            // Pending once, then approved.
            if m.token_polls.fetch_add(1, Ordering::SeqCst) == 0 {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": "authorization_pending" }))).into_response();
            }
            tokens.into_response()
        }
        other => panic!("unexpected grant {other:?}"),
    }
}

fn manager(dir: &std::path::Path, net: Net) -> Arc<MatrixManager> {
    let file_key = vec![7u8; 32];
    Arc::new(MatrixManager {
        data_dir: dir.to_path_buf(),
        session_box: testing::sealer(),
        page_box: testing::sealer(),
        file_key,
        max_clients: 4,
        clients: AsyncMutex::new(HashMap::new()),
        external: AsyncMutex::new(HashMap::new()),
        internal: None,
        db: Arc::new(rave_db::pool::DbPoolManager::new(dir.to_string_lossy().into_owned(), 2, std::time::Duration::from_secs(600), 10)),
        rebuilds: std::sync::Mutex::new(HashMap::new()),
        ext: External::new(net, true, None),
        demo: false,
    })
}

fn loopback() -> Net {
    guarded(true)
}

fn query(url: &str) -> HashMap<String, String> {
    Url::parse(url).unwrap().query_pairs().into_owned().collect()
}

#[tokio::test]
async fn discovery_finds_oauth_password_and_sliding_sync() {
    let (base, _mock) = spawn_mock().await;
    let (_, d) = discover(&loopback(), &base).await.unwrap();
    assert_eq!(d.homeserver.trim_end_matches('/'), base);
    let oauth = d.oauth.expect("OAuth offered");
    assert!(oauth.device_code && oauth.registration);
    assert!(d.password && d.sliding_sync);
    // Without the private host allowed, nothing is fetched.
    assert!(discover(&guarded(false), &base).await.is_err());
}

#[test]
fn well_known_and_oauth_addresses_pass_the_guard() {
    assert_eq!(base_url_of(br#"{"m.homeserver": {"base_url": "https://matrix.example.org"}}"#).unwrap().as_str(), "https://matrix.example.org/");
    assert!(base_url_of(b"{}").is_none());
    assert!(base_url_of(b"not json").is_none());
    // A well-known pointing at a private address is refused before any request.
    let none = guarded(false);
    assert!(none.check(&base_url_of(br#"{"m.homeserver": {"base_url": "http://10.0.0.5:8080"}}"#).unwrap()).is_err());
    assert!(none.check(&base_url_of(br#"{"m.homeserver": {"base_url": "https://10.0.0.5"}}"#).unwrap()).is_err());
    let meta = |token: &str| {
        serde_json::from_value::<matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::AuthorizationServerMetadata>(json!({
            "issuer": "https://auth.example.org/",
            "authorization_endpoint": "https://auth.example.org/authorize",
            "token_endpoint": token,
            "revocation_endpoint": "https://auth.example.org/revoke",
            "registration_endpoint": "https://auth.example.org/register",
            "response_types_supported": ["code"],
            "response_modes_supported": ["query", "fragment"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "prompt_values_supported": ["create"],
            "code_challenge_methods_supported": ["S256"],
        }))
        .unwrap()
    };
    assert!(check_metadata(&none, &meta("https://auth.example.org/token")).is_ok());
    assert!(check_metadata(&none, &meta("https://192.168.1.10/token")).is_err(), "a private token endpoint");
    assert!(check_metadata(&none, &meta("http://auth.example.org/token")).is_err(), "plain http");
}

#[tokio::test]
async fn browser_sign_in_registers_uses_pkce_and_stores_an_oauth_session() {
    let (base, mock) = spawn_mock().await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), loopback());
    let (url, nonce) = m.oauth_start("u1", &base, "https://rave.example.org/rave").await.unwrap();
    assert!(url.starts_with(&format!("{base}/oauth2/authorize?")), "{url}");
    let q = query(&url);
    assert_eq!(q["client_id"], "mock-client");
    assert_eq!(q["redirect_uri"], "https://rave.example.org/rave/api/chat/connect/oauth/callback");
    assert_eq!(q["code_challenge_method"], "S256");
    assert!(q["scope"].split(' ').any(|s| s.starts_with("urn:matrix:client:device:")));
    // Registered as a public web client for exactly that redirect.
    let reg = mock.registrations.lock().unwrap()[0].clone();
    assert_eq!(reg["application_type"], "web");
    assert_eq!(reg["token_endpoint_auth_method"], "none");
    assert_eq!(reg["redirect_uris"], json!(["https://rave.example.org/rave/api/chat/connect/oauth/callback"]));
    assert_eq!(reg["client_uri"], "https://rave.example.org/");
    assert_eq!(reg["client_name"], "Rave");

    let state = q["state"].clone();
    let back = format!("code=the-code&state={state}");
    // Another browser (no or a wrong nonce): refused, and the sign-in stays.
    assert_eq!(m.oauth_finish(&state, None, &back, false).await.1, OAuthOutcome::Expired);
    assert_eq!(m.oauth_finish(&state, Some("wrong"), &back, false).await.1, OAuthOutcome::Expired);
    // The right browser finishes it, once.
    let (user, outcome) = m.oauth_finish(&state, Some(&nonce), &back, false).await;
    assert_eq!((user.as_deref(), outcome), (Some("u1"), OAuthOutcome::Connected));
    assert_eq!(m.oauth_finish(&state, Some(&nonce), &back, false).await.1, OAuthOutcome::Expired);
    assert!(!mock.code_verifiers.lock().unwrap()[0].is_empty(), "PKCE verifier sent");

    let stored = m.load_session("u1", Account::External).unwrap().expect("stored");
    let oauth = stored.oauth.expect("an OAuth session");
    assert_eq!(oauth.client_id.as_str(), "mock-client");
    assert_eq!(oauth.user.meta.user_id.as_str(), "@anna:example.org");
    assert_eq!(oauth.user.tokens.refresh_token.as_deref(), Some("rt-1"));
    // Sealed: the tokens are not readable on disk.
    let raw = std::fs::read(dir.path().join("u1/matrix-ext/session.bin")).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("at-1"));
    assert!(m.get_account("u1", Account::External).await.is_some());
    assert!(m.get_account("u1", Account::Main).await.is_none());
    // A second account is refused while one is connected.
    assert!(m.oauth_start("u1", &base, "https://rave.example.org").await.is_err());
    m.stop_all("u1").await;
}

#[tokio::test]
async fn browser_sign_in_cancelled_at_the_homeserver() {
    let (base, _mock) = spawn_mock().await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), loopback());
    let (url, nonce) = m.oauth_start("u1", &base, "https://rave.example.org").await.unwrap();
    let state = query(&url)["state"].clone();
    let back = format!("error=access_denied&state={state}");
    assert_eq!(m.oauth_finish(&state, Some(&nonce), &back, true).await.1, OAuthOutcome::Cancelled);
    assert!(m.load_session("u1", Account::External).unwrap().is_none());
}

#[tokio::test]
async fn device_code_sign_in_polls_until_approved() {
    let (base, mock) = spawn_mock().await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), loopback());
    let login = m.device_code_start("u2", &format!("@anna:{}", base.trim_start_matches("http://"))).await;
    // A Matrix ID's server is looked up over https: not this mock.
    assert!(login.is_err());
    let login = m.device_code_start("u2", &base).await.unwrap();
    let DeviceLogin::Pending { user_code, verification_uri_complete, .. } = login else { panic!("{login:?}") };
    assert_eq!(user_code, "ABCD-1234");
    assert!(verification_uri_complete.unwrap().ends_with("/link?code=ABCD-1234"));
    let reg = mock.registrations.lock().unwrap()[0].clone();
    assert_eq!(reg["application_type"], "native");
    assert!(reg["grant_types"].as_array().unwrap().contains(&json!(DEVICE_GRANT)));
    let mut done = None;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        match m.ext.device_login("u2") {
            Some(DeviceLogin::Pending { .. }) => continue,
            other => {
                done = other;
                break;
            }
        }
    }
    assert_eq!(done, Some(DeviceLogin::Connected { user_id: "@anna:example.org".into() }));
    assert!(mock.token_polls.load(Ordering::SeqCst) >= 2);
    let stored = m.load_session("u2", Account::External).unwrap().unwrap().oauth.unwrap();
    assert_eq!(stored.user.meta.device_id.as_str(), mock.device_id.lock().unwrap().as_deref().unwrap());
    m.stop_all("u2").await;
}

#[tokio::test]
async fn device_code_denied() {
    let (base, mock) = spawn_mock().await;
    mock.deny.store(true, Ordering::SeqCst);
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), loopback());
    m.device_code_start("u3", &base).await.unwrap();
    let mut last = None;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        last = m.ext.device_login("u3");
        if !matches!(last, Some(DeviceLogin::Pending { .. })) {
            break;
        }
    }
    assert_eq!(last, Some(DeviceLogin::Denied));
    m.ext.cancel_device_login("u3");
    assert_eq!(m.ext.device_login("u3"), None);
}

#[test]
fn what_users_type() {
    assert_eq!(server_of("@anna:example.org").unwrap(), "example.org");
    assert_eq!(server_of(" example.org ").unwrap(), "example.org");
    assert_eq!(server_of("https://matrix.example.org/").unwrap(), "https://matrix.example.org");
    assert_eq!(server_of("@anna:example.org:8448").unwrap(), "example.org:8448");
    for bad in ["", "@anna", "@:example.org", "@anna:", "a b", &"x".repeat(600)] {
        assert!(server_of(bad).is_err(), "{bad}");
    }
}

#[test]
fn external_accounts_are_off_unless_turned_on() {
    for v in [None, Some(""), Some("off"), Some("false"), Some("0"), Some("no"), Some("maybe")] {
        assert!(!external_enabled(v), "{v:?}");
    }
    for v in ["on", "true", "yes", "1", "ON", "True"] {
        assert!(external_enabled(Some(v)), "{v}");
    }
}
