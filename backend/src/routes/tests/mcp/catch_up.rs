//! Mail that reached the mailbox while no Rave window was open (#172): the
//! agents' read tools sync the cache first when the server has news, and
//! do not ask the server again on every call.

use super::*;
use crate::imap::client::{EmailAddress, ImapMessageHeader};

fn header(uid: u32, subject: &str) -> ImapMessageHeader {
    ImapMessageHeader {
        uid,
        subject: Some(subject.to_string()),
        from: vec![EmailAddress { name: Some("Example Ltd".into()), address: "billing@example.net".into() }],
        to: vec![EmailAddress { name: None, address: LOGIN.into() }],
        date: Some("2026-11-03T08:00:00Z".to_string()),
        date_epoch: 1_793_100_000 + i64::from(uid),
        flags: vec![],
        has_attachments: false,
        size: 2048,
        message_id: Some(format!("<invoice-{uid}@example.net>")),
        in_reply_to: None,
        references: None,
        cc: vec![],
        reaction: None,
        fetched_from: Some("Work account".into()),
        delivered_to: vec![],
        arrived: None,
        signals: None,
    }
}

/// The server's mailbox: the three cached INBOX messages and a fourth that
/// a connected account's fetch delivered after the last sync; the other
/// cached folders are empty there.
fn server_with_new_mail() -> MockImapClient {
    let mock = MockImapClient::new()
        .with_mailbox(&[("INBOX", 3), ("Drafts", 0), ("Archive", 0), ("Work", 0)])
        .with_headers(vec![header(4, "Quarterly invoice")]);
    mock.put_dated("INBOX", 4, &[], chrono::NaiveDate::from_ymd_opt(2026, 11, 3).unwrap(), None);
    mock
}

fn inbox(d: &Value) -> Value {
    d["folders"].as_array().unwrap().iter().find(|f| f["name"] == "INBOX").unwrap().clone()
}

fn uids(d: &Value) -> Vec<u64> {
    d["results"].as_array().unwrap().iter().map(|r| r["uid"].as_u64().unwrap()).collect()
}

#[tokio::test]
async fn mail_delivered_without_a_window_is_searched_and_counted() {
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, login: "catch-up-1@example.com", ..Setup::default() }).await;

    // No window, no background watch, no worker: the cache still has three.
    assert!(!e.t.services.sync_worker_manager.is_running(&e.user_hash));
    let (err, text) = tool(&e, "search_mail", json!({ "query": "invoice" })).await;
    assert!(!err, "{text}");
    let d = data_of(&text);
    assert_eq!(uids(&d), [4], "found after the sync it waited for: {d}");
    assert_eq!(d["results"][0]["subject"], "Quarterly invoice");
    assert_eq!(d["results"][0]["unread"], true);

    let (err, text) = tool(&e, "list_folders", json!({})).await;
    assert!(!err, "{text}");
    let d = data_of(&text);
    assert_eq!(inbox(&d)["total"], 4, "{d}");
    // The three before are read on the server; the new one is not.
    assert_eq!(inbox(&d)["unread"], 1, "{d}");

    let (err, text) = tool(&e, "search_mail", json!({ "query": "in:inbox" })).await;
    assert!(!err, "{text}");
    assert!(uids(&data_of(&text)).contains(&4));
}

#[tokio::test]
async fn folder_counts_catch_up_before_any_search() {
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, login: "catch-up-2@example.com", ..Setup::default() }).await;
    let (err, text) = tool(&e, "list_folders", json!({})).await;
    assert!(!err, "{text}");
    assert_eq!(inbox(&data_of(&text))["total"], 4);
}

#[tokio::test]
async fn reads_right_after_a_check_do_not_ask_again() {
    // Nothing new at first: the check finds the cache current, so no cycle
    // runs and only the per-folder debounce holds the next reads back.
    let mock = MockImapClient::new().with_mailbox(&[("INBOX", 3), ("Drafts", 0), ("Archive", 0), ("Work", 0)]);
    let e = env(Setup { mock, sync_with_mock: true, login: "catch-up-3@example.com", ..Setup::default() }).await;
    let mgr = &e.t.services.sync_worker_manager;
    mgr.clock().stop();
    let (_, text) = tool(&e, "search_mail", json!({ "query": "in:inbox invoice" })).await;
    assert!(uids(&data_of(&text)).is_empty());
    assert_eq!(*e.mock.statuses.lock().unwrap(), ["INBOX"]);
    assert!(!mgr.is_running(&e.user_hash), "current: no cycle");

    // A message arrives at once; the reads within the debounce window take
    // the cache as it is instead of asking the server again.
    e.mock.put_dated("INBOX", 4, &[], chrono::NaiveDate::from_ymd_opt(2026, 11, 3).unwrap(), None);
    e.mock.add_server_message("INBOX", header(4, "Quarterly invoice"));
    let (_, text) = tool(&e, "search_mail", json!({ "query": "in:inbox invoice" })).await;
    assert!(uids(&data_of(&text)).is_empty(), "debounced: {text}");
    let (_, text) = tool(&e, "list_folders", json!({})).await;
    assert_eq!(inbox(&data_of(&text))["total"], 3);
    assert_eq!(*e.mock.statuses.lock().unwrap(), ["INBOX"], "INBOX not asked about again");
    // Another folder is not held back by the INBOX's check.
    tool(&e, "get_message", json!({ "folder": "Work", "uid": 1 })).await;
    assert_eq!(*e.mock.statuses.lock().unwrap(), ["INBOX", "Work"]);

    // Once the window has passed, the next read asks and finds it.
    mgr.clock().advance(CHECK_EVERY);
    let (_, text) = tool(&e, "search_mail", json!({ "query": "in:inbox invoice" })).await;
    assert_eq!(uids(&data_of(&text)), [4], "{text}");
}

#[tokio::test]
async fn without_a_kept_login_the_cache_is_read_as_it_is() {
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, login: "catch-up-4@example.com", login_kept: false, ..Setup::default() }).await;
    let (err, text) = tool(&e, "list_folders", json!({})).await;
    assert!(!err, "{text}");
    assert_eq!(inbox(&data_of(&text))["total"], 3);
    let (err, text) = tool(&e, "search_mail", json!({ "query": "invoice" })).await;
    assert!(!err, "{text}");
    assert!(uids(&data_of(&text)).is_empty());
    assert!(e.mock.logins.lock().unwrap().is_empty(), "the server was not asked");
    assert!(!e.t.services.sync_worker_manager.is_running(&e.user_hash));
}

#[tokio::test]
async fn a_burst_of_reads_asks_the_server_once() {
    // Nothing new on the server: each check is one STATUS of the INBOX.
    let mock = MockImapClient::new().with_mailbox(&[("INBOX", 3), ("Drafts", 0), ("Archive", 0), ("Work", 0)]);
    let e = env(Setup { mock, sync_with_mock: true, login: "catch-up-5@example.com", ..Setup::default() }).await;
    // However long the calls take, they fall in one debounce window.
    e.t.services.sync_worker_manager.clock().stop();
    for _ in 0..10 {
        assert!(!tool(&e, "list_folders", json!({})).await.0);
        assert!(!tool(&e, "search_mail", json!({ "query": "budget" })).await.0);
    }
    assert_eq!(e.mock.logins.lock().unwrap().len(), 1, "one check in the window");
    assert!(!e.t.services.sync_worker_manager.is_running(&e.user_hash), "the cache was current: no sync");
}

// ── What the last cycle saw (review of #172) ─────────────────────────

use crate::realtime::catch_up::{CHECK_EVERY, CatchUp, FORCE_EVERY};

fn kept_login() -> crate::imap::client::ImapCredentials {
    crate::imap::client::ImapCredentials { host: "imap.example.com".into(), port: 993, tls: true, email: LOGIN.into(), password: PASSWORD.into() }
}

/// `catch_up` of these folders with the kept login, as a read tool does.
async fn check(e: &Env, folders: &[&str]) -> CatchUp {
    let folders: Vec<String> = folders.iter().map(|f| f.to_string()).collect();
    e.t.services.sync_worker_manager.catch_up(&e.user_hash, Some(kept_login()), &folders).await
}

/// Past every window: the per-folder check, the last cycle, the forced cycle.
fn later(e: &Env) {
    e.t.services.sync_worker_manager.clock().advance(FORCE_EVERY + CHECK_EVERY);
}

fn cached_uids(e: &Env, folder: &str) -> Vec<u32> {
    let conn = e.db();
    let mut stmt = conn.prepare("SELECT uid FROM messages WHERE folder = ?1 ORDER BY uid").unwrap();
    stmt.query_map([folder], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

#[tokio::test]
async fn a_deleted_newest_message_does_not_keep_the_cache_behind() {
    // Another mail program deleted the newest INBOX message: the server has
    // UIDs 1 and 2, and UIDNEXT stays at 4 (no CONDSTORE).
    let mock = MockImapClient::new().with_mailbox(&[("INBOX", 2), ("Drafts", 0), ("Archive", 0), ("Work", 0)]);
    mock.set_uid_next("INBOX", 4);
    let e = env(Setup { mock, sync_with_mock: true, login: "catch-up-6@example.com", ..Setup::default() }).await;
    let mgr = &e.t.services.sync_worker_manager;
    mgr.clock().stop();
    assert!(matches!(tokio::time::timeout(std::time::Duration::from_secs(30), mgr.sync_now(&e.user_hash, kept_login())).await, Ok(true)));
    assert_eq!(cached_uids(&e, "INBOX"), [1, 2], "the cycle took the deletion in");

    // UIDNEXT is past the newest cached message for good, yet nothing is
    // new since the cycle: no cycle is forced on every read.
    for _ in 0..3 {
        later(&e);
        assert_eq!(check(&e, &["INBOX"]).await, CatchUp::Current);
    }
}

#[tokio::test]
async fn an_emptied_folder_does_not_keep_the_cache_behind() {
    let mock = MockImapClient::new().with_mailbox(&[("INBOX", 0), ("Drafts", 0), ("Archive", 0), ("Work", 0)]);
    mock.set_uid_next("INBOX", 4);
    let e = env(Setup { mock, sync_with_mock: true, login: "catch-up-7@example.com", ..Setup::default() }).await;
    let mgr = &e.t.services.sync_worker_manager;
    mgr.clock().stop();
    // Before any cycle the cache is compared: three cached, UIDNEXT 4 — no news.
    assert_eq!(check(&e, &["INBOX"]).await, CatchUp::Current);
    assert!(matches!(tokio::time::timeout(std::time::Duration::from_secs(30), mgr.sync_now(&e.user_hash, kept_login())).await, Ok(true)));
    assert!(cached_uids(&e, "INBOX").is_empty());
    for _ in 0..3 {
        later(&e);
        assert_eq!(check(&e, &["INBOX"]).await, CatchUp::Current);
    }
    // New mail is still news.
    e.mock.put_dated("INBOX", 4, &[], chrono::NaiveDate::from_ymd_opt(2026, 11, 3).unwrap(), None);
    e.mock.add_server_message("INBOX", header(4, "Quarterly invoice"));
    later(&e);
    assert_eq!(check(&e, &["INBOX"]).await, CatchUp::Synced);
    // (A folder with nothing cached is loaded by the gap fill, after the
    // point the read waits for.)
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while cached_uids(&e, "INBOX") != [4] {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the new mail cached");
}

#[tokio::test]
async fn reads_force_a_cycle_at_most_every_twenty_seconds() {
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, login: "catch-up-8@example.com", ..Setup::default() }).await;
    e.t.services.sync_worker_manager.clock().stop();
    assert_eq!(check(&e, &["INBOX"]).await, CatchUp::Synced);

    // More mail soon after: past the per-folder check, but within the
    // forced-cycle gap. The worker is rung without hurry; the read does not wait.
    e.mock.put_dated("INBOX", 5, &[], chrono::NaiveDate::from_ymd_opt(2026, 11, 3).unwrap(), None);
    e.mock.add_server_message("INBOX", header(5, "Second reminder"));
    e.t.services.sync_worker_manager.clock().advance(CHECK_EVERY + std::time::Duration::from_secs(1));
    assert_eq!(check(&e, &["INBOX"]).await, CatchUp::Throttled);

    e.t.services.sync_worker_manager.clock().advance(FORCE_EVERY);
    assert_eq!(check(&e, &["INBOX"]).await, CatchUp::Synced);
    assert!(cached_uids(&e, "INBOX").contains(&5));
}

#[tokio::test]
async fn a_rejected_login_is_not_tried_again() {
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, login: "catch-up-9@example.com", ..Setup::default() }).await;
    let mgr = &e.t.services.sync_worker_manager;
    mgr.clock().stop();
    // The password was changed elsewhere: the server refuses the kept one.
    e.mock.fail_with(Some(crate::imap::error::ImapError::AuthenticationFailed));
    assert_eq!(check(&e, &["INBOX", "Work"]).await, CatchUp::LoginRejected);
    assert_eq!(e.mock.statuses.lock().unwrap().len(), 1, "no second folder tried with it");

    // Every later read, past every window, takes the cache without a login.
    for _ in 0..3 {
        later(&e);
        assert_eq!(check(&e, &["INBOX"]).await, CatchUp::LoginRejected);
        let (err, text) = tool(&e, "search_mail", json!({ "query": "invoice" })).await;
        assert!(!err, "{text}");
    }
    assert_eq!(e.mock.statuses.lock().unwrap().len(), 1, "never asked again");
    assert!(!mgr.is_running(&e.user_hash));

    // Another password (the user signed in with the new one) is tried.
    e.mock.fail_with(None);
    let new = crate::imap::client::ImapCredentials { password: "new-password".into(), ..kept_login() };
    later(&e);
    assert_eq!(mgr.catch_up(&e.user_hash, Some(new), &["INBOX".to_string()]).await, CatchUp::Synced);
    // So is the same one once a sign-in shows it works again.
    mgr.login_accepted(&e.user_hash);
    later(&e);
    assert_eq!(check(&e, &["INBOX"]).await, CatchUp::Current);
}

#[tokio::test]
async fn a_wait_for_a_stopped_worker_ends() {
    let mock = MockImapClient::new().with_mailbox(&[("INBOX", 3), ("Drafts", 0), ("Archive", 0), ("Work", 0)]);
    // The cycle hangs on its first STATUS, so it never reconciles.
    mock.hang_status(true);
    let e = env(Setup { mock, sync_with_mock: true, login: "catch-up-10@example.com", ..Setup::default() }).await;
    let mgr = e.t.services.sync_worker_manager.clone();
    let user = e.user_hash.clone();
    let waiting = tokio::spawn(async move { mgr.sync_now(&user, kept_login()).await });
    // The worker began its cycle (it asked for STATUS) before it is stopped.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while e.mock.statuses.lock().unwrap().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the cycle began");
    e.t.services.sync_worker_manager.stop(&e.user_hash);
    let synced = tokio::time::timeout(std::time::Duration::from_secs(10), waiting).await.expect("the wait ended").unwrap();
    assert!(!synced, "no cycle reconciled");
}

#[tokio::test]
async fn a_wait_for_a_shut_down_user_ends_at_once() {
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, login: "catch-up-11@example.com", ..Setup::default() }).await;
    let mgr = &e.t.services.sync_worker_manager;
    e.pool.gate().close(&e.user_hash);
    // No worker starts for the user: there is nothing to wait for.
    let synced = tokio::time::timeout(std::time::Duration::from_secs(10), mgr.sync_now(&e.user_hash, kept_login())).await.expect("the wait ended");
    assert!(!synced);
    assert!(!mgr.is_running(&e.user_hash));
}

fn quiet_server() -> MockImapClient {
    MockImapClient::new().with_mailbox(&[("INBOX", 3), ("Drafts", 0), ("Archive", 0), ("Work", 0)])
}

#[tokio::test]
async fn folders_an_agent_makes_up_are_not_remembered() {
    let e = env(Setup { mock: quiet_server(), sync_with_mock: true, login: "catch-up-12@example.com", ..Setup::default() }).await;
    let mgr = &e.t.services.sync_worker_manager;
    mgr.clock().stop();
    for i in 0..50 {
        tool(&e, "get_message", json!({ "folder": format!("Invented {i}"), "uid": 1 })).await;
    }
    let long = "x".repeat(5000);
    assert_eq!(check(&e, &[long.as_str()]).await, CatchUp::Recent);
    assert_eq!(mgr.checks_remembered(), 0);
    assert!(e.mock.statuses.lock().unwrap().is_empty(), "the server was not asked about them");

    // A folder in the cache is.
    assert_eq!(check(&e, &["Work", "Invented"]).await, CatchUp::Current);
    assert_eq!(mgr.checks_remembered(), 1);
    assert_eq!(*e.mock.statuses.lock().unwrap(), ["Work"]);
}

#[tokio::test]
async fn old_checks_are_forgotten() {
    let e = env(Setup { mock: quiet_server(), sync_with_mock: true, login: "catch-up-13@example.com", ..Setup::default() }).await;
    let mgr = &e.t.services.sync_worker_manager;
    mgr.clock().stop();
    assert_eq!(check(&e, &["INBOX", "Work"]).await, CatchUp::Current);
    assert_eq!(mgr.checks_remembered(), 2);
    // Once they are older than the debounce window, the next check prunes them.
    mgr.clock().advance(CHECK_EVERY);
    assert_eq!(check(&e, &["Archive"]).await, CatchUp::Current);
    assert_eq!(mgr.checks_remembered(), 1);
    // Stopping the user's worker forgets the rest.
    mgr.stop(&e.user_hash);
    assert_eq!(mgr.checks_remembered(), 0);
}
