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
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, ..Setup::default() }).await;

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
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, ..Setup::default() }).await;
    let (err, text) = tool(&e, "list_folders", json!({})).await;
    assert!(!err, "{text}");
    assert_eq!(inbox(&data_of(&text))["total"], 4);
}

#[tokio::test]
async fn reads_right_after_a_check_do_not_ask_again() {
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, ..Setup::default() }).await;
    let (_, text) = tool(&e, "search_mail", json!({ "query": "invoice" })).await;
    assert_eq!(uids(&data_of(&text)), [4]);

    // Another message arrives at once; the next reads within the debounce
    // window read the cache as it is instead of asking the server again.
    e.mock.put_dated("INBOX", 5, &[], chrono::NaiveDate::from_ymd_opt(2026, 11, 3).unwrap(), None);
    e.mock.add_server_message("INBOX", header(5, "Second reminder"));
    let (_, text) = tool(&e, "search_mail", json!({ "query": "reminder" })).await;
    assert!(uids(&data_of(&text)).is_empty(), "debounced: {text}");
    let (_, text) = tool(&e, "list_folders", json!({})).await;
    assert_eq!(inbox(&data_of(&text))["total"], 4);
}

#[tokio::test]
async fn without_a_kept_login_the_cache_is_read_as_it_is() {
    let e = env(Setup { mock: server_with_new_mail(), sync_with_mock: true, login_kept: false, ..Setup::default() }).await;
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
    let e = env(Setup { mock, sync_with_mock: true, ..Setup::default() }).await;
    for _ in 0..10 {
        assert!(!tool(&e, "list_folders", json!({})).await.0);
        assert!(!tool(&e, "search_mail", json!({ "query": "budget" })).await.0);
    }
    assert_eq!(e.mock.logins.lock().unwrap().len(), 1, "one check in the window");
    assert!(!e.t.services.sync_worker_manager.is_running(&e.user_hash), "the cache was current: no sync");
}
