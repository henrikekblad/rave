//! JMAP accounts (#259) against the in-memory JMAP server (`fake_jmap.rs`):
//! fetching new mail, the synthetic UIDs, spam, backfill and a server that
//! forgets its changes.

use std::sync::Arc;
use std::time::Duration;

use super::cycle::run_account;
use super::fake_jmap::{service, FakeJmap, SESSION_URL};
use super::*;
use crate::db::fetch_accounts::{self as fa, AccountFields};
use crate::imap::client::mock::MockImapClient;

const USER: &str = "ab12cd";

struct Env {
    _tmp: tempfile::TempDir,
    db: Arc<db::pool::DbPoolManager>,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let db = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    Env { _tmp: tmp, db }
}

fn local_creds() -> ImapCredentials {
    ImapCredentials { host: "mail.here".into(), port: 993, tls: true, email: "alice@here".into(), password: "pw".into() }
}

fn fields(fetch_spam: bool, backfill: Option<u32>) -> AccountFields {
    AccountFields {
        name: "Work".into(),
        host: "jmap.example.com".into(),
        port: 443,
        security: "tls".into(),
        username: "alice@example.com".into(),
        auth: "token".into(),
        fetch_spam,
        enabled: true,
        apply_filters: true,
        cleanup_days: None,
        backfill_days: backfill,
        local_login: "alice@here".into(),
        deliver_folder: None,
        mirror_deletes: None,
        flags_to_source: None,
        flags_from_source: None,
    }
}

async fn add_account(svc: &FetchService, f: AccountFields) -> fa::FetchAccount {
    let seal = svc.sealer(USER);
    let created = now() - 3600;
    let id = db::pool::with_user_db(&svc.db, USER, move |c| fa::insert_jmap_account_sealed(c, &f, SESSION_URL, |id| seal(id, b"secret"), created))
        .await
        .unwrap();
    svc.load(USER, id).await.unwrap()
}

fn setup(e: &Env, server: &FakeJmap) -> (FetchService, Arc<MockImapClient>) {
    let local = Arc::new(MockImapClient::new());
    let mut svc = service(Arc::clone(&e.db), server.clone(), None);
    svc.local_imap = local.clone();
    (svc, local)
}

async fn ledger(svc: &FetchService) -> Vec<(String, u32, String)> {
    db::pool::with_user_db(&svc.db, USER, |c| {
        let mut st = c.prepare("SELECT remote_folder, remote_uid, message_key FROM fetch_ledger ORDER BY id").unwrap();
        Ok::<_, crate::db::DbError>(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect())
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn the_login_is_a_jmap_one_with_the_token() {
    let e = env();
    let server = FakeJmap::new();
    let (svc, _) = setup(&e, &server);
    let account = add_account(&svc, fields(false, None)).await;
    assert_eq!((account.protocol.as_str(), account.jmap_url.as_deref()), ("jmap", Some(SESSION_URL)));
    let login = svc.login_for(USER, &account).await.unwrap();
    let jmap = login.jmap.as_ref().unwrap();
    assert!(jmap.bearer);
    assert_eq!((jmap.url.as_str(), login.password.as_str(), login.xoauth2), (SESSION_URL, "secret", false));
    // The folders as the fetch code sees them.
    let mut s = svc.connector.connect(&login).await.unwrap();
    let folders = s.list_folders().await.unwrap();
    let names: Vec<(&str, Vec<String>)> = folders.iter().map(|f| (f.name.as_str(), f.attributes.clone())).collect();
    assert_eq!(names, vec![("INBOX", vec![]), ("Junk Mail", vec!["\\Junk".to_string()]), ("Trash", vec!["\\Trash".to_string()])]);
    // A wrong token.
    let wrong = remote::RemoteLogin { password: "nope".into(), ..login };
    assert_eq!(svc.connector.connect(&wrong).await.err().unwrap().code, codes::AUTH_FAILED);
}

#[tokio::test]
async fn first_run_fetches_only_new_mail_then_new_mail_comes() {
    let e = env();
    let server = FakeJmap::new();
    for i in 0..7 {
        server.add("mb-inbox", Some(&format!("<old{i}@example.com>")), "Old", 3, &["$seen"]);
    }
    let (svc, local) = setup(&e, &server);
    svc.note_session(USER, local_creds());
    let account = add_account(&svc, fields(false, None)).await;

    let r = run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(r.fetched, 0, "mail already there is left alone");
    // The inbox was numbered by arrival, over pages of three.
    let map = db::pool::with_user_db(&svc.db, USER, move |c| db::jmap_uids::mailbox(c, account.id, "mb-inbox")).await.unwrap().unwrap();
    assert_eq!((map.count, map.next_uid), (7, 8));
    assert!(server.calls().iter().filter(|c| *c == "Email/query").count() >= 3, "paged");

    server.add("mb-inbox", Some("<new@example.com>"), "New", 0, &["$seen", "$flagged"]);
    server.add("mb-junk", Some("<spam@example.com>"), "Spam", 0, &[]);
    let r = run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(r.fetched, 1, "the inbox only: spam is not fetched");
    let appended = local.appended_dated.lock().unwrap().clone();
    assert_eq!(appended.len(), 1);
    let (folder, raw, flags, date) = &appended[0];
    assert_eq!(folder, "INBOX");
    let text = String::from_utf8_lossy(raw);
    assert!(text.starts_with("X-Rave-Fetched-From: Work\r\n"), "{text}");
    assert!(text.contains("Message-ID: <new@example.com>"));
    assert_eq!(flags, &vec!["\\Seen".to_string(), "\\Flagged".to_string()]);
    assert!(date.is_some(), "the arrival time kept");
    assert_eq!(ledger(&svc).await, vec![("INBOX".into(), 8, "<new@example.com>".into())]);
    assert!(server.calls().contains(&"Email/changes".to_string()), "the second run asked only for changes");

    // Nothing new: nothing fetched.
    assert_eq!(run_account(&svc, USER, &account).await.unwrap(), cycle::Report::default());
}

#[tokio::test]
async fn spam_backfill_and_a_server_that_forgot_its_changes() {
    let e = env();
    let server = FakeJmap::new();
    server.add("mb-inbox", Some("<week@example.com>"), "Last week", 8, &[]);
    server.add("mb-inbox", Some("<recent@example.com>"), "Yesterday", 1, &[]);
    let (svc, local) = setup(&e, &server);
    svc.note_session(USER, local_creds());
    let account = add_account(&svc, fields(true, Some(3))).await;

    let r = run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(r.fetched, 1, "the last three days");
    server.add("mb-junk", Some("<spam@example.com>"), "Spam", 0, &[]);
    let gone = server.add("mb-inbox", Some("<moved@example.com>"), "Moved away", 0, &[]);
    // The server can no longer say what changed: the inbox is compared again.
    server.forget_changes();
    server.move_to(&gone, "mb-trash");
    server.add("mb-inbox", Some("<after@example.com>"), "After", 0, &[]);
    let account = svc.load(USER, account.id).await.unwrap();
    let r = run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(r.fetched, 2, "the new inbox mail and the spam");
    let folders: Vec<String> = local.appended_dated.lock().unwrap().iter().map(|a| a.0.clone()).collect();
    assert_eq!(folders, vec!["INBOX", "INBOX", "Junk"]);
    let keys: Vec<String> = ledger(&svc).await.into_iter().map(|l| l.2).collect();
    assert_eq!(keys, vec!["<recent@example.com>", "<after@example.com>", "<spam@example.com>"]);
    let inbox = db::pool::with_user_db(&svc.db, USER, move |c| db::jmap_uids::all_ids(c, account.id, "mb-inbox")).await.unwrap();
    assert!(!inbox.contains(&gone), "moved away: no UID in the inbox any more");
}

#[tokio::test]
async fn messages_over_the_limit_stay_at_the_source() {
    let e = env();
    let server = FakeJmap::new();
    let (mut svc, local) = setup(&e, &server);
    svc.max_message_bytes = 50;
    svc.note_session(USER, local_creds());
    let account = add_account(&svc, fields(false, None)).await;
    run_account(&svc, USER, &account).await.unwrap();
    server.add("mb-inbox", Some("<big@example.com>"), "A long subject that makes this message larger than fifty bytes", 0, &[]);
    let r = run_account(&svc, USER, &account).await.unwrap();
    assert_eq!((r.fetched, r.too_large), (0, 1));
    assert!(local.appended_dated.lock().unwrap().is_empty());
    assert_eq!(server.state.lock().unwrap().downloads, 0, "not downloaded");
}
