//! SSO-only authentication policy through the real router.

use super::second_factor::{ADMIN, Auth, Env, PASSWORD, USER};
use super::*;
use crate::auth::session::AuthMethod;
use crate::auth::user_data::hash_email;
use crate::db::server::{OidcLink, OidcProviderRecord};
use serde_json::json;

fn oidc_auth(env: &Env) -> Auth {
    let store = &env.services.store;
    let browser = store.create_browser();
    let endpoint = |host: &str, port| ServerEndpoint { host: host.to_string(), port, tls: false };
    let marker = crate::auth::oidc::encode_mail_secret("test", "https://idp.example", "admin-sub").unwrap();
    let (token, account) = store.add_account_to_browser(
        &browser,
        ADMIN.to_string(),
        marker,
        hash_email(ADMIN),
        endpoint("imap.example.com", env.imap_port),
        endpoint("smtp.example.com", 587),
    );
    store.set_auth_method(&account, AuthMethod::Oidc);
    env.services.admin.stamp_ago(&account, Duration::from_secs(1));
    (browser, account, token)
}

async fn seed_provider(env: &Env) {
    let now = chrono::Utc::now().timestamp();
    let provider = OidcProviderRecord {
        id: "test".into(),
        display_name: "Test IdP".into(),
        issuer: "https://idp.example".into(),
        client_id: "client".into(),
        client_secret_sealed: None,
        redirect_uri: "http://localhost:3100/api/auth/oidc/test/callback".into(),
        scopes: "openid email profile offline_access".into(),
        enabled: true,
        trusted_admin_two_step: false,
        created_at: now,
        updated_at: now,
    };
    crate::db::server::with_server_db(&env.services.server_db, move |c| {
        crate::db::server::save_oidc_provider(c, &provider)
    })
    .await
    .unwrap();
}

async fn seed_link(env: &Env, last_login_at: Option<i64>) {
    let link = OidcLink {
        provider_id: "test".into(),
        issuer: "https://idp.example".into(),
        subject: "admin-sub".into(),
        user_hash: hash_email(ADMIN),
        login: ADMIN.into(),
        email: Some(ADMIN.into()),
        refresh_sealed: Some(crate::auth::oidc::seal_refresh("refresh-1").unwrap()),
        last_login_at,
    };
    crate::db::server::with_server_db(&env.services.server_db, move |c| {
        crate::db::server::save_oidc_link(c, &link, 100)
    })
    .await
    .unwrap();
}

fn provider_payload(enabled: bool, issuer: &str) -> serde_json::Value {
    json!({
        "id": "test",
        "displayName": "Test IdP",
        "issuer": issuer,
        "clientId": "client",
        "clientSecret": "",
        "redirectUri": "http://localhost:3100/api/auth/oidc/test/callback",
        "scopes": "openid email profile offline_access",
        "enabled": enabled,
        "trustedAdminTwoStep": false,
    })
}

#[tokio::test]
async fn sso_only_requires_linked_admin_login_blocks_local_login_and_protects_lockout() {
    let env = Env::with(|c| {
        c.rave_admin_require_2fa = false;
        c.sso_introspect_bind = Some("127.0.0.1:0".into());
        c.sso_introspect_secret_file = Some(format!("{}/sso-introspect.key", c.data_dir));
        crate::auth::oidc::init(c).unwrap();
    })
    .await;
    seed_provider(&env).await;
    seed_link(&env, None).await;
    let admin = oidc_auth(&env);

    let (status, body) = env.send("GET", "/api/admin/sso/policy", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["currentAdminQualified"], false);
    assert_eq!(body["canEnable"], false);
    assert_eq!(body["currentSessionOidc"], true);

    // A password session cannot enable SSO-only, even with a linked account.
    let password_admin = env.session(ADMIN);
    let local_user = env.plain_session(USER);
    let (status, body) = env
        .send("PUT", "/api/admin/sso/policy", Some(&password_admin), Some(json!({ "ssoOnly": true })))
        .await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("SSO_PRECONDITION")), "{body}");

    // Linking alone does not qualify; a successful SSO sign-in does.
    let (status, body) = env
        .send("PUT", "/api/admin/sso/policy", Some(&admin), Some(json!({ "ssoOnly": true })))
        .await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("SSO_PRECONDITION")), "{body}");

    let now = chrono::Utc::now().timestamp();
    crate::db::server::with_server_db(&env.services.server_db, move |c| {
        crate::db::server::record_oidc_link_login(c, "test", "https://idp.example", "admin-sub", None, now)
    })
    .await
    .unwrap();
    let (status, body) = env.send("GET", "/api/admin/sso/policy", Some(&admin), None).await;
    assert_eq!((status, body["currentAdminQualified"].as_bool()), (StatusCode::OK, Some(true)), "{body}");
    assert_eq!(body["canEnable"], true);
    assert_eq!(body["enabledProviders"], 1);
    assert_eq!(body["directoryConfigured"], true);
    assert_eq!(body["publicUrlConfigured"], true);

    let (status, body) = env
        .send("PUT", "/api/admin/sso/policy", Some(&admin), Some(json!({ "ssoOnly": true })))
        .await;
    assert_eq!((status, body["active"].as_bool()), (StatusCode::OK, Some(true)), "{body}");
    assert_eq!(body["ssoOnly"], true);

    // Existing local sessions are signed out; the SSO admin session stays.
    assert!(env.services.store.get_session_for_account(&password_admin.1).is_none());
    assert!(env.services.store.get_session_for_account(&local_user.1).is_none());
    assert!(env.services.store.get_session_for_account(&admin.1).is_some());

    // Local login methods are refused, while the public config reports SSO-only.
    let (status, body) = env.login(USER, PASSWORD, json!({})).await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::FORBIDDEN, Some("SSO_REQUIRED")), "{body}");
    let (status, body) = env
        .send("POST", "/api/auth/mfa/passkey/login/begin", None, Some(json!({ "email": USER })))
        .await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::FORBIDDEN, Some("SSO_REQUIRED")), "{body}");
    let (status, body) = env
        .send("POST", "/api/auth/mfa/passkey/login/complete", None, Some(json!({ "nonce": "n", "credential": {} })))
        .await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::FORBIDDEN, Some("SSO_REQUIRED")), "{body}");
    let (status, body) = env.send("GET", "/api/auth/providers", None, None).await;
    assert_eq!((status, body["ssoOnly"].as_bool()), (StatusCode::OK, Some(true)), "{body}");
    assert_eq!(body["ssoOnlyOverride"], false);
    assert_eq!(body["providers"][0]["id"], "test");

    // Disabling, changing the issuer of or deleting the only provider that
    // signs an administrator in is refused.
    let (status, body) = env
        .send(
            "PUT",
            "/api/admin/sso/providers/test",
            Some(&admin),
            Some(provider_payload(false, "https://idp.example")),
        )
        .await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("SSO_ADMIN_LOCKOUT")), "{body}");
    let (status, body) = env
        .send(
            "PUT",
            "/api/admin/sso/providers/test",
            Some(&admin),
            Some(provider_payload(true, "https://idp2.example")),
        )
        .await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("SSO_ADMIN_LOCKOUT")), "{body}");
    let (status, body) = env.send("DELETE", "/api/admin/sso/providers/test", Some(&admin), None).await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("SSO_ADMIN_LOCKOUT")), "{body}");

    // Unlinking the last administrator's SSO account is refused too.
    let (status, body) = env
        .send("POST", "/api/auth/oidc/test/unlink", Some(&admin), Some(json!({})))
        .await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("SSO_ADMIN_LOCKOUT")), "{body}");

    // Turning it off allows local sign-in again.
    let (status, body) = env
        .send("PUT", "/api/admin/sso/policy", Some(&admin), Some(json!({ "ssoOnly": false })))
        .await;
    assert_eq!((status, body["active"].as_bool()), (StatusCode::OK, Some(false)), "{body}");
    let (status, body) = env.login(USER, PASSWORD, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, body) = env.send("GET", "/api/admin/log?limit=20", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let actions: Vec<&str> = body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["action"].as_str())
        .collect();
    assert!(actions.contains(&"enable_sso_only"), "{actions:?}");
    assert!(actions.contains(&"disable_sso_only"), "{actions:?}");
}

#[tokio::test]
async fn sso_only_requires_every_administrator_to_have_an_sso_link() {
    let env = Env::with(|c| {
        c.rave_admin_require_2fa = false;
        c.rave_admins = format!("{ADMIN},frida@example.com");
        c.sso_introspect_bind = Some("127.0.0.1:0".into());
        c.sso_introspect_secret_file = Some(format!("{}/sso-introspect.key", c.data_dir));
        crate::auth::oidc::init(c).unwrap();
    })
    .await;
    seed_provider(&env).await;
    seed_link(&env, None).await;
    let now = chrono::Utc::now().timestamp();
    crate::db::server::with_server_db(&env.services.server_db, move |c| {
        crate::db::server::record_oidc_link_login(c, "test", "https://idp.example", "admin-sub", None, now)
    })
    .await
    .unwrap();
    let admin = oidc_auth(&env);

    let (status, body) = env.send("GET", "/api/admin/sso/policy", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["canEnable"], false);
    assert_eq!(body["unlinkedAdmins"], json!(["frida@example.com"]));

    let (status, body) = env
        .send("PUT", "/api/admin/sso/policy", Some(&admin), Some(json!({ "ssoOnly": true })))
        .await;
    assert_eq!((status, body["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("SSO_PRECONDITION")), "{body}");

    let frida_link = OidcLink {
        provider_id: "test".into(),
        issuer: "https://idp.example".into(),
        subject: "frida-sub".into(),
        user_hash: hash_email("frida@example.com"),
        login: "frida@example.com".into(),
        email: Some("frida@example.com".into()),
        refresh_sealed: None,
        last_login_at: None,
    };
    crate::db::server::with_server_db(&env.services.server_db, move |c| {
        crate::db::server::save_oidc_link(c, &frida_link, 100)
    })
    .await
    .unwrap();
    let (status, body) = env
        .send("PUT", "/api/admin/sso/policy", Some(&admin), Some(json!({ "ssoOnly": true })))
        .await;
    assert_eq!((status, body["active"].as_bool()), (StatusCode::OK, Some(true)), "{body}");
}

#[tokio::test]
async fn disable_sso_only_override_allows_local_login_without_changing_the_setting() {
    let env = Env::with(|c| {
        c.disable_sso_only = true;
        crate::auth::oidc::init(c).unwrap();
    })
    .await;
    crate::db::server::with_server_db(&env.services.server_db, |c| {
        crate::db::server::set_sso_only(c, true, ADMIN, 1)
    })
    .await
    .unwrap();
    let (status, body) = env.send("GET", "/api/auth/providers", None, None).await;
    assert_eq!(
        (status, body["ssoOnly"].as_bool(), body["ssoOnlyOverride"].as_bool()),
        (StatusCode::OK, Some(false), Some(true)),
        "{body}"
    );
    let (status, body) = env.login(USER, PASSWORD, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // The stored setting stays on; removing the environment variable restores it.
    let stored = crate::db::server::with_server_db(&env.services.server_db, crate::db::server::sso_only).await.unwrap();
    assert!(stored);
}
