use super::*;
use crate::auth::user_data::{hash_email, provision_user_data};

fn config(data: &str) -> AppConfig {
    figment::Figment::new().merge(("data_dir", data)).extract().unwrap()
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

/// A user with every kind of factor and passkey-only on; the connection
/// stays open, as the running server's does.
fn enrolled(data: &str, login: &str) -> Connection {
    enrolled_in(data, &hash_email(login))
}

fn enrolled_in(data: &str, hash: &str) -> Connection {
    provision_user_data(data, hash).unwrap();
    let c = Connection::open(Path::new(data).join(hash).join("db.sqlite")).unwrap();
    mfa::upsert_totp_secret(&c, &[1; 16], &[2; 12]).unwrap();
    mfa::insert_second_factor_key(&c, "key", "{}", "Key").unwrap();
    c.execute(
        "INSERT INTO mfa_passkeys (credential_id, passkey_json, prf_salt, encrypted_imap, imap_nonce) VALUES ('pk', '{}', x'01', x'02', x'03')",
        [],
    )
    .unwrap();
    mfa::set_passkey_only(&c, true).unwrap();
    c
}

/// (authenticator app, second-factor passkeys, passwordless ones, passkey-only)
fn factors(c: &Connection) -> (bool, usize, bool, bool) {
    (
        mfa::is_totp_enrolled(c).unwrap(),
        mfa::count_second_factor_keys(c).unwrap(),
        mfa::has_passkeys(c).unwrap(),
        mfa::get_mfa_settings(c).unwrap().passkey_only,
    )
}

#[tokio::test]
async fn removes_what_was_asked_from_that_user_only_and_logs_it() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let db = ServerDb::open(data).unwrap();
    let (alice, bob) = (enrolled(data, "alice@example.com"), enrolled(data, "bob@example.com"));
    let config = config(data);

    assert_eq!(cli(&config, Remove::Passkeys, &args(&["alice@example.com"])).await, 0);
    assert_eq!(factors(&alice), (true, 0, false, false), "the authenticator app stays");
    assert_eq!(cli(&config, Remove::AllFactors, &args(&["alice@example.com"])).await, 0);
    assert_eq!(factors(&alice), (false, 0, false, false));
    assert_eq!(cli(&config, Remove::AllFactors, &args(&["alice@example.com"])).await, 0, "nothing left to remove");
    assert_eq!(factors(&bob), (true, 1, true, true));

    let log = server::with_server_db(&db, |c| server::list_admin_log(c, 10)).await.unwrap();
    assert_eq!(log.len(), 3);
    let first = &log[2];
    assert_eq!((first.admin.as_str(), first.action.as_str(), first.target.as_deref()), ("(command line)", "reset_two_step", Some("alice@example.com")));
    assert_eq!(first.detail.as_deref(), Some("remove-passkeys totp=false second_factor_passkeys=1 passkeys=1 signed_out=false"));
}

/// `Alice@` and `alice@` signed in with older versions have a directory each.
/// Left alone, the other one's factor would make sign-in refuse the login.
#[tokio::test]
async fn reaches_every_spelling_of_the_login() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let db = ServerDb::open(data).unwrap();
    let (upper, lower) = (enrolled(data, "Alice@example.com"), enrolled(data, "alice@example.com"));
    crate::users::record_login(&db, "Alice@example.com", &hash_email("Alice@example.com")).await;

    assert_eq!(cli(&config(data), Remove::AllFactors, &args(&["alice@example.com"])).await, 0);
    assert_eq!(factors(&upper), (false, 0, false, false));
    assert_eq!(factors(&lower), (false, 0, false, false));
}

/// The same address on another mail server is somebody else (V011): neither
/// their directory from before the binding, named by the login alone, nor
/// the bound one is touched.
#[tokio::test]
async fn leaves_the_same_login_on_another_mail_server_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let db = ServerDb::open(data).unwrap();
    let srv = crate::users::login_case::CustomServer::new("imap.example.org", 993, true);
    let bound = crate::users::login_case::custom_host_hash("alice@example.com", &srv);
    let old = enrolled(data, "alice@example.com");
    let new = enrolled_in(data, &bound);
    for hash in [hash_email("alice@example.com"), bound] {
        server::with_server_db(&db, move |c| server::bind_custom_host(c, &hash, "alice@example.com", "imap.example.org", 993, true, 1))
            .await
            .unwrap();
    }
    assert_eq!(cli(&config(data), Remove::AllFactors, &args(&["alice@example.com"])).await, 1, "not a user of the configured server");
    assert_eq!(factors(&old), (true, 1, true, true));

    // With one on the configured server as well, only that one.
    let here = enrolled(data, "Alice@example.com");
    crate::users::record_login(&db, "Alice@example.com", &hash_email("Alice@example.com")).await;
    assert_eq!(cli(&config(data), Remove::AllFactors, &args(&["alice@example.com"])).await, 0);
    assert_eq!(factors(&here), (false, 0, false, false));
    assert_eq!((factors(&old), factors(&new)), ((true, 1, true, true), (true, 1, true, true)));
}

#[tokio::test]
async fn refuses_a_deleted_user_until_restored() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let db = ServerDb::open(data).unwrap();
    let alice = enrolled(data, "alice@example.com");
    let hash = hash_email("alice@example.com");
    server::with_server_db(&db, move |c| server::mark_deletion(c, "alice@example.com", &hash, 1)).await.unwrap();
    assert_eq!(cli(&config(data), Remove::AllFactors, &args(&["Alice@example.com"])).await, 1);
    assert_eq!(factors(&alice), (true, 1, true, true));
    assert!(server::with_server_db(&db, |c| server::list_admin_log(c, 10)).await.unwrap().is_empty());

    server::with_server_db(&db, |c| server::clear_deletion(c, "alice@example.com")).await.unwrap();
    assert_eq!(cli(&config(data), Remove::AllFactors, &args(&["alice@example.com"])).await, 0);
    assert_eq!(factors(&alice), (false, 0, false, false));
}

#[tokio::test]
async fn waits_for_a_write_of_the_running_server() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    ServerDb::open(data).unwrap();
    let alice = enrolled(data, "alice@example.com");
    alice.execute_batch("BEGIN IMMEDIATE; INSERT INTO tags (name, color) VALUES ('Work', '#f00');").unwrap();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        alice.execute_batch("COMMIT").unwrap();
        alice
    });
    assert_eq!(cli(&config(data), Remove::Passkeys, &args(&["alice@example.com"])).await, 0);
    let alice = writer.join().unwrap();
    assert_eq!(factors(&alice), (true, 0, false, false));
    let tags: i64 = alice.query_row("SELECT COUNT(*) FROM tags WHERE name = 'Work'", [], |r| r.get(0)).unwrap();
    assert_eq!(tags, 1, "the server's own write is kept");
}

#[tokio::test]
async fn refuses_wrong_usage_unknown_logins_and_a_wrong_data_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().to_str().unwrap();
    let config = config(data);
    assert_eq!(cli(&config, Remove::Passkeys, &args(&["alice@example.com"])).await, 1);
    assert_eq!(std::fs::read_dir(data).unwrap().count(), 0, "no database is made in a wrong DATA_DIR");

    ServerDb::open(data).unwrap();
    assert_eq!(cli(&config, Remove::Passkeys, &args(&["nobody@example.com"])).await, 1);
    assert!(!Path::new(data).join(hash_email("nobody@example.com")).exists());
    for bad in [&[][..], &[""], &["--help"], &["alice example"], &["../alice"], &["alice@example.com", "bob@example.com"]] {
        assert_eq!(cli(&config, Remove::Passkeys, &args(bad)).await, 2, "{bad:?}");
    }
}

#[test]
fn the_commands_are_named_as_documented() {
    for what in [Remove::Passkeys, Remove::AllFactors] {
        assert_eq!(Remove::from_command(what.command()), Some(what));
    }
    assert_eq!(Remove::from_command("remove"), None);
}
