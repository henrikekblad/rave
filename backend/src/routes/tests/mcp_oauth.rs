//! OAuth 2.1 for MCP (crate::mcp::oauth) through the router: discovery,
//! registration, the consent dialog's endpoints, the token and revocation
//! endpoints, and the access tokens at `/api/mcp`; with the security checks
//! (PKCE, redirect URIs, code and refresh token replay, CSRF, framing, the
//! resource binding, MCP_OAUTH_ENABLED, the configured public origin, the
//! registration limits, the consent's phishing defences).

use super::*;
use base64::Engine;
use serde_json::{Value, json};
use sha2::Digest;

const LOGIN: &str = "alice@example.com";
const ORIGIN: &str = "https://mail.example.com";
const MCP: &str = "https://mail.example.com/api/mcp";
const REDIRECT: &str = "https://client.example.com/callback";
/// RFC 7636 appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

struct Env {
    app: Router,
    server_db: Arc<crate::db::server::ServerDb>,
    admin: Arc<crate::routes::admin::AdminState>,
    account_id: String,
    session: Vec<(&'static str, String)>,
    t: TestEnv,
}

async fn env_with(config: fn(&mut AppConfig)) -> Env {
    let mut t = TestEnv::builder(LOGIN).config(|c| c.webauthn_rp_origin = Some(ORIGIN.into())).config(config).build();
    t.services.mcp = Arc::new(crate::mcp::McpState::new(Arc::new(|_: &str| None)));
    let app = create_router(t.services.clone());
    let (server_db, admin) = (t.services.server_db.clone(), t.services.admin.clone());
    Env { app, server_db, admin, account_id: t.auth.1.clone(), session: t.auth_headers(), t }
}

async fn env() -> Env {
    env_with(|_| {}).await
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    json: Value,
    text: String,
}

async fn call(app: &Router, req: Request<Body>) -> Answer {
    let resp = app.clone().oneshot(req).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();
    Answer { status, headers, json: serde_json::from_slice(&bytes).unwrap_or(Value::Null), text }
}

async fn get(app: &Router, uri: &str) -> Answer {
    call(app, Request::builder().uri(uri).body(Body::empty()).unwrap()).await
}

async fn register(e: &Env, body: Value) -> Answer {
    let req = Request::builder().method("POST").uri("/api/oauth/register").header("content-type", "application/json");
    call(&e.app, req.body(Body::from(body.to_string())).unwrap()).await
}

/// A public client with the one redirect URI; its client_id.
async fn public_client(e: &Env) -> String {
    let a = register(e, json!({ "client_name": "Example Assistant", "redirect_uris": [REDIRECT], "token_endpoint_auth_method": "none" })).await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.text);
    a.json["client_id"].as_str().unwrap().to_string()
}

fn query(pairs: &[(&str, &str)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

/// A good authorization request's query, with `extra` replacing or adding parameters.
fn auth_query(client_id: &str, extra: &[(&str, &str)]) -> String {
    let mut pairs: Vec<(&str, &str)> = vec![
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", REDIRECT),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
        ("state", "xyz-state"),
        ("resource", MCP),
        ("scope", "mail.read mail.send calendar.read"),
    ];
    for (k, v) in extra {
        pairs.retain(|(pk, _)| pk != k);
        if !v.is_empty() {
            pairs.push((k, v));
        }
    }
    query(&pairs)
}

async fn consent_info(e: &Env, request: &str) -> Answer {
    let mut req = Request::builder().uri(format!("/api/oauth/consent?{}", query(&[("request", request)])));
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    call(&e.app, req.body(Body::empty()).unwrap()).await
}

async fn consent(e: &Env, request: &str, approve: bool, scopes: &[&str]) -> Answer {
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/oauth/consent")
        .header("content-type", "application/json")
        .header("x-requested-with", "XMLHttpRequest");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    call(&e.app, req.body(Body::from(json!({ "request": request, "approve": approve, "scopes": scopes }).to_string())).unwrap()).await
}

async fn token(e: &Env, form: &[(&str, &str)], basic: Option<&str>) -> Answer {
    let mut req = Request::builder().method("POST").uri("/api/oauth/token").header("content-type", "application/x-www-form-urlencoded");
    if let Some(b) = basic {
        req = req.header("authorization", format!("Basic {b}"));
    }
    call(&e.app, req.body(Body::from(query(form))).unwrap()).await
}

async fn revoke(e: &Env, form: &[(&str, &str)]) -> Answer {
    let req = Request::builder().method("POST").uri("/api/oauth/revoke").header("content-type", "application/x-www-form-urlencoded");
    call(&e.app, req.body(Body::from(query(form))).unwrap()).await
}

async fn mcp(e: &Env, bearer: Option<&str>, method: &str) -> Answer {
    let mut req = Request::builder().method("POST").uri("/api/mcp").header("content-type", "application/json");
    if let Some(t) = bearer {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    call(&e.app, req.body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": method }).to_string())).unwrap()).await
}

fn param(url: &str, name: &str) -> Option<String> {
    url::Url::parse(url).unwrap().query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.to_string())
}

/// Through the consent: the code for `scopes`.
async fn code_for(e: &Env, client_id: &str, scopes: &[&str]) -> String {
    let a = consent(e, &auth_query(client_id, &[]), true, scopes).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    param(a.json["redirect"].as_str().unwrap(), "code").unwrap()
}

/// A connection: (access token, refresh token).
async fn connect(e: &Env, client_id: &str, scopes: &[&str]) -> (String, String) {
    let code = code_for(e, client_id, scopes).await;
    let a = token(
        e,
        &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("client_id", client_id), ("code_verifier", VERIFIER), ("resource", MCP)],
        None,
    )
    .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    (a.json["access_token"].as_str().unwrap().into(), a.json["refresh_token"].as_str().unwrap().into())
}

async fn connections(e: &Env) -> Vec<Value> {
    let mut req = Request::builder().uri("/api/tokens");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    let a = call(&e.app, req.body(Body::empty()).unwrap()).await;
    a.json["tokens"].as_array().unwrap().iter().filter(|t| t["oauth"] == true).cloned().collect()
}

fn tool_names(a: &Answer) -> Vec<String> {
    a.json["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

// ---------------------------------------------------------------------------

#[tokio::test]
async fn discovery_starts_at_the_401() {
    let e = env().await;
    let a = mcp(&e, None, "tools/list").await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    let www = a.headers["www-authenticate"].to_str().unwrap();
    assert!(www.starts_with("Bearer "), "{www}");
    assert!(www.contains(r#"resource_metadata="https://mail.example.com/.well-known/oauth-protected-resource/api/mcp""#), "{www}");

    for uri in ["/.well-known/oauth-protected-resource/api/mcp", "/.well-known/oauth-protected-resource"] {
        let prm = get(&e.app, uri).await;
        assert_eq!(prm.status, StatusCode::OK, "{uri}");
        assert_eq!(prm.json["resource"], MCP);
        assert_eq!(prm.json["authorization_servers"], json!([ORIGIN]));
        assert!(prm.json["scopes_supported"].as_array().unwrap().contains(&json!("mail.read")));
    }
    for uri in ["/.well-known/oauth-authorization-server", "/.well-known/openid-configuration"] {
        let asm = get(&e.app, uri).await;
        assert_eq!(asm.status, StatusCode::OK, "{uri}");
        assert_eq!(asm.json["issuer"], ORIGIN);
        assert_eq!(asm.json["authorization_endpoint"], "https://mail.example.com/api/oauth/authorize");
        assert_eq!(asm.json["token_endpoint"], "https://mail.example.com/api/oauth/token");
        assert_eq!(asm.json["registration_endpoint"], "https://mail.example.com/api/oauth/register");
        assert_eq!(asm.json["revocation_endpoint"], "https://mail.example.com/api/oauth/revoke");
        assert_eq!(asm.json["code_challenge_methods_supported"], json!(["S256"]), "no plain");
        assert_eq!(asm.json["response_types_supported"], json!(["code"]));
    }
}

#[tokio::test]
async fn the_whole_flow_connects_an_app_like_an_agent_token() {
    let e = env().await;
    let client_id = public_client(&e).await;

    // The authorization endpoint checks the request and hands it to the web app.
    let raw = auth_query(&client_id, &[]);
    let a = get(&e.app, &format!("/api/oauth/authorize?{raw}")).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER, "{}", a.text);
    let location = a.headers["location"].to_str().unwrap();
    assert_eq!(location, format!("/mail?{}", query(&[("authorize", &raw)])));
    assert_eq!(a.headers["x-frame-options"], "DENY");

    // The consent dialog: the app, where it goes back to, the scopes; an
    // app the user never connected gets nothing ticked.
    let info = consent_info(&e, &raw).await;
    assert_eq!(info.status, StatusCode::OK, "{}", info.text);
    assert_eq!(info.json["client_name"], "Example Assistant");
    assert_eq!(info.json["redirect_origin"], "https://client.example.com");
    assert_eq!(info.json["redirect_idn"], false);
    assert_eq!(info.json["account"], LOGIN);
    assert_eq!(info.json["reconnect"], false);
    assert_eq!(
        info.json["scopes"],
        json!([
            { "scope": "mail.read", "checked": false },
            { "scope": "mail.send", "checked": false },
            { "scope": "calendar.read", "checked": false },
        ]),
        "only what the app asked for, none ticked for an app never connected"
    );

    // Allow, with calendar.read unticked.
    let a = consent(&e, &raw, true, &["mail.read"]).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    let redirect = a.json["redirect"].as_str().unwrap();
    assert!(redirect.starts_with(REDIRECT), "{redirect}");
    assert_eq!(param(redirect, "state").as_deref(), Some("xyz-state"));
    assert_eq!(param(redirect, "iss").as_deref(), Some(ORIGIN));
    let code = param(redirect, "code").unwrap();

    let t = token(
        &e,
        &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("client_id", &client_id), ("code_verifier", VERIFIER), ("resource", MCP)],
        None,
    )
    .await;
    assert_eq!(t.status, StatusCode::OK, "{}", t.text);
    assert_eq!(t.headers["cache-control"], "no-store");
    assert_eq!(t.json["token_type"], "Bearer");
    assert_eq!(t.json["expires_in"], crate::mcp::oauth::ACCESS_TTL);
    assert_eq!(t.json["scope"], "mail.read");
    let access = t.json["access_token"].as_str().unwrap().to_string();
    let refresh = t.json["refresh_token"].as_str().unwrap().to_string();
    assert!(access.starts_with("rvat_") && refresh.starts_with("rvrt_"));

    // Only hashes are stored.
    let stored: Vec<String> = crate::db::server::with_server_db(&e.server_db, |c| {
        let mut st = c.prepare("SELECT token_sha256 FROM oauth_tokens").map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    assert_eq!(stored.len(), 2);
    assert!(!stored.contains(&access) && !stored.contains(&refresh));
    assert!(stored.contains(&crate::auth::app_tokens::hash_secret(&access)));

    // The access token works at /api/mcp with the scopes granted.
    let a = mcp(&e, Some(&access), "tools/list").await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    let names = tool_names(&a);
    assert!(names.contains(&"search_mail".to_string()));
    assert!(!names.contains(&"send_draft".to_string()) && !names.contains(&"list_events".to_string()));

    // A connection next to the agent tokens: named after the app, scopes editable, revocable.
    let list = connections(&e).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["name"], "Example Assistant");
    assert_eq!(list[0]["scope"], "mail.read");

    // Refresh rotates the refresh token.
    let r = token(&e, &[("grant_type", "refresh_token"), ("refresh_token", &refresh), ("client_id", &client_id)], None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let access2 = r.json["access_token"].as_str().unwrap().to_string();
    let refresh2 = r.json["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(refresh2, refresh);
    assert_eq!(mcp(&e, Some(&access2), "tools/list").await.status, StatusCode::OK);

    // The user revokes the connection in Settings: its tokens stop working.
    let id = list[0]["id"].as_str().unwrap().to_string();
    let mut req = Request::builder().method("DELETE").uri(format!("/api/tokens/{id}")).header("x-requested-with", "XMLHttpRequest");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    assert_eq!(call(&e.app, req.body(Body::empty()).unwrap()).await.status, StatusCode::OK);
    assert_eq!(mcp(&e, Some(&access2), "tools/list").await.status, StatusCode::UNAUTHORIZED);
    let r = token(&e, &[("grant_type", "refresh_token"), ("refresh_token", &refresh2), ("client_id", &client_id)], None).await;
    assert_eq!(r.json["error"], "invalid_grant");
}

async fn refresh(e: &Env, client_id: &str, refresh: &str, scope: Option<&str>) -> Answer {
    let mut form = vec![("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", client_id)];
    if let Some(s) = scope {
        form.push(("scope", s));
    }
    token(e, &form, None).await
}

/// Move a used refresh token's use back by `secs` (out of the grace window).
async fn age_refresh(e: &Env, refresh: &str, secs: i64) {
    let hash = crate::auth::app_tokens::hash_secret(refresh);
    crate::db::server::with_server_db(&e.server_db, move |c| {
        c.execute("UPDATE oauth_tokens SET used_at = used_at - ?2 WHERE token_sha256 = ?1", rusqlite::params![hash, secs]).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_reused_refresh_token_revokes_the_connection() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let (_, refresh1) = connect(&e, &client_id, &["mail.read"]).await;
    let r = refresh(&e, &client_id, &refresh1, None).await;
    let access2 = r.json["access_token"].as_str().unwrap().to_string();
    // The old one again (stolen), after the grace minute: refused, and the whole connection goes.
    age_refresh(&e, &refresh1, crate::db::oauth::REFRESH_GRACE_SECS + 1).await;
    let again = refresh(&e, &client_id, &refresh1, None).await;
    assert_eq!((again.status, again.json["error"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_grant")));
    assert_eq!(mcp(&e, Some(&access2), "tools/list").await.status, StatusCode::UNAUTHORIZED);
    assert!(connections(&e).await.is_empty());
}

#[tokio::test]
async fn the_refresh_token_just_replaced_is_refused_without_revoking() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let (_, refresh1) = connect(&e, &client_id, &["mail.read"]).await;
    let r = refresh(&e, &client_id, &refresh1, None).await;
    let (access2, refresh2) = (r.json["access_token"].as_str().unwrap().to_string(), r.json["refresh_token"].as_str().unwrap().to_string());
    // A second worker, or a retry after a lost answer, within the minute: refused, nothing revoked.
    let again = refresh(&e, &client_id, &refresh1, None).await;
    assert_eq!(again.json["error"], "invalid_grant", "{}", again.text);
    assert_eq!(mcp(&e, Some(&access2), "tools/list").await.status, StatusCode::OK);
    assert_eq!(connections(&e).await.len(), 1);
    // Once its successor was used, the old one again is a replay.
    let r = refresh(&e, &client_id, &refresh2, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let access3 = r.json["access_token"].as_str().unwrap().to_string();
    assert_eq!(refresh(&e, &client_id, &refresh1, None).await.json["error"], "invalid_grant");
    assert_eq!(mcp(&e, Some(&access3), "tools/list").await.status, StatusCode::UNAUTHORIZED);
    assert!(connections(&e).await.is_empty());
}

#[tokio::test]
async fn a_refused_refresh_leaves_the_token_usable() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let (_, refresh1) = connect(&e, &client_id, &["mail.read", "calendar.read"]).await;
    // The user narrows the connection in Settings; the app still asks for what it had.
    let id = connections(&e).await[0]["id"].as_str().unwrap().to_string();
    crate::db::server::with_server_db(&e.server_db, move |c| c.execute("UPDATE app_tokens SET scope = 'mail.read' WHERE id = ?1", [id]).map_err(|e| e.to_string()))
        .await
        .unwrap();
    let a = refresh(&e, &client_id, &refresh1, Some("mail.read calendar.read")).await;
    assert_eq!(a.json["error"], "invalid_scope");
    let a = refresh(&e, &client_id, &refresh1, Some("mail.read")).await;
    assert_eq!(a.status, StatusCode::OK, "the same token still works: {}", a.text);
    assert_eq!(connections(&e).await.len(), 1, "and nothing was revoked");
}

#[tokio::test]
async fn a_refresh_may_ask_for_fewer_scopes() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let (_, refresh1) = connect(&e, &client_id, &["mail.read", "calendar.read"]).await;
    let a = refresh(&e, &client_id, &refresh1, Some("mail.read")).await;
    assert_eq!((a.status, a.json["scope"].as_str()), (StatusCode::OK, Some("mail.read")), "{}", a.text);
    let narrow = a.json["access_token"].as_str().unwrap().to_string();
    let names = tool_names(&mcp(&e, Some(&narrow), "tools/list").await);
    assert!(names.contains(&"search_mail".to_string()) && !names.contains(&"list_events".to_string()), "{names:?}");
    // The new refresh token keeps the connection's scopes (RFC 6749 §6).
    let a = refresh(&e, &client_id, a.json["refresh_token"].as_str().unwrap(), None).await;
    assert_eq!(a.json["scope"], "mail.read calendar.read");
    let wide = a.json["access_token"].as_str().unwrap().to_string();
    assert!(tool_names(&mcp(&e, Some(&wide), "tools/list").await).contains(&"list_events".to_string()));
}

#[tokio::test]
async fn only_the_last_few_used_refresh_tokens_are_kept() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let (_, mut current) = connect(&e, &client_id, &["mail.read"]).await;
    for _ in 0..12 {
        let a = refresh(&e, &client_id, &current, None).await;
        assert_eq!(a.status, StatusCode::OK, "{}", a.text);
        current = a.json["refresh_token"].as_str().unwrap().to_string();
    }
    let used: i64 = crate::db::server::with_server_db(&e.server_db, |c| {
        c.query_row("SELECT COUNT(*) FROM oauth_tokens WHERE kind = 'refresh' AND used_at IS NOT NULL", [], |r| r.get(0)).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    assert_eq!(used, crate::db::oauth::USED_REFRESH_KEEP);
}

#[tokio::test]
async fn a_replayed_code_is_refused_and_revokes_what_it_made() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let code = code_for(&e, &client_id, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("client_id", &client_id), ("code_verifier", VERIFIER)];
    let first = token(&e, &form, None).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text);
    let access = first.json["access_token"].as_str().unwrap().to_string();
    let second = token(&e, &form, None).await;
    assert_eq!(second.json["error"], "invalid_grant");
    assert_eq!(mcp(&e, Some(&access), "tools/list").await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn pkce_is_required_and_s256_only() {
    let e = env().await;
    let client_id = public_client(&e).await;
    for (extra, why) in [
        (vec![("code_challenge_method", "plain")], "plain"),
        (vec![("code_challenge_method", "")], "no method (plain by default)"),
        (vec![("code_challenge", "")], "no challenge"),
        (vec![("code_challenge", "too-short")], "not a SHA-256"),
    ] {
        let a = get(&e.app, &format!("/api/oauth/authorize?{}", auth_query(&client_id, &extra))).await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{why}");
        assert!(a.headers.get("location").is_none(), "{why}: never redirected");
        assert!(a.text.contains("PKCE"), "{why}: {}", a.text);
    }
    // A wrong verifier (and none) at the exchange; the code is used up either way.
    let code = code_for(&e, &client_id, &["mail.read"]).await;
    let a = token(&e, &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("client_id", &client_id), ("code_verifier", &"a".repeat(43))], None).await;
    assert_eq!(a.json["error"], "invalid_grant");
    let code = code_for(&e, &client_id, &["mail.read"]).await;
    let a = token(&e, &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("client_id", &client_id)], None).await;
    assert_eq!(a.json["error"], "invalid_grant");
    // The challenge itself as verifier (a plain downgrade) does not pass.
    let code = code_for(&e, &client_id, &["mail.read"]).await;
    let a = token(&e, &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("client_id", &client_id), ("code_verifier", CHALLENGE)], None).await;
    assert_eq!(a.json["error"], "invalid_grant");
}

#[tokio::test]
async fn registered_redirect_uris_are_https_or_loopback() {
    let e = env().await;
    for bad in ["http://client.example.com/cb", "javascript:alert(1)", "https://client.example.com/cb#x"] {
        let a = register(&e, json!({ "redirect_uris": [bad], "token_endpoint_auth_method": "none" })).await;
        assert_eq!((a.status, a.json["error"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_redirect_uri")), "{bad}");
    }
    assert_eq!(register(&e, json!({ "redirect_uris": [] })).await.json["error"], "invalid_redirect_uri");
    let e = env().await;
    assert_eq!(register(&e, json!({ "redirect_uris": ["https://u:p@client.example.com/cb"] })).await.json["error"], "invalid_redirect_uri");
    assert_eq!(register(&e, json!({ "redirect_uris": [REDIRECT], "grant_types": ["client_credentials"] })).await.json["error"], "invalid_client_metadata");
    // A burst of 5 registrations per address: a fresh router for the rest.
    let e = env().await;
    let native = register(&e, json!({ "redirect_uris": ["http://127.0.0.1:4000/cb"], "token_endpoint_auth_method": "none" })).await;
    assert_eq!(native.status, StatusCode::CREATED, "loopback http for native apps");
}

#[tokio::test]
async fn redirect_uris_are_checked_and_never_used_for_errors() {
    let e = env().await;
    let client_id = public_client(&e).await;
    // Another redirect URI than registered: a page, no redirect anywhere.
    let a = get(&e.app, &format!("/api/oauth/authorize?{}", auth_query(&client_id, &[("redirect_uri", "https://evil.example/cb")]))).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.headers.get("location").is_none());
    assert!(a.headers["content-security-policy"].to_str().unwrap().contains("frame-ancestors 'none'"));
    // An unknown client, a wrong response type, another resource: also pages,
    // not error redirects to a URI anyone could have registered.
    for extra in [vec![("client_id", "rvc_unknown")], vec![("response_type", "token")], vec![("resource", "https://evil.example/api/mcp")]] {
        let a = get(&e.app, &format!("/api/oauth/authorize?{}", auth_query(&client_id, &extra))).await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{extra:?}");
        assert!(a.headers.get("location").is_none(), "{extra:?}");
    }
    // A parameter given twice.
    let twice = format!("{}&state=again", auth_query(&client_id, &[]));
    assert_eq!(get(&e.app, &format!("/api/oauth/authorize?{twice}")).await.status, StatusCode::BAD_REQUEST);
    // Markup in a message is escaped.
    let a = get(&e.app, &format!("/api/oauth/authorize?{}", query(&[("client_id", "<script>x</script>")]))).await;
    assert!(!a.text.contains("<script>"));

    // The exchange needs the same redirect_uri as the request.
    let code = code_for(&e, &client_id, &["mail.read"]).await;
    let a = token(&e, &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", "https://client.example.com/other"), ("client_id", &client_id), ("code_verifier", VERIFIER)], None).await;
    assert_eq!(a.json["error"], "invalid_grant");
}

#[tokio::test]
async fn the_consent_needs_a_session_and_the_csrf_header() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let raw = auth_query(&client_id, &[]);
    let body = json!({ "request": raw, "approve": true, "scopes": ["mail.read"] }).to_string();
    // Without the CSRF header (a form posted from another site): refused.
    let mut req = Request::builder().method("POST").uri("/api/oauth/consent").header("content-type", "application/json");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    assert_eq!(call(&e.app, req.body(Body::from(body.clone())).unwrap()).await.status, StatusCode::FORBIDDEN);
    // Without a session.
    let req = Request::builder()
        .method("POST")
        .uri("/api/oauth/consent")
        .header("content-type", "application/json")
        .header("x-requested-with", "XMLHttpRequest");
    assert_eq!(call(&e.app, req.body(Body::from(body)).unwrap()).await.status, StatusCode::UNAUTHORIZED);
    let req = Request::builder().uri(format!("/api/oauth/consent?{}", query(&[("request", &raw)])));
    assert_eq!(call(&e.app, req.body(Body::empty()).unwrap()).await.status, StatusCode::UNAUTHORIZED);
    // The web app's page for it cannot be framed, even without a CSP, in
    // any spelling of the address.
    for uri in [format!("/mail?{}", query(&[("authorize", &raw)])), format!("/mail/?{}", query(&[("authorize", &raw)])), "/mail?%61uthorize=x".into()] {
        let a = get(&e.app, &uri).await;
        assert_eq!(a.headers["x-frame-options"], "DENY", "{uri}");
        assert_eq!(a.headers["referrer-policy"], "no-referrer", "{uri}");
    }
}

#[tokio::test]
async fn the_user_picks_only_from_what_the_app_asked_for() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let raw = auth_query(&client_id, &[("scope", "mail.read")]);
    let a = consent(&e, &raw, true, &["mail.read", "mail.send"]).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.json["error"]["code"], "OAUTH_REQUEST_INVALID");
    assert_eq!(consent(&e, &raw, true, &[]).await.status, StatusCode::BAD_REQUEST, "at least one");
    // No (known) scope asked for: everything offered, nothing ticked.
    let wide = auth_query(&client_id, &[("scope", "openid profile")]);
    let info = consent_info(&e, &wide).await;
    let scopes = info.json["scopes"].as_array().unwrap();
    // Chat's only where the user has chat, Files' only with FILES_ENABLED (neither here).
    let all: Vec<&str> =
        crate::auth::app_tokens::MCP_SCOPES.iter().copied().filter(|s| !s.starts_with("chat.") && !s.starts_with("files.")).collect();
    assert_eq!(scopes.iter().map(|s| s["scope"].as_str().unwrap()).collect::<Vec<_>>(), all);
    assert!(scopes.iter().all(|s| s["checked"] == false));

    // Connected once (sending after a fresh sign-in): its scopes are ticked
    // next time, sending still never by itself.
    e.admin.stamp_ago(&e.account_id, std::time::Duration::from_secs(1));
    connect(&e, &client_id, &["mail.read", "mail.send"]).await;
    let info = consent_info(&e, &wide).await;
    assert_eq!(info.json["reconnect"], true);
    let ticked: Vec<&str> = info.json["scopes"].as_array().unwrap().iter().filter(|s| s["checked"] == true).map(|s| s["scope"].as_str().unwrap()).collect();
    assert_eq!(ticked, ["mail.read"], "not calendar.read, which it was not given");
}

#[tokio::test]
async fn sending_needs_a_recent_sign_in() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let raw = auth_query(&client_id, &[]);
    let a = consent(&e, &raw, true, &["mail.read", "mail.send"]).await;
    assert_eq!((a.status, a.json["error"]["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("REAUTH_REQUIRED")), "{}", a.text);
    e.admin.stamp_ago(&e.account_id, crate::routes::admin::REAUTH_TTL + std::time::Duration::from_secs(5));
    assert_eq!(consent(&e, &raw, true, &["mail.send"]).await.status, StatusCode::UNAUTHORIZED, "a stale one is not enough");
    // Without sending, no sign-in needed; denying never.
    assert_eq!(consent(&e, &raw, true, &["mail.read"]).await.status, StatusCode::OK);
    assert_eq!(consent(&e, &raw, false, &["mail.send"]).await.status, StatusCode::OK);
    e.admin.stamp_ago(&e.account_id, std::time::Duration::from_secs(1));
    assert_eq!(consent(&e, &raw, true, &["mail.read", "mail.send"]).await.status, StatusCode::OK);
}

#[tokio::test]
async fn changing_files_needs_a_recent_sign_in() {
    let e = env_with(|c| c.files_enabled = true).await;
    let client_id = public_client(&e).await;
    let raw = auth_query(&client_id, &[("scope", "files.read files.write")]);
    let a = consent(&e, &raw, true, &["files.read", "files.write"]).await;
    assert_eq!((a.status, a.json["error"]["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("REAUTH_REQUIRED")), "{}", a.text);
    // Reading alone needs nothing more.
    assert_eq!(consent(&e, &raw, true, &["files.read"]).await.status, StatusCode::OK);
    e.admin.stamp_ago(&e.account_id, std::time::Duration::from_secs(1));
    assert_eq!(consent(&e, &raw, true, &["files.read", "files.write"]).await.status, StatusCode::OK);
}

#[tokio::test]
async fn the_consent_shows_who_the_app_claims_to_be_and_where_it_really_goes() {
    let e = env().await;
    // "Claude" with a zero-width space and a right-to-left override, going
    // back to a look-alike of claude.ai (a Cyrillic а).
    let a = register(
        &e,
        json!({ "client_name": "Cl\u{200B}aude \u{202E}deifirev", "redirect_uris": ["https://cl\u{0430}ude.ai/cb"], "token_endpoint_auth_method": "none" }),
    )
    .await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.text);
    assert_eq!(a.json["client_name"], "Claude deifirev", "format characters are stripped");
    let client_id = a.json["client_id"].as_str().unwrap().to_string();
    let redirect = a.json["redirect_uris"][0].as_str().unwrap().to_string();
    let raw = auth_query(&client_id, &[("redirect_uri", &redirect)]);
    let info = consent_info(&e, &raw).await;
    assert_eq!(info.status, StatusCode::OK, "{}", info.text);
    assert_eq!(info.json["redirect_idn"], true);
    assert_eq!(info.json["redirect_origin"], "https://cl\u{0430}ude.ai");
    assert!(info.json["redirect_origin_ascii"].as_str().unwrap().starts_with("https://xn--"));
    assert_eq!(info.json["reconnect"], false);
}

#[tokio::test]
async fn denying_sends_access_denied_back() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let a = consent(&e, &auth_query(&client_id, &[]), false, &[]).await;
    assert_eq!(a.status, StatusCode::OK);
    let redirect = a.json["redirect"].as_str().unwrap();
    assert_eq!(param(redirect, "error").as_deref(), Some("access_denied"));
    assert_eq!(param(redirect, "state").as_deref(), Some("xyz-state"));
    assert!(param(redirect, "code").is_none());
    assert!(connections(&e).await.is_empty());
}

#[tokio::test]
async fn confidential_clients_authenticate() {
    let e = env().await;
    let a = register(&e, json!({ "client_name": "Server app", "redirect_uris": [REDIRECT] })).await;
    assert_eq!(a.json["token_endpoint_auth_method"], "client_secret_basic", "RFC 7591's default");
    let (id, secret) = (a.json["client_id"].as_str().unwrap().to_string(), a.json["client_secret"].as_str().unwrap().to_string());
    let code = code_for(&e, &id, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("code_verifier", VERIFIER)];
    let basic = |s: &str| base64::engine::general_purpose::STANDARD.encode(format!("{id}:{s}"));
    let wrong = token(&e, &form, Some(&basic("nope"))).await;
    assert_eq!((wrong.status, wrong.json["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("invalid_client")));
    assert!(wrong.headers["www-authenticate"].to_str().unwrap().starts_with("Basic"));
    // The failed attempt used the code up: get a new one.
    let code = code_for(&e, &id, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("code_verifier", VERIFIER), ("client_id", &id)];
    assert_eq!(token(&e, &form, None).await.json["error"], "invalid_client", "no secret");
    // The secret in the body: not how this client registered.
    let code = code_for(&e, &id, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("code_verifier", VERIFIER), ("client_id", &id), ("client_secret", &secret)];
    assert_eq!(token(&e, &form, None).await.json["error"], "invalid_client", "client_secret_post for a client_secret_basic client");
    let code = code_for(&e, &id, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("code_verifier", VERIFIER)];
    let ok = token(&e, &form, Some(&basic(&secret))).await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text);
}

#[tokio::test]
async fn clients_authenticate_the_way_they_registered() {
    let e = env().await;
    let a = register(&e, json!({ "client_name": "Post app", "redirect_uris": [REDIRECT], "token_endpoint_auth_method": "client_secret_post" })).await;
    let (id, secret) = (a.json["client_id"].as_str().unwrap().to_string(), a.json["client_secret"].as_str().unwrap().to_string());
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{id}:{secret}"));
    let code = code_for(&e, &id, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("code_verifier", VERIFIER)];
    assert_eq!(token(&e, &form, Some(&basic)).await.json["error"], "invalid_client", "Basic for a client_secret_post client");
    let code = code_for(&e, &id, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("code_verifier", VERIFIER), ("client_id", &id), ("client_secret", &secret)];
    assert_eq!(token(&e, &form, None).await.status, StatusCode::OK);

    // A public client: no secret, or Basic with an empty one.
    let public = public_client(&e).await;
    let code = code_for(&e, &public, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("code_verifier", VERIFIER), ("client_id", &public), ("client_secret", "made-up")];
    assert_eq!(token(&e, &form, None).await.json["error"], "invalid_client", "a secret for a public client");
    let code = code_for(&e, &public, &["mail.read"]).await;
    let form = [("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", REDIRECT), ("code_verifier", VERIFIER)];
    let empty = base64::engine::general_purpose::STANDARD.encode(format!("{public}:"));
    assert_eq!(token(&e, &form, Some(&empty)).await.status, StatusCode::OK);
}

#[tokio::test]
async fn tokens_are_bound_to_the_client_and_the_resource() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let other = public_client(&e).await;
    let code = code_for(&e, &client_id, &["mail.read"]).await;
    let a = token(&e, &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("client_id", &other), ("code_verifier", VERIFIER)], None).await;
    assert_eq!(a.json["error"], "invalid_grant", "another client's code");
    let code = code_for(&e, &client_id, &["mail.read"]).await;
    let a = token(
        &e,
        &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("client_id", &client_id), ("code_verifier", VERIFIER), ("resource", "https://evil.example/api/mcp")],
        None,
    )
    .await;
    assert_eq!(a.json["error"], "invalid_target");

    let (access, refresh) = connect(&e, &client_id, &["mail.read"]).await;
    let a = token(&e, &[("grant_type", "refresh_token"), ("refresh_token", &refresh), ("client_id", &other)], None).await;
    assert_eq!(a.json["error"], "invalid_grant", "another client's refresh token");
    let a = token(&e, &[("grant_type", "refresh_token"), ("refresh_token", &refresh), ("client_id", &client_id), ("scope", "mail.send")], None).await;
    assert_eq!(a.json["error"], "invalid_scope", "no widening on refresh");

    // An access token stored for another MCP URL is refused here.
    let hash = crate::auth::app_tokens::hash_secret(&access);
    crate::db::server::with_server_db(&e.server_db, move |c| {
        c.execute("UPDATE oauth_tokens SET resource = 'https://other.example.com/api/mcp' WHERE token_sha256 = ?1", [hash]).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let a = mcp(&e, Some(&access), "tools/list").await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    assert!(a.headers["www-authenticate"].to_str().unwrap().contains("invalid_token"));
}

#[tokio::test]
async fn an_expired_access_token_says_so() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let (access, _) = connect(&e, &client_id, &["mail.read"]).await;
    crate::db::server::with_server_db(&e.server_db, |c| c.execute("UPDATE oauth_tokens SET expires_at = 1 WHERE kind = 'access'", []).map_err(|e| e.to_string()))
        .await
        .unwrap();
    let a = mcp(&e, Some(&access), "tools/list").await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    let www = a.headers["www-authenticate"].to_str().unwrap();
    assert!(www.contains(r#"error="invalid_token""#) && www.contains("resource_metadata="), "{www}");
    // A made-up access token is a failure like a wrong rave_ token.
    assert_eq!(mcp(&e, Some("rvat_madeup"), "tools/list").await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_connection_ends_on_the_date_the_user_chose() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let now = chrono::Utc::now().timestamp();
    // The consent names the end; a date that has passed is refused.
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/oauth/consent")
        .header("content-type", "application/json")
        .header("x-requested-with", "XMLHttpRequest");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    let body = |end: i64| json!({ "request": auth_query(&client_id, &[]), "approve": true, "scopes": ["mail.read"], "expires_at": end }).to_string();
    let past = call(&e.app, req.body(Body::from(body(now - 60))).unwrap()).await;
    assert_eq!((past.status, past.json["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("TOKEN_EXPIRY")), "{}", past.text);
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/oauth/consent")
        .header("content-type", "application/json")
        .header("x-requested-with", "XMLHttpRequest");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    let end = now + 1800;
    let a = call(&e.app, req.body(Body::from(body(end))).unwrap()).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    let code = param(a.json["redirect"].as_str().unwrap(), "code").unwrap();
    let a = token(
        &e,
        &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("client_id", &client_id), ("code_verifier", VERIFIER), ("resource", MCP)],
        None,
    )
    .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    // Half an hour left: the access token lasts that, not an hour.
    let expires_in = a.json["expires_in"].as_i64().unwrap();
    assert!((1700..=1800).contains(&expires_in), "{expires_in}");
    let (access, refresh_token) = (a.json["access_token"].as_str().unwrap().to_string(), a.json["refresh_token"].as_str().unwrap().to_string());
    let listed = connections(&e).await;
    assert_eq!((listed[0]["expires_at"].as_i64(), listed[0]["kind"].as_str()), (Some(end), Some("connection")));
    assert_eq!(mcp(&e, Some(&access), "tools/list").await.status, StatusCode::OK);

    // The end passes: the access token is refused with the date, and refreshing does not help.
    crate::db::server::with_server_db(&e.server_db, |c| c.execute("UPDATE app_tokens SET expires_at = 100", []).map_err(|e| e.to_string()))
        .await
        .unwrap();
    let refused = mcp(&e, Some(&access), "tools/list").await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert!(refused.text.contains("expired on 1970-01-01"), "{}", refused.text);
    let r = refresh(&e, &client_id, &refresh_token, None).await;
    assert_eq!((r.status, r.json["error"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_grant")));
    assert!(r.text.contains("ended on"), "{}", r.text);
}

/// PATCH /api/tokens/{id} from the session.
async fn patch_token(e: &Env, id: &str, body: Value) -> Answer {
    let mut req = Request::builder()
        .method("PATCH")
        .uri(format!("/api/tokens/{id}"))
        .header("content-type", "application/json")
        .header("x-requested-with", "XMLHttpRequest");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    call(&e.app, req.body(Body::from(body.to_string())).unwrap()).await
}

/// Run `sql` with the connection's id and `at`.
async fn set(e: &Env, id: &str, sql: &'static str, at: i64) {
    let id = id.to_string();
    crate::db::server::with_server_db(&e.server_db, move |c| c.execute(sql, rusqlite::params![id, at]).map_err(|e| e.to_string())).await.unwrap();
}

/// The unused refresh token's expiry and the connection's end.
async fn ends(e: &Env, id: &str) -> (i64, Option<i64>) {
    let id = id.to_string();
    crate::db::server::with_server_db(&e.server_db, move |c| {
        c.query_row(
            "SELECT o.expires_at, a.expires_at FROM oauth_tokens o JOIN app_tokens a ON a.id = o.grant_id
             WHERE o.grant_id = ?1 AND o.kind = 'refresh' AND o.used_at IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())
    })
    .await
    .unwrap()
}

/// A later end date reaches the connection's refresh token (capped at the
/// old end when it was issued), before the old end and after it; one that
/// cannot come back is refused and nothing changes.
#[tokio::test]
async fn a_later_end_date_keeps_a_connection_renewable() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let (_, refresh_token) = connect(&e, &client_id, &["mail.read"]).await;
    let id = connections(&e).await[0]["id"].as_str().unwrap().to_string();
    let now = chrono::Utc::now().timestamp();
    e.admin.stamp_ago(&e.account_id, std::time::Duration::from_secs(1));
    let ttl = crate::mcp::oauth::REFRESH_TTL;

    // An end soon: the refresh token is cut to it, as if issued under it.
    let a = patch_token(&e, &id, json!({ "expires_at": now + 600 })).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    set(&e, &id, "UPDATE oauth_tokens SET expires_at = ?2 WHERE grant_id = ?1 AND kind = 'refresh'", now + 600).await;
    // Moved later before it comes: the refresh token follows.
    let a = patch_token(&e, &id, json!({ "expires_at": now + 7 * 86400 })).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    assert_eq!(ends(&e, &id).await, (now + 7 * 86400, Some(now + 7 * 86400)));
    // No end at all: as long as a refresh token lives.
    let a = patch_token(&e, &id, json!({ "expires_at": null })).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    let (refresh_until, end) = ends(&e, &id).await;
    assert!(end.is_none() && (now + ttl - 5..=now + ttl + 5).contains(&refresh_until), "{refresh_until}");

    // The end has passed (the refresh token with it): a later date brings it back.
    set(&e, &id, "UPDATE app_tokens SET expires_at = ?2 WHERE id = ?1", now - 60).await;
    set(&e, &id, "UPDATE oauth_tokens SET expires_at = ?2 WHERE grant_id = ?1", now - 60).await;
    assert_eq!(refresh(&e, &client_id, &refresh_token, None).await.json["error"], "invalid_grant");
    let a = patch_token(&e, &id, json!({ "expires_at": now + 30 * 86400 })).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    let r = refresh(&e, &client_id, &refresh_token, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let next = r.json["refresh_token"].as_str().unwrap().to_string();

    // Ended, and its refresh token older than a refresh token may live: refused, the date unchanged.
    set(&e, &id, "UPDATE app_tokens SET expires_at = ?2 WHERE id = ?1", now - 60).await;
    set(&e, &id, "UPDATE oauth_tokens SET expires_at = ?2, created_at = ?2 - 100 WHERE grant_id = ?1", now - ttl).await;
    let a = patch_token(&e, &id, json!({ "expires_at": now + 30 * 86400 })).await;
    assert_eq!((a.status, a.json["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("CONNECTION_ENDED")), "{}", a.text);
    assert_eq!(ends(&e, &id).await.1, Some(now - 60));
    assert_eq!(refresh(&e, &client_id, &next, None).await.json["error"], "invalid_grant");
}

#[tokio::test]
async fn revocation_endpoint() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let other = public_client(&e).await;
    let (access, refresh) = connect(&e, &client_id, &["mail.read"]).await;
    // Another client cannot revoke it; unknown tokens are fine (200).
    assert_eq!(revoke(&e, &[("token", &refresh), ("client_id", &other)]).await.status, StatusCode::OK);
    assert_eq!(mcp(&e, Some(&access), "tools/list").await.status, StatusCode::OK);
    assert_eq!(revoke(&e, &[("token", "rvrt_unknown"), ("client_id", &client_id)]).await.status, StatusCode::OK);
    // The access token alone.
    assert_eq!(revoke(&e, &[("token", &access), ("client_id", &client_id), ("token_type_hint", "access_token")]).await.status, StatusCode::OK);
    assert_eq!(mcp(&e, Some(&access), "tools/list").await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(connections(&e).await.len(), 1, "the connection stays");
    // The refresh token: the whole connection.
    assert_eq!(revoke(&e, &[("token", &refresh), ("client_id", &client_id)]).await.status, StatusCode::OK);
    assert!(connections(&e).await.is_empty());
}

#[tokio::test]
async fn reconnecting_replaces_the_connection() {
    let e = env().await;
    let client_id = public_client(&e).await;
    let (first, _) = connect(&e, &client_id, &["mail.read"]).await;
    assert_eq!(consent_info(&e, &auth_query(&client_id, &[])).await.json["reconnect"], true);
    let (second, _) = connect(&e, &client_id, &["calendar.read"]).await;
    assert_eq!(mcp(&e, Some(&first), "tools/list").await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(mcp(&e, Some(&second), "tools/list").await.status, StatusCode::OK);
    let list = connections(&e).await;
    assert_eq!((list.len(), list[0]["scope"].as_str()), (1, Some("calendar.read")));
}

#[tokio::test]
async fn a_connection_is_not_a_rave_token() {
    let e = env().await;
    let client_id = public_client(&e).await;
    connect(&e, &client_id, &["mail.read"]).await;
    let id = connections(&e).await[0]["id"].as_str().unwrap().to_string();
    // Its id with an empty or any secret is no bearer token.
    for t in [format!("rave_{id}_"), format!("rave_{id}_x")] {
        assert_eq!(mcp(&e, Some(&t), "tools/list").await.status, StatusCode::UNAUTHORIZED, "{t}");
    }
}

#[tokio::test]
async fn registration_is_limited_per_address() {
    let e = env().await;
    let mut limited = false;
    for _ in 0..15 {
        let a = register(&e, json!({ "redirect_uris": [REDIRECT], "token_endpoint_auth_method": "none" })).await;
        if a.status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
        assert_eq!(a.status, StatusCode::CREATED);
    }
    assert!(limited, "a burst of 5, then one every 10 minutes");
}

/// Never-used registrations from `from`, `n` of them, made at `at`.
async fn fill_registrations(e: &Env, from: &'static str, n: usize, at: i64) {
    crate::db::server::with_server_db(&e.server_db, move |c| {
        for i in 0..n {
            c.execute(
                "INSERT INTO oauth_clients (client_id, client_name, redirect_uris, auth_method, created_at, registered_from) VALUES (?1, 'x', '[]', 'none', ?2, ?3)",
                rusqlite::params![format!("rvc_fill_{from}_{i}"), at, from],
            )?;
        }
        Ok::<_, crate::db::DbError>(())
    })
    .await
    .unwrap();
}

async fn registrations(e: &Env) -> i64 {
    crate::db::server::with_server_db(&e.server_db, |c| c.query_row("SELECT COUNT(*) FROM oauth_clients", [], |r| r.get(0)).map_err(|e| e.to_string()))
        .await
        .unwrap()
}

#[tokio::test]
async fn an_address_keeps_few_unused_registrations_and_the_oldest_make_room() {
    let e = env().await;
    let now = chrono::Utc::now().timestamp();
    // The test requests come from 127.0.0.1.
    fill_registrations(&e, "127.0.0.1", 20, now).await;
    let a = register(&e, json!({ "redirect_uris": [REDIRECT], "token_endpoint_auth_method": "none" })).await;
    assert_eq!((a.status, a.json["error"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("temporarily_unavailable")), "{}", a.text);

    // Never used for half an hour: gone at the next registration.
    let e = env().await;
    fill_registrations(&e, "127.0.0.1", 20, now - crate::db::oauth::UNUSED_CLIENT_SECS - 1).await;
    assert_eq!(register(&e, json!({ "redirect_uris": [REDIRECT], "token_endpoint_auth_method": "none" })).await.status, StatusCode::CREATED);
    assert_eq!(registrations(&e).await, 1);

    // The registrations full (from many addresses): the oldest never-used one makes room.
    let e = env().await;
    fill_registrations(&e, "2001:db8::", 1000, now).await;
    let client_id = public_client(&e).await;
    assert_eq!(registrations(&e).await, 1000);
    assert!(consent_info(&e, &auth_query(&client_id, &[])).await.status.is_success());
}

#[tokio::test]
async fn a_request_without_any_token_is_no_failed_guess() {
    let e = env().await;
    // Discovery probes (claude.ai's, from shared addresses): never 429.
    for _ in 0..30 {
        let a = mcp(&e, None, "tools/list").await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED);
        assert!(a.headers["www-authenticate"].to_str().unwrap().contains("resource_metadata="));
    }
    // Wrong tokens still count.
    let mut limited = false;
    for _ in 0..30 {
        if mcp(&e, Some("rvat_madeup"), "tools/list").await.status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited);
}

#[tokio::test]
async fn the_address_is_the_configured_one_never_the_request_headers() {
    let e = env().await;
    let req = Request::builder()
        .uri("/.well-known/oauth-authorization-server")
        .header("host", "evil.example")
        .header("x-forwarded-host", "evil.example")
        .header("x-forwarded-proto", "http")
        .body(Body::empty())
        .unwrap();
    let a = call(&e.app, req).await;
    assert_eq!(a.json["issuer"], ORIGIN);
    assert_eq!(a.headers["cache-control"], "no-store");
    assert_eq!(get(&e.app, "/.well-known/oauth-protected-resource/api/mcp").await.headers["cache-control"], "no-store");

    // Without a configured public origin (or with a plain-http one): OAuth is off.
    for origin in [None, Some("http://mail.example.com")] {
        let e = env_with(if origin.is_none() { |c: &mut AppConfig| c.webauthn_rp_origin = None } else { |c: &mut AppConfig| c.webauthn_rp_origin = Some("http://mail.example.com".into()) }).await;
        for uri in ["/.well-known/oauth-protected-resource/api/mcp", "/.well-known/oauth-authorization-server"] {
            assert_eq!(get(&e.app, uri).await.status, StatusCode::NOT_FOUND, "{origin:?} {uri}");
        }
        assert_eq!(register(&e, json!({ "redirect_uris": [REDIRECT] })).await.status, StatusCode::NOT_FOUND);
        let a = mcp(&e, None, "tools/list").await;
        assert!(!a.headers["www-authenticate"].to_str().unwrap().contains("resource_metadata"), "{origin:?}");
        let health = get(&e.app, "/api/health").await;
        assert!(!health.json["capabilities"].as_array().unwrap().contains(&json!("mcp_oauth")), "{origin:?}");
    }
}

#[tokio::test]
async fn discovery_under_a_base_path() {
    let e = env_with(|c| c.base_path = Some("/rave".into())).await;
    // Path insertion at the host's root (RFC 8414 §3.1, RFC 9728 §3.1), and under the base path.
    for uri in ["/.well-known/oauth-authorization-server/rave", "/.well-known/openid-configuration/rave", "/rave/.well-known/oauth-authorization-server"] {
        let a = get(&e.app, uri).await;
        assert_eq!(a.status, StatusCode::OK, "{uri}");
        assert_eq!(a.json["issuer"], "https://mail.example.com/rave", "{uri}");
        assert_eq!(a.json["token_endpoint"], "https://mail.example.com/rave/api/oauth/token");
    }
    for uri in ["/.well-known/oauth-protected-resource/rave/api/mcp", "/rave/.well-known/oauth-protected-resource/api/mcp"] {
        let a = get(&e.app, uri).await;
        assert_eq!(a.status, StatusCode::OK, "{uri}");
        assert_eq!(a.json["resource"], "https://mail.example.com/rave/api/mcp");
    }
}

#[tokio::test]
async fn mcp_oauth_enabled_false_turns_it_off() {
    let e = env_with(|c| c.mcp_oauth_enabled = false).await;
    for uri in ["/.well-known/oauth-protected-resource/api/mcp", "/.well-known/oauth-authorization-server"] {
        assert_eq!(get(&e.app, uri).await.status, StatusCode::NOT_FOUND, "{uri}");
    }
    assert_eq!(register(&e, json!({ "redirect_uris": [REDIRECT] })).await.status, StatusCode::NOT_FOUND);
    let a = mcp(&e, None, "tools/list").await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    assert!(!a.headers["www-authenticate"].to_str().unwrap().contains("resource_metadata"));
    assert_eq!(get(&e.app, "/api/oauth/authorize?client_id=x").await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn issued_tokens_stop_when_oauth_is_turned_off() {
    // Issue with OAuth on, then present to a router with it off (same database).
    let on = env().await;
    let client_id = public_client(&on).await;
    let (access, _) = connect(&on, &client_id, &["mail.read"]).await;
    let mut cfg = (*on.t.services.config).clone();
    cfg.mcp_oauth_enabled = false;
    let off = create_router(AppServices { config: Arc::new(cfg), ..on.t.services.clone() });
    let req = Request::builder()
        .method("POST")
        .uri("/api/mcp")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {access}"))
        .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string()))
        .unwrap();
    assert_eq!(call(&off, req).await.status, StatusCode::UNAUTHORIZED);
}

#[test]
fn the_rfc_7636_example_holds() {
    let digest = sha2::Sha256::digest(VERIFIER.as_bytes());
    assert_eq!(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest), CHALLENGE);
}

// ---------------------------------------------------------------------------
// Home Assistant: a client the user makes in Settings (its MCP integration
// takes a client ID and secret rather than registering itself)

const HA_MY: &str = "https://my.home-assistant.io/redirect/oauth";
const HA_LOCAL: &str = "http://homeassistant.local:8123/auth/external/callback";

/// A request as the signed-in user (session and CSRF header).
async fn as_user(e: &Env, method: &str, uri: &str, body: Option<Value>) -> Answer {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json").header("x-requested-with", "XMLHttpRequest");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    call(&e.app, req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string()))).unwrap()).await
}

async fn make_ha(e: &Env, body: Value) -> Answer {
    as_user(e, "POST", "/api/oauth/clients/home-assistant", Some(body)).await
}

/// Home Assistant's authorization request (homeassistant/components/mcp):
/// PKCE, the resource, every scope the metadata lists, and its own extras.
fn ha_query(client_id: &str, redirect: &str) -> String {
    let scopes = crate::auth::app_tokens::MCP_SCOPES.join(" ");
    query(&[
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("state", "ha-state"),
        ("access_type", "offline"),
        ("prompt", "consent"),
        ("scope", &scopes),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
        ("resource", MCP),
    ])
}

#[tokio::test]
async fn home_assistant_connects_with_the_client_made_in_settings() {
    let e = env().await;
    let a = make_ha(&e, json!({})).await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.text);
    assert_eq!(a.headers["cache-control"], "no-store");
    assert_eq!(a.json["client_name"], "Home Assistant");
    assert_eq!(a.json["redirect_uris"], json!([HA_MY]));
    assert_eq!(a.json["mcp_url"], MCP);
    let client_id = a.json["client_id"].as_str().unwrap().to_string();
    let secret = a.json["client_secret"].as_str().unwrap().to_string();
    assert!(client_id.starts_with("rvc_") && secret.len() >= 40);

    // Listed, the secret never again; only its hash is stored.
    let list = as_user(&e, "GET", "/api/oauth/clients", None).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.text);
    assert_eq!(list.json["mcp_url"], MCP);
    assert_eq!(list.json["clients"].as_array().unwrap().len(), 1);
    assert_eq!(list.json["clients"][0]["client_id"], client_id.as_str());
    assert_eq!(list.json["clients"][0]["connected"], false);
    assert!(!list.text.contains(&secret) && !list.text.contains("secret"), "{}", list.text);
    let id = client_id.clone();
    let stored = crate::db::server::with_server_db(&e.server_db, move |c| crate::db::oauth::find_client(c, &id)).await.unwrap().unwrap();
    assert_eq!(stored.secret_sha256.as_deref(), Some(crate::auth::app_tokens::hash_secret(&secret).as_str()));
    assert_eq!(stored.auth_method, "client_secret_post");

    // Home Assistant's request is accepted, through the consent.
    let raw = ha_query(&client_id, HA_MY);
    let a = get(&e.app, &format!("/api/oauth/authorize?{raw}")).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER, "{}", a.text);
    let info = consent_info(&e, &raw).await;
    assert_eq!(info.status, StatusCode::OK, "{}", info.text);
    assert_eq!(info.json["client_name"], "Home Assistant");
    assert_eq!(info.json["redirect_origin"], "https://my.home-assistant.io");
    let a = consent(&e, &raw, true, &["calendar.read", "tasks.read"]).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    let redirect = a.json["redirect"].as_str().unwrap();
    assert!(redirect.starts_with(HA_MY), "{redirect}");
    let code = param(redirect, "code").unwrap();

    // The token request as HA sends it (client_secret_post, the resource);
    // without the secret it is refused.
    let form = |secret: &str| -> Vec<(&str, String)> {
        vec![
            ("grant_type", "authorization_code".into()),
            ("code", code.clone()),
            ("redirect_uri", HA_MY.into()),
            ("code_verifier", VERIFIER.into()),
            ("resource", MCP.into()),
            ("client_id", client_id.clone()),
            ("client_secret", secret.into()),
        ]
    };
    let wrong = form("not-the-secret");
    let wrong: Vec<(&str, &str)> = wrong.iter().map(|(k, v)| (*k, v.as_str())).collect();
    assert_eq!(token(&e, &wrong, None).await.status, StatusCode::UNAUTHORIZED);
    let right = form(&secret);
    let right: Vec<(&str, &str)> = right.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let t = token(&e, &right, None).await;
    assert_eq!(t.status, StatusCode::OK, "{}", t.text);
    let access = t.json["access_token"].as_str().unwrap().to_string();
    assert_eq!(mcp(&e, Some(&access), "tools/list").await.status, StatusCode::OK);

    // A connection named Home Assistant next to the agent tokens; the client shows connected.
    let conns = connections(&e).await;
    assert_eq!(conns.len(), 1);
    assert_eq!(conns[0]["name"], "Home Assistant");
    let list = as_user(&e, "GET", "/api/oauth/clients", None).await;
    assert_eq!(list.json["clients"][0]["connected"], true);

    // Removing it disconnects Home Assistant.
    let a = as_user(&e, "DELETE", &format!("/api/oauth/clients/{client_id}"), None).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    assert_eq!(mcp(&e, Some(&access), "tools/list").await.status, StatusCode::UNAUTHORIZED);
    assert!(connections(&e).await.is_empty());
    assert!(as_user(&e, "GET", "/api/oauth/clients", None).await.json["clients"].as_array().unwrap().is_empty());
    assert_eq!(as_user(&e, "DELETE", &format!("/api/oauth/clients/{client_id}"), None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn home_assistant_redirects_are_its_own_only() {
    let e = env().await;
    // With HA's own address (no My Home Assistant): its callback there, plain http allowed.
    let a = make_ha(&e, json!({ "ha_url": "http://homeassistant.local:8123/" })).await;
    assert_eq!(a.status, StatusCode::CREATED, "{}", a.text);
    assert_eq!(a.json["redirect_uris"], json!([HA_MY, HA_LOCAL]));
    let client_id = a.json["client_id"].as_str().unwrap().to_string();
    for ok in [HA_MY, HA_LOCAL] {
        let a = get(&e.app, &format!("/api/oauth/authorize?{}", ha_query(&client_id, ok))).await;
        assert_eq!(a.status, StatusCode::SEE_OTHER, "{ok}: {}", a.text);
    }
    for bad in ["https://evil.example/cb", "http://homeassistant.local:8124/auth/external/callback", "https://my.home-assistant.io/redirect/oauth/x"] {
        let a = get(&e.app, &format!("/api/oauth/authorize?{}", ha_query(&client_id, bad))).await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{bad}");
        assert!(!a.headers.contains_key("location"), "{bad}: never sent there");
    }
    // Only an http(s) address of a host, as HA is opened.
    for bad in ["ftp://homeassistant.local", "http://homeassistant.local:8123/lovelace", "homeassistant.local", "http://user:pw@homeassistant.local"] {
        let a = make_ha(&e, json!({ "ha_url": bad })).await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(a.json["error"]["code"], "HA_ADDRESS_INVALID", "{bad}");
    }
}

#[tokio::test]
async fn a_home_assistant_client_is_its_makers_only() {
    let e = env().await;
    let client_id = make_ha(&e, json!({})).await.json["client_id"].as_str().unwrap().to_string();
    let (bob, _) = e.t.add_user("bob@example.com");
    let raw = ha_query(&client_id, HA_MY);
    let request = query(&[("request", &raw)]);
    let (status, body) = e.t.json_as(&bob, "GET", &format!("/api/oauth/consent?{request}"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "OAUTH_REQUEST_INVALID");
    let (status, _) = e.t.json_as(&bob, "POST", "/api/oauth/consent", Some(json!({ "request": raw, "approve": true, "scopes": ["mail.read"] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = e.t.json_as(&bob, "GET", "/api/oauth/clients", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["clients"].as_array().unwrap().is_empty());
    let (status, _) = e.t.json_as(&bob, "DELETE", &format!("/api/oauth/clients/{client_id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Making one needs the CSRF header like every change.
    let mut req = Request::builder().method("POST").uri("/api/oauth/clients/home-assistant").header("content-type", "application/json");
    for (k, v) in &e.session {
        req = req.header(*k, v);
    }
    assert_eq!(call(&e.app, req.body(Body::from("{}")).unwrap()).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn home_assistant_clients_wait_unpruned_up_to_a_limit() {
    let e = env().await;
    let first = make_ha(&e, json!({})).await.json["client_id"].as_str().unwrap().to_string();
    for _ in 1..5 {
        assert_eq!(make_ha(&e, json!({})).await.status, StatusCode::CREATED);
    }
    let a = make_ha(&e, json!({})).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.json["error"]["code"], "OAUTH_CLIENT_LIMIT");
    // Never used for a year: self-registered clients would be gone, this one stays.
    let id = first.clone();
    let kept = crate::db::server::with_server_db(&e.server_db, move |c| {
        crate::db::oauth::prune_clients(c, chrono::Utc::now().timestamp() + 365 * 86400)?;
        crate::db::oauth::find_client(c, &id)
    })
    .await
    .unwrap();
    assert!(kept.is_some_and(|c| c.owner_hash.is_some()));
}

#[tokio::test]
async fn home_assistant_needs_oauth_on() {
    let e = env_with(|c| c.mcp_oauth_enabled = false).await;
    let a = make_ha(&e, json!({})).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);
    assert_eq!(a.json["error"]["code"], "OAUTH_DISABLED");
    let list = as_user(&e, "GET", "/api/oauth/clients", None).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json["mcp_url"], Value::Null);
}
