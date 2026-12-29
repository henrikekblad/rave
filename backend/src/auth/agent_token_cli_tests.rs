use super::*;
use crate::auth::user_data::provision_user_data;

fn config(data_dir: &str, admins: &str) -> AppConfig {
    figment::Figment::new()
        .merge(("data_dir", data_dir))
        .merge(("imap_host", "imap.example.com"))
        .merge(("login_case", "lower"))
        .merge(("rave_admins", admins))
        .extract()
        .unwrap()
}

fn args(login: Option<&str>, scopes: &[&str]) -> CreateArgs {
    CreateArgs {
        login: login.map(str::to_string),
        name: "Home Assistant".into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        replace: None,
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|a| a.to_string()).collect()
}

#[test]
fn create_arguments_are_read_in_any_order_and_unknown_ones_refused() {
    let a = parse_create(&s(&["--scopes", "mail.read, calendar.read", "--name", "HA", "--login", "alice@example.com"])).unwrap();
    assert_eq!(a.scopes, ["mail.read", "calendar.read"]);
    assert_eq!((a.name.as_str(), a.login.as_deref(), a.replace), ("HA", Some("alice@example.com"), None));
    assert_eq!(parse_create(&s(&["--name"])), None, "a flag without its value");
    assert_eq!(parse_create(&s(&["--other", "x"])), None);
    assert_eq!(parse_create(&s(&["--login", ""])), None, "an empty login is no login");
}

/// The token works as one made in Settings: Rave's bearer check finds it with
/// its scopes, it is the user's, and it is in their Activity log.
#[tokio::test]
async fn a_token_is_made_for_a_user_who_signed_in_and_found_by_its_secret() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let config = config(data, "");
    let db = ServerDb::open(data).unwrap();
    let hash = config.user_hash("alice@example.com");
    provision_user_data(data, &hash).unwrap();

    let made = create(&config, &db, args(Some("Alice@Example.com"), &["calendar.read", "mail.read"])).await.unwrap();
    assert_eq!(made.login, "alice@example.com");
    assert_eq!(made.scope, "mail.read calendar.read", "canonical order");
    let (id, secret) = app_tokens::parse(&made.token).unwrap();
    assert_eq!(id, made.id);
    let id = id.to_string();
    let stored = with_server_db(&db, move |c| store::find(c, &id)).await.unwrap().unwrap();
    assert_eq!((stored.user_hash.as_str(), stored.name.as_str(), stored.expires_at), (hash.as_str(), "Home Assistant", None));
    assert!(app_tokens::same_hash(&stored.secret_sha256, &app_tokens::hash_secret(secret)));
    assert_eq!(usable(&db, &made.id).await, Ok(true));

    let c = rusqlite::Connection::open(std::path::Path::new(data).join(&hash).join("db.sqlite")).unwrap();
    let summary: String = c.query_row("SELECT summary FROM activity_log WHERE kind = 'new_access'", [], |r| r.get(0)).unwrap();
    assert!(summary.contains("Home Assistant"), "{summary}");
}

#[tokio::test]
async fn without_a_login_the_administrator_gets_it_and_without_one_it_is_not_yet() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let db = ServerDb::open(data).unwrap();
    let none = config(data, "");
    assert_eq!(create(&none, &db, args(None, &["mail.read"])).await.unwrap_err().0, 3, "no administrator yet");

    // The one the first-run page made...
    std::fs::write(tmp.path().join(crate::routes::setup::MARKER), br#"{"login":"bob@example.com","at":1}"#).unwrap();
    assert_eq!(create(&none, &db, args(None, &["mail.read"])).await.unwrap_err().0, 3, "bob has not signed in yet");
    provision_user_data(data, &none.user_hash("bob@example.com")).unwrap();
    assert_eq!(create(&none, &db, args(None, &["mail.read"])).await.unwrap().login, "bob@example.com");

    // ...unless RAVE_ADMINS names someone: its first.
    let named = config(data, " Alice@example.com ,bob@example.com");
    provision_user_data(data, &named.user_hash("alice@example.com")).unwrap();
    assert_eq!(create(&named, &db, args(None, &["mail.read"])).await.unwrap().login, "alice@example.com");
}

#[tokio::test]
async fn bad_scopes_names_and_mcp_off_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let db = ServerDb::open(data).unwrap();
    let mut config = config(data, "alice@example.com");
    provision_user_data(data, &config.user_hash("alice@example.com")).unwrap();
    for scopes in [&[][..], &["unread:read"][..], &["mail.everything"][..]] {
        assert_eq!(create(&config, &db, args(None, scopes)).await.unwrap_err().0, 1, "{scopes:?}");
    }
    let mut long = args(None, &["mail.read"]);
    long.name = "x".repeat(65);
    assert_eq!(create(&config, &db, long).await.unwrap_err().0, 1);
    config.mcp_enabled = false;
    assert_eq!(create(&config, &db, args(None, &["mail.read"])).await.unwrap_err().0, 1);
}

/// A new token for new options takes the old one's place; one revoked in
/// Settings is gone, and revoking it again is no error.
#[tokio::test]
async fn replace_revokes_the_old_token_and_usable_tells_gone_from_expired() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let db = ServerDb::open(data).unwrap();
    let config = config(data, "alice@example.com");
    provision_user_data(data, &config.user_hash("alice@example.com")).unwrap();
    let old = create(&config, &db, args(None, &["mail.read"])).await.unwrap();
    let mut again = args(None, &["mail.read", "tasks.read"]);
    again.replace = Some(old.id.clone());
    let new = create(&config, &db, again).await.unwrap();
    assert_eq!(usable(&db, &old.id).await.unwrap_err().0, 1, "replaced: gone");
    assert_eq!(usable(&db, &new.id).await, Ok(true));

    // Unused for more than 90 days: there, but expired.
    let id = new.id.clone();
    with_server_db(&db, move |c| c.execute("UPDATE app_tokens SET created_at = 1 WHERE id = ?1", [&id]).map(|_| ()).map_err(crate::db::DbError::from))
        .await
        .unwrap();
    assert_eq!(usable(&db, &new.id).await, Ok(false));

    revoke(&db, &new.id).await.unwrap();
    assert_eq!(usable(&db, &new.id).await.unwrap_err().0, 1);
    revoke(&db, &new.id).await.unwrap();
}
