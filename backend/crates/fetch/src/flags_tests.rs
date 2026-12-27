//! Sending read, starred and answered back to the source (`flags`, #176)
//! against the in-memory remote server (`fake.rs`).

use std::sync::Arc;
use std::time::Duration;

use super::cycle::run_account;
use super::fake::{service, service_with, FakeRemote};
use super::*;
use crate::db::fetch_accounts::{self as fa, AccountFields};
use crate::db::folders::UpsertFolderParams;
use crate::db::messages::UpsertMessageParams;
use crate::imap::client::mock::MockImapClient;

const USER: &str = "ab12cf";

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

fn fields(flags_to_source: Option<bool>) -> AccountFields {
    AccountFields {
        name: "Mail".into(),
        host: "imap.example.com".into(),
        port: 993,
        security: "tls".into(),
        username: "alice@example.com".into(),
        auth: "password".into(),
        fetch_spam: false,
        enabled: true,
        apply_filters: true,
        cleanup_days: None,
        backfill_days: None,
        local_login: "alice@example.org".into(),
        deliver_folder: None,
        mirror_deletes: None,
        flags_to_source,
        flags_from_source: None,
    }
}

async fn add_account(svc: &FetchService) -> fa::FetchAccount {
    let seal = svc.sealer(USER);
    let f = fields(None);
    let id = db::pool::with_user_db(&svc.db, USER, move |c| fa::insert_account_sealed(c, &f, |id| seal(id, b"secret"), now() - 3600)).await.unwrap();
    svc.load(USER, id).await.unwrap()
}

/// Turn the option on or off as Settings saves it.
async fn set_on(svc: &FetchService, id: i64, on: bool) -> fa::FetchAccount {
    let f = fields(Some(on));
    db::pool::with_user_db(&svc.db, USER, move |c| fa::update_account(c, id, &f, None, now())).await.unwrap();
    svc.load(USER, id).await.unwrap()
}

/// A ledger row as the fetch writes it for the message `ruid` of `rfolder`.
async fn ledger_row(svc: &FetchService, remote: &FakeRemote, account_id: i64, rfolder: &str, ruid: u32, key: &str, result: &str) {
    let entry = fa::LedgerEntry {
        account_id,
        remote_folder: rfolder.into(),
        remote_uid: ruid,
        uid_validity: 1,
        message_key: key.into(),
        size: remote.copy_fields(rfolder, ruid).2,
        fetched_at: 0,
        result: result.into(),
    };
    db::pool::with_user_db(&svc.db, USER, move |c| fa::ledger_insert(c, &entry)).await.unwrap();
}

/// A message in Rave's cache with these flags (the folder made if needed).
async fn cache(svc: &FetchService, folder: &'static str, uid: u32, message_id: &str, flags: &str) {
    let (id, flags) = (message_id.to_string(), flags.to_string());
    db::pool::with_user_db(&svc.db, USER, move |c| {
        let known: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM folders WHERE name = ?1)", [folder], |r| r.get(0)).unwrap();
        if !known {
            db::folders::upsert_folder(c, UpsertFolderParams { name: folder, delimiter: Some("/"), parent: None, flags_csv: "", is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 1, highest_modseq: 0 })?;
        }
        db::messages::upsert_message(c, folder, uid, UpsertMessageParams { message_id: Some(&id), in_reply_to: None, references_header: None, subject: "s", from_address: "bob@example.com", from_name: "Bob", to_json: "[]", cc_json: "[]", date: "", date_epoch: 1, flags_csv: &flags, size: 10, has_attachments: false, snippet: "", reaction: None })
    })
    .await
    .unwrap();
}

/// Change a cached message's flags, as a click in Rave (or any mail app here) does.
async fn mark(svc: &FetchService, folder: &'static str, uid: u32, flags: &'static str) {
    db::pool::with_user_db(&svc.db, USER, move |c| db::messages::update_message_flags(c, folder, uid, flags)).await.unwrap();
}

type Store = (String, Vec<u32>, String, Vec<String>);

fn stores(remote: &FakeRemote) -> Vec<Store> {
    std::mem::take(&mut remote.state.lock().unwrap().stores)
}

fn store(folder: &str, uids: &[u32], op: &str, flag: &str) -> Store {
    (folder.into(), uids.to_vec(), op.into(), vec![flag.into()])
}

fn flags_at(remote: &FakeRemote, folder: &str, uid: u32) -> Vec<String> {
    let mut f = remote.state.lock().unwrap().folders[folder].messages[&uid].flags.clone();
    f.sort();
    f
}

async fn activity(svc: &FetchService) -> Vec<db::activity_log::Entry> {
    let f = db::activity_log::Filter { kinds: vec!["flags".into()], limit: 50, ..Default::default() };
    db::pool::with_user_db(&svc.db, USER, move |c| db::activity_log::list(c, &f)).await.unwrap().entries
}

async fn activity_messages(svc: &FetchService, id: i64) -> Vec<(String, String)> {
    let rows = db::pool::with_user_db(&svc.db, USER, move |c| db::activity_log::messages(c, id, None)).await.unwrap().unwrap();
    let mut out: Vec<(String, String)> = rows.into_iter().map(|m| (m.status, m.message_id.unwrap_or_default())).collect();
    out.sort();
    out
}

#[tokio::test]
async fn off_by_default_nothing_is_sent() {
    let e = env();
    let remote = FakeRemote::new();
    let svc = service(Arc::clone(&e.db), remote.clone(), None);
    let account = add_account(&svc).await;
    assert!(!account.flags_to_source);
    let uid = remote.add("INBOX", Some("<a@x>"), "A", 1, &[]);
    ledger_row(&svc, &remote, account.id, "INBOX", uid, "<a@x>", "lmtp").await;
    cache(&svc, "INBOX", 1, "<a@x>", "").await;
    mark(&svc, "INBOX", 1, "\\Seen,\\Flagged").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty());
    assert!(flags_at(&remote, "INBOX", uid).is_empty());
    assert!(activity(&svc).await.is_empty());
}

/// Turning it on sends nothing of before; then read, unread, star, unstar
/// and answered go after a run, only the net change, and only once.
#[tokio::test]
async fn changes_here_after_turning_it_on_go_to_the_source() {
    let e = env();
    let remote = FakeRemote::new();
    let svc = service(Arc::clone(&e.db), remote.clone(), None);
    let account = add_account(&svc).await;
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 3, &[]);
    let b = remote.add("INBOX", Some("<b@x>"), "Beta", 3, &["\\Seen", "\\Flagged"]);
    ledger_row(&svc, &remote, account.id, "INBOX", a, "<a@x>", "lmtp").await;
    ledger_row(&svc, &remote, account.id, "INBOX", b, "<b@x>", "append").await;
    // Read and starred here before it was turned on; b as it came.
    cache(&svc, "INBOX", 1, "<a@x>", "\\Seen,\\Flagged").await;
    cache(&svc, "INBOX", 2, "<b@x>", "\\Seen,\\Flagged").await;

    let account = set_on(&svc, account.id, true).await;
    assert!(account.flags_since.is_some());
    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty(), "the state from before stays where it is");
    assert!(flags_at(&remote, "INBOX", a).is_empty());

    // Unread and unstarred, read and unread again (no net change), starred again.
    mark(&svc, "INBOX", 1, "").await;
    mark(&svc, "INBOX", 2, "\\Seen").await;
    mark(&svc, "INBOX", 2, "").await;
    mark(&svc, "INBOX", 2, "\\Flagged").await;
    run_account(&svc, USER, &account).await.unwrap();
    // a is already unread and unstarred at the source: nothing to send for it.
    assert_eq!(stores(&remote), vec![store("INBOX", &[b], "-", "\\Seen")]);
    assert_eq!(flags_at(&remote, "INBOX", b), vec!["\\Flagged".to_string()]);
    let log = activity(&svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str(), log[0].changes), (1, "ok", 1));
    assert_eq!(log[0].details["counts"]["updated"], 1);
    assert_eq!(log[0].details["counts"]["unchanged"], 1);
    assert_eq!(activity_messages(&svc, log[0].id).await, vec![("unread".into(), "<b@x>".into())]);

    // Read, starred and answered here.
    mark(&svc, "INBOX", 1, "\\Seen,\\Flagged,\\Answered").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(
        stores(&remote),
        vec![store("INBOX", &[a], "+", "\\Seen"), store("INBOX", &[a], "+", "\\Flagged"), store("INBOX", &[a], "+", "\\Answered")]
    );
    assert_eq!(flags_at(&remote, "INBOX", a), vec!["\\Answered".to_string(), "\\Flagged".into(), "\\Seen".into()]);
    let log = activity(&svc).await;
    assert_eq!(
        activity_messages(&svc, log[0].id).await,
        vec![("answered".into(), "<a@x>".into()), ("read".into(), "<a@x>".into()), ("starred".into(), "<a@x>".into())]
    );

    // Sent once: the next run has nothing to do.
    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty());
    assert_eq!(activity(&svc).await.len(), 2, "a run with nothing to send is not logged");

    // Answered is never taken away; unstarring is.
    mark(&svc, "INBOX", 1, "\\Seen").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(stores(&remote), vec![store("INBOX", &[a], "-", "\\Flagged")]);
    assert!(flags_at(&remote, "INBOX", a).contains(&"\\Answered".to_string()));

    // Off: nothing goes any more.
    let account = set_on(&svc, account.id, false).await;
    mark(&svc, "INBOX", 1, "").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty());
}

/// Mail fetched after it was turned on: what was added here before the run
/// that first sees it goes too; a flag it arrived with that the mail server
/// here did not keep is not taken away at the source.
#[tokio::test]
async fn new_mail_read_before_the_next_run_is_sent_and_a_lost_flag_is_not() {
    let e = env();
    let remote = FakeRemote::new();
    let local = Arc::new(MockImapClient::new());
    let svc = service_with(Arc::clone(&e.db), remote.clone(), None, local.clone());
    svc.note_session(USER, crate::imap::client::ImapCredentials { host: "mail.here".into(), port: 993, tls: true, email: "alice@example.org".into(), password: "pw".into() });
    let account = add_account(&svc).await;
    let account = set_on(&svc, account.id, true).await;
    run_account(&svc, USER, &account).await.unwrap();

    let read = remote.add("INBOX", Some("<read@x>"), "Read here", 0, &[]);
    let starred = remote.add("INBOX", Some("<starred@x>"), "Starred there", 0, &["\\Flagged"]);
    assert_eq!(run_account(&svc, USER, &account).await.unwrap().fetched, 2);
    // Not in the cache yet: nothing to look at.
    assert!(stores(&remote).is_empty());
    // In the cache now: one read here, the other without the star it came with.
    cache(&svc, "INBOX", 1, "<read@x>", "\\Seen").await;
    cache(&svc, "INBOX", 2, "<starred@x>", "").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(stores(&remote), vec![store("INBOX", &[read], "+", "\\Seen")]);
    assert_eq!(flags_at(&remote, "INBOX", starred), vec!["\\Flagged".to_string()], "the star stays at the source");

    // From then on both are followed as usual.
    mark(&svc, "INBOX", 2, "\\Seen").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(stores(&remote), vec![store("INBOX", &[starred], "+", "\\Seen")]);
}

/// A message gone at the source (no All Mail to look in) is skipped and not
/// looked for again until it changes here again; the others still go.
#[tokio::test]
async fn a_message_gone_at_the_source_is_skipped() {
    let e = env();
    let remote = FakeRemote::new();
    let svc = service(Arc::clone(&e.db), remote.clone(), None);
    let account = add_account(&svc).await;
    let gone = remote.add("INBOX", Some("<gone@x>"), "Gone", 2, &[]);
    let kept = remote.add("INBOX", Some("<kept@x>"), "Kept", 2, &[]);
    ledger_row(&svc, &remote, account.id, "INBOX", gone, "<gone@x>", "lmtp").await;
    ledger_row(&svc, &remote, account.id, "INBOX", kept, "<kept@x>", "lmtp").await;
    cache(&svc, "INBOX", 1, "<gone@x>", "").await;
    cache(&svc, "INBOX", 2, "<kept@x>", "").await;
    let account = set_on(&svc, account.id, true).await;
    remote.state.lock().unwrap().folders.get_mut("INBOX").unwrap().messages.remove(&gone);
    mark(&svc, "INBOX", 1, "\\Seen").await;
    mark(&svc, "INBOX", 2, "\\Seen").await;

    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(stores(&remote), vec![store("INBOX", &[kept], "+", "\\Seen")]);
    let log = activity(&svc).await;
    assert_eq!(log[0].outcome, "ok");
    assert_eq!(log[0].details["counts"]["gone"], 1);
    assert_eq!(activity_messages(&svc, log[0].id).await, vec![("gone".into(), "<gone@x>".into()), ("read".into(), "<kept@x>".into())]);

    // Not looked for again.
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(activity(&svc).await.len(), 1);
}

#[tokio::test]
async fn imported_mail_is_never_sent() {
    let e = env();
    let remote = FakeRemote::gmail();
    let svc = service(Arc::clone(&e.db), remote.clone(), None);
    let account = add_account(&svc).await;
    for (i, (id, result)) in [("<imp@x>", "import"), ("<gm@x>", "local")].into_iter().enumerate() {
        let uid = remote.add("[Gmail]/All Mail", Some(id), id, 2, &[]);
        let (aid, gm) = (account.id, format!("{}", 1000 + i));
        db::pool::with_user_db(&svc.db, USER, move |c| {
            c.execute(
                "INSERT INTO fetch_ledger (account_id, remote_folder, remote_uid, uid_validity, message_key, size, fetched_at, result, gm_msgid, message_id)
                 VALUES (?1, '[Gmail]/All Mail', ?2, 1, ?3, 0, 0, ?4, ?5, ?3)",
                rusqlite::params![aid, uid, id, result, gm],
            )
            .unwrap();
            Ok::<_, crate::db::DbError>(())
        })
        .await
        .unwrap();
        cache(&svc, "INBOX", i as u32 + 1, id, "").await;
    }
    let account = set_on(&svc, account.id, true).await;
    mark(&svc, "INBOX", 1, "\\Seen,\\Flagged").await;
    mark(&svc, "INBOX", 2, "\\Seen").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty());
    assert!(activity(&svc).await.is_empty());
}

/// Gmail: archived at the source since it was fetched (no longer in the
/// inbox), it is found in All Mail by Message-ID; one still in the inbox is
/// changed there.
#[tokio::test]
async fn gmail_mail_archived_at_the_source_is_changed_in_all_mail() {
    let e = env();
    let remote = FakeRemote::gmail();
    let svc = service(Arc::clone(&e.db), remote.clone(), None);
    let account = add_account(&svc).await;
    let archived = remote.add("INBOX", Some("<archived@x>"), "Archived", 2, &[]);
    let in_all = remote.file_also("INBOX", archived, "[Gmail]/All Mail");
    let inbox = remote.add("INBOX", Some("<inbox@x>"), "Inbox", 2, &[]);
    remote.file_also("INBOX", inbox, "[Gmail]/All Mail");
    ledger_row(&svc, &remote, account.id, "INBOX", archived, "<archived@x>", "lmtp").await;
    ledger_row(&svc, &remote, account.id, "INBOX", inbox, "<inbox@x>", "lmtp").await;
    cache(&svc, "INBOX", 1, "<archived@x>", "").await;
    cache(&svc, "Archive", 1, "<inbox@x>", "").await;
    let account = set_on(&svc, account.id, true).await;
    remote.state.lock().unwrap().folders.get_mut("INBOX").unwrap().messages.remove(&archived);
    mark(&svc, "INBOX", 1, "\\Seen,\\Flagged").await;
    mark(&svc, "Archive", 1, "\\Flagged").await;

    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(
        stores(&remote),
        vec![
            store("INBOX", &[inbox], "+", "\\Flagged"),
            store("[Gmail]/All Mail", &[in_all], "+", "\\Seen"),
            store("[Gmail]/All Mail", &[in_all], "+", "\\Flagged"),
        ]
    );
    assert_eq!(flags_at(&remote, "[Gmail]/All Mail", in_all), vec!["\\Flagged".to_string(), "\\Seen".into()]);
}

/// A failed STORE leaves the change for later (the fetch still succeeds),
/// waits before trying again, then goes through.
#[tokio::test]
async fn a_failed_send_is_retried_after_a_wait() {
    let e = env();
    let remote = FakeRemote::new();
    let svc = service(Arc::clone(&e.db), remote.clone(), None);
    let account = add_account(&svc).await;
    let uid = remote.add("INBOX", Some("<m@x>"), "M", 2, &[]);
    ledger_row(&svc, &remote, account.id, "INBOX", uid, "<m@x>", "lmtp").await;
    cache(&svc, "INBOX", 1, "<m@x>", "").await;
    let account = set_on(&svc, account.id, true).await;
    mark(&svc, "INBOX", 1, "\\Seen").await;
    remote.state.lock().unwrap().fail_stores = 1;

    run_account(&svc, USER, &account).await.unwrap();
    assert!(flags_at(&remote, "INBOX", uid).is_empty());
    let log = activity(&svc).await;
    assert_eq!(log[0].outcome, "failed");
    assert!(log[0].retry_at.is_some_and(|r| r > now()));
    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty(), "waits before trying again");
    svc.flags_retry_now(USER, account.id);
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(stores(&remote), vec![store("INBOX", &[uid], "+", "\\Seen")]);
    let log = activity(&svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str(), log[0].changes), (2, "ok", 1));
}

async fn refused_folders(svc: &FetchService, id: i64) -> Vec<(String, u32)> {
    svc.load(USER, id).await.unwrap().flags_refused.into_iter().collect()
}

/// A folder whose server refuses the STORE (read-only, an ACL, a full
/// quota: a tagged NO) keeps its changes unsent and waits like any failure,
/// while the other folders still go; refused `GIVE_UP` times in a row it is
/// given up: settled as refused, not asked again, noted on the account
/// until the option is turned off and on again (#274).
#[tokio::test]
async fn a_refused_store_is_not_sent_retried_then_given_up() {
    let e = env();
    let remote = FakeRemote::new();
    remote.folder("Shared", &[]);
    let svc = service(Arc::clone(&e.db), remote.clone(), None);
    let account = add_account(&svc).await;
    let mine = remote.add("INBOX", Some("<mine@x>"), "Mine", 2, &[]);
    let shared = remote.add("Shared", Some("<shared@x>"), "Shared", 2, &[]);
    ledger_row(&svc, &remote, account.id, "INBOX", mine, "<mine@x>", "lmtp").await;
    ledger_row(&svc, &remote, account.id, "Shared", shared, "<shared@x>", "lmtp").await;
    cache(&svc, "INBOX", 1, "<mine@x>", "").await;
    cache(&svc, "INBOX", 2, "<shared@x>", "").await;
    let account = set_on(&svc, account.id, true).await;
    mark(&svc, "INBOX", 1, "\\Seen").await;
    mark(&svc, "INBOX", 2, "\\Seen").await;
    remote.state.lock().unwrap().refuse_stores.insert("Shared".into(), flags::GIVE_UP);

    // The inbox goes; the refused folder is left unsent and waits.
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(stores(&remote), vec![store("INBOX", &[mine], "+", "\\Seen")]);
    assert!(flags_at(&remote, "Shared", shared).is_empty());
    let log = activity(&svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str(), log[0].changes), (1, "interrupted", 1));
    assert!(log[0].retry_at.is_some_and(|r| r > now()));
    assert_eq!(log[0].error_code.as_deref(), Some(codes::REFUSED));
    assert_eq!((log[0].details["counts"]["updated"].as_u64(), log[0].details["counts"]["refused"].as_u64()), (Some(1), Some(1)));
    assert_eq!(activity_messages(&svc, log[0].id).await, vec![("read".into(), "<mine@x>".into()), ("refused".into(), "<shared@x>".into())]);
    assert_eq!(refused_folders(&svc, account.id).await, vec![("Shared".into(), 1)]);
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(activity(&svc).await.len(), 1, "waits before trying again");

    // Refused again: still unsent, tried again after the wait.
    svc.flags_retry_now(USER, account.id);
    run_account(&svc, USER, &account).await.unwrap();
    let log = activity(&svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str()), (2, "failed"));
    assert_eq!(refused_folders(&svc, account.id).await, vec![("Shared".into(), 2)]);
    assert!(flags::given_up(&svc.load(USER, account.id).await.unwrap()).is_empty(), "not given up yet");

    // The last refusal gives the folder up: settled, the run is done.
    svc.flags_retry_now(USER, account.id);
    run_account(&svc, USER, &account).await.unwrap();
    let log = activity(&svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str()), (3, "ok"));
    assert_eq!(log[0].details["stopped"], serde_json::json!(["Shared"]));
    assert_eq!(log[0].details["counts"]["refused"], 1);
    assert_eq!(refused_folders(&svc, account.id).await, vec![("Shared".into(), flags::GIVE_UP)]);
    assert_eq!(flags::given_up(&svc.load(USER, account.id).await.unwrap()), vec!["Shared".to_string()]);
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(activity(&svc).await.len(), 3, "settled: nothing left to send");

    // A later change there is not sent to that folder at all (the server
    // would take it now: it is not asked).
    mark(&svc, "INBOX", 2, "\\Seen,\\Flagged").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty());
    let log = activity(&svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str()), (4, "ok"));
    assert_eq!(activity_messages(&svc, log[0].id).await, vec![("refused".into(), "<shared@x>".into())]);
    assert!(flags_at(&remote, "Shared", shared).is_empty());

    // Off and on again: the folder is tried again.
    set_on(&svc, account.id, false).await;
    let account = set_on(&svc, account.id, true).await;
    assert!(refused_folders(&svc, account.id).await.is_empty());
    mark(&svc, "INBOX", 2, "\\Seen,\\Flagged,\\Answered").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(stores(&remote), vec![store("Shared", &[shared], "+", "\\Answered")]);
}

/// A refusal followed by a run that goes through counts no more: the
/// folder starts over, and the change is sent once.
#[tokio::test]
async fn a_refusal_then_a_send_that_works_starts_over() {
    let e = env();
    let remote = FakeRemote::new();
    let svc = service(Arc::clone(&e.db), remote.clone(), None);
    let account = add_account(&svc).await;
    let uid = remote.add("INBOX", Some("<m@x>"), "M", 2, &[]);
    ledger_row(&svc, &remote, account.id, "INBOX", uid, "<m@x>", "lmtp").await;
    cache(&svc, "INBOX", 1, "<m@x>", "").await;
    let account = set_on(&svc, account.id, true).await;
    mark(&svc, "INBOX", 1, "\\Seen").await;
    remote.state.lock().unwrap().refuse_stores.insert("INBOX".into(), 1);

    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty());
    assert_eq!(refused_folders(&svc, account.id).await, vec![("INBOX".into(), 1)]);
    svc.flags_retry_now(USER, account.id);
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(stores(&remote), vec![store("INBOX", &[uid], "+", "\\Seen")]);
    assert_eq!(flags_at(&remote, "INBOX", uid), vec!["\\Seen".to_string()]);
    assert!(refused_folders(&svc, account.id).await.is_empty());
    let log = activity(&svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str(), log[0].changes), (2, "ok", 1));
    run_account(&svc, USER, &account).await.unwrap();
    assert!(stores(&remote).is_empty(), "sent once");
}
