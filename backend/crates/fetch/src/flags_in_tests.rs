//! Bringing read, starred and answered changed at the source here
//! (`flags_in`, #176) against the in-memory remote server (`fake.rs`) and the
//! mock IMAP server here.

use std::sync::Arc;
use std::time::Duration;

use super::cycle::{run_account, run_account_as};
use super::fake::{service_with, FakeRemote};
use super::*;
use crate::db::fetch_accounts::{self as fa, AccountFields};
use crate::db::fetch_flags::SEEN;
use crate::db::folders::UpsertFolderParams;
use crate::db::messages::UpsertMessageParams;
use crate::imap::client::mock::MockImapClient;

const USER: &str = "ab12cf";

struct Env {
    _tmp: tempfile::TempDir,
    svc: FetchService,
    local: Arc<MockImapClient>,
}

fn env(remote: &FakeRemote) -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let db = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    let local = Arc::new(MockImapClient::new());
    let svc = service_with(db, remote.clone(), None, local.clone());
    login(&svc);
    Env { _tmp: tmp, svc, local }
}

/// A login here, as an open session leaves it.
fn login(svc: &FetchService) {
    svc.note_session(USER, crate::imap::client::ImapCredentials { host: "mail.here".into(), port: 993, tls: true, email: "alice@example.org".into(), password: "pw".into() });
}

fn fields(to_source: bool, from_source: bool) -> AccountFields {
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
        flags_to_source: Some(to_source),
        flags_from_source: Some(from_source),
    }
}

async fn add_account(svc: &FetchService) -> fa::FetchAccount {
    let seal = svc.sealer(USER);
    let f = fields(false, false);
    let id = db::pool::with_user_db(&svc.db, USER, move |c| fa::insert_account_sealed(c, &f, |id| seal(id, b"secret"), now() - 3600)).await.unwrap();
    svc.load(USER, id).await.unwrap()
}

/// Save the two settings as Settings does.
async fn set(svc: &FetchService, id: i64, to_source: bool, from_source: bool) -> fa::FetchAccount {
    let f = fields(to_source, from_source);
    db::pool::with_user_db(&svc.db, USER, move |c| fa::update_account(c, id, &f, None, now())).await.unwrap();
    svc.load(USER, id).await.unwrap()
}

/// A ledger row as the fetch writes it for the message at `(folder, uid)`
/// there, which came with `fetched` (bits).
async fn fetched(svc: &FetchService, remote: &FakeRemote, account_id: i64, (rfolder, ruid): (&str, u32), key: &str, result: &str, fetched: i64) {
    let entry = fa::LedgerEntry {
        account_id,
        remote_folder: rfolder.into(),
        remote_uid: ruid,
        uid_validity: 1,
        message_key: key.into(),
        size: remote.copy_fields(rfolder, ruid).2,
        fetched_at: now() - 60,
        result: result.into(),
    };
    let key = key.to_string();
    db::pool::with_user_db(&svc.db, USER, move |c| {
        fa::ledger_insert(c, &entry)?;
        db::fetch_flags::note_fetched(c, account_id, &key, fetched)
    })
    .await
    .unwrap();
}

/// A message in Rave's cache with these flags (the folder made if needed).
async fn cache(svc: &FetchService, folder: &'static str, uid: u32, message_id: &str, flags: &str) {
    let (id, flags) = (message_id.to_string(), flags.to_string());
    db::pool::with_user_db(&svc.db, USER, move |c| {
        let known: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM folders WHERE name = ?1)", [folder], |r| r.get(0)).unwrap();
        if !known {
            let flags_csv = if folder == "Sent" { "\\Sent" } else { "" };
            db::folders::upsert_folder(c, UpsertFolderParams { name: folder, delimiter: Some("/"), parent: None, flags_csv, is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 1, highest_modseq: 0 })?;
        }
        db::messages::upsert_message(c, folder, uid, UpsertMessageParams { message_id: Some(&id), in_reply_to: None, references_header: None, subject: "s", from_address: "bob@example.com", from_name: "Bob", to_json: "[]", cc_json: "[]", date: "", date_epoch: 1, flags_csv: &flags, size: 10, has_attachments: false, snippet: "", reaction: None })
    })
    .await
    .unwrap();
}

/// A cached message's flags, as Rave shows them.
async fn here(svc: &FetchService, folder: &'static str, uid: u32) -> String {
    db::pool::with_user_db(&svc.db, USER, move |c| Ok::<_, String>(c.query_row("SELECT flags FROM messages WHERE folder = ?1 AND uid = ?2", rusqlite::params![folder, uid], |r| r.get::<_, String>(0)).unwrap())).await.unwrap()
}

/// Change a cached message's flags, as a click in Rave does.
async fn mark(svc: &FetchService, folder: &'static str, uid: u32, flags: &'static str) {
    db::pool::with_user_db(&svc.db, USER, move |c| db::messages::update_message_flags(c, folder, uid, flags)).await.unwrap();
}

type Change = (String, Vec<u32>, Vec<String>, bool);

/// The flag STOREs made on the server here since the last call.
fn here_stores(local: &MockImapClient) -> Vec<Change> {
    std::mem::take(&mut *local.flag_changes.lock().unwrap())
}

fn change(folder: &str, uids: &[u32], flag: &str, add: bool) -> Change {
    (folder.into(), uids.to_vec(), vec![flag.into()], add)
}

fn source_stores(remote: &FakeRemote) -> Vec<(String, Vec<u32>, String, Vec<String>)> {
    std::mem::take(&mut remote.state.lock().unwrap().stores)
}

async fn activity(svc: &FetchService) -> Vec<db::activity_log::Entry> {
    let f = db::activity_log::Filter { kinds: vec!["flags_in".into()], limit: 50, ..Default::default() };
    db::pool::with_user_db(&svc.db, USER, move |c| db::activity_log::list(c, &f)).await.unwrap().entries
}

async fn activity_messages(svc: &FetchService, id: i64) -> Vec<(String, String)> {
    let rows = db::pool::with_user_db(&svc.db, USER, move |c| db::activity_log::messages(c, id, None)).await.unwrap().unwrap();
    let mut out: Vec<(String, String)> = rows.into_iter().map(|m| (m.status, m.message_id.unwrap_or_default())).collect();
    out.sort();
    out
}

fn changed_since(remote: &FakeRemote) -> Vec<(String, u64)> {
    std::mem::take(&mut remote.state.lock().unwrap().changed_since)
}

#[tokio::test]
async fn off_by_default_nothing_is_brought() {
    let remote = FakeRemote::new().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    assert!(!account.flags_from_source);
    let uid = remote.add("INBOX", Some("<a@x>"), "A", 1, &[]);
    fetched(&e.svc, &remote, account.id, ("INBOX", uid), "<a@x>", "lmtp", 0).await;
    cache(&e.svc, "INBOX", 1, "<a@x>", "").await;
    run_account(&e.svc, USER, &account).await.unwrap();
    remote.set_flags("INBOX", uid, &["\\Seen"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty());
    assert!(changed_since(&remote).is_empty());
    assert_eq!(here(&e.svc, "INBOX", 1).await, "");
}

/// CONDSTORE: the first run only notes where the folder stands (what
/// changed there before stays); then read, starred and unread at the source
/// come here, on the copy wherever the user moved it, once.
#[tokio::test]
async fn changes_at_a_condstore_source_come_here() {
    let remote = FakeRemote::new().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 1, &[]);
    let b = remote.add("INBOX", Some("<b@x>"), "Beta", 1, &[]);
    fetched(&e.svc, &remote, account.id, ("INBOX", a), "<a@x>", "lmtp", 0).await;
    fetched(&e.svc, &remote, account.id, ("INBOX", b), "<b@x>", "lmtp", 0).await;
    cache(&e.svc, "INBOX", 1, "<a@x>", "").await;
    // Moved to the archive here; its copy in Sent does not count.
    cache(&e.svc, "Archive", 9, "<b@x>", "$label").await;
    cache(&e.svc, "Sent", 3, "<b@x>", "").await;
    let account = set(&e.svc, account.id, false, true).await;

    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(changed_since(&remote).is_empty(), "the first look only notes HIGHESTMODSEQ");
    // Nothing changed since: one SELECT, no CHANGEDSINCE.
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(changed_since(&remote).is_empty());

    remote.set_flags("INBOX", a, &["\\Seen", "\\Flagged"]);
    remote.set_flags("INBOX", b, &["\\Seen"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(changed_since(&remote).len(), 1);
    let mut stores = here_stores(&e.local);
    stores.sort();
    assert_eq!(stores, vec![change("Archive", &[9], "\\Seen", true), change("INBOX", &[1], "\\Flagged", true), change("INBOX", &[1], "\\Seen", true)]);
    assert_eq!(here(&e.svc, "INBOX", 1).await, "\\Flagged,\\Seen");
    assert_eq!(here(&e.svc, "Archive", 9).await, "$label,\\Seen", "keywords kept");
    assert_eq!(here(&e.svc, "Sent", 3).await, "");
    let log = activity(&e.svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str()), (1, "ok"));
    assert_eq!(log[0].details["counts"]["updated"], 2);
    assert_eq!(
        activity_messages(&e.svc, log[0].id).await,
        vec![("read".into(), "<a@x>".into()), ("read".into(), "<b@x>".into()), ("starred".into(), "<a@x>".into())]
    );
    assert!(source_stores(&remote).is_empty(), "nothing goes to the source");

    // Once: the next run has nothing to do.
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty());
    assert_eq!(activity(&e.svc).await.len(), 1);

    // Unread and unstarred there: here too.
    remote.set_flags("INBOX", a, &[]);
    run_account(&e.svc, USER, &account).await.unwrap();
    let mut stores = here_stores(&e.local);
    stores.sort();
    assert_eq!(stores, vec![change("INBOX", &[1], "\\Flagged", false), change("INBOX", &[1], "\\Seen", false)]);
    assert_eq!(here(&e.svc, "INBOX", 1).await, "");

    // Off: nothing comes any more, and on again starts from then.
    let account = set(&e.svc, account.id, false, false).await;
    remote.set_flags("INBOX", a, &["\\Seen"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    let account = set(&e.svc, account.id, false, true).await;
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty(), "changed while it was off: not brought");
    assert_eq!(here(&e.svc, "INBOX", 1).await, "");
}

/// Both ways on: a change brought from the source is not sent back, and one
/// sent back is not brought here again when it shows up as a change there.
#[tokio::test]
async fn both_ways_on_there_is_no_ping_pong() {
    let remote = FakeRemote::new().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 1, &[]);
    fetched(&e.svc, &remote, account.id, ("INBOX", a), "<a@x>", "lmtp", 0).await;
    cache(&e.svc, "INBOX", 1, "<a@x>", "").await;
    let account = set(&e.svc, account.id, true, true).await;
    run_account(&e.svc, USER, &account).await.unwrap();

    // Read on the phone: here, and nothing back.
    remote.set_flags("INBOX", a, &["\\Seen"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(here_stores(&e.local), vec![change("INBOX", &[1], "\\Seen", true)]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(source_stores(&remote).is_empty(), "what came from there does not go back");

    // Starred here: there, and its mod-sequence there is no change here.
    changed_since(&remote);
    mark(&e.svc, "INBOX", 1, "\\Flagged,\\Seen").await;
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(source_stores(&remote), vec![("INBOX".into(), vec![a], "+".into(), vec!["\\Flagged".into()])]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(!changed_since(&remote).is_empty(), "Rave's own STORE shows up as a change there");
    assert!(here_stores(&e.local).is_empty());
    assert!(source_stores(&remote).is_empty());
    assert_eq!(here(&e.svc, "INBOX", 1).await, "\\Flagged,\\Seen");
}

/// Changed on both sides before the next run: the change here wins and is
/// sent there; another flag changed at the source still comes here.
#[tokio::test]
async fn changed_on_both_sides_rave_wins() {
    let remote = FakeRemote::new().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 1, &["\\Seen"]);
    fetched(&e.svc, &remote, account.id, ("INBOX", a), "<a@x>", "lmtp", SEEN).await;
    cache(&e.svc, "INBOX", 1, "<a@x>", "\\Seen").await;
    let account = set(&e.svc, account.id, true, true).await;
    run_account(&e.svc, USER, &account).await.unwrap();

    // Marked unread here; at the source unread, then read again and
    // starred: the read state "changed" there too (a new mod-sequence) but
    // ends as Rave last saw it, so only the star is a change there.
    mark(&e.svc, "INBOX", 1, "").await;
    remote.set_flags("INBOX", a, &["\\Seen", "\\Flagged"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(here_stores(&e.local), vec![change("INBOX", &[1], "\\Flagged", true)]);
    assert_eq!(source_stores(&remote), vec![("INBOX".into(), vec![a], "-".into(), vec!["\\Seen".into()])]);
    assert_eq!(here(&e.svc, "INBOX", 1).await, "\\Flagged");

    // Now a real conflict: Rave last saw it unread there, sent it read
    // (refused: the source still has it unread)... modelled directly: sent
    // read, unread at the source as Rave last saw it, unread here since;
    // then read at the source.
    let id = account.id;
    db::pool::with_user_db(&e.svc.db, USER, move |c| {
        c.execute("UPDATE fetch_ledger SET flags_sent = 3, flags_source = 2 WHERE account_id = ?1", [id]).map(|_| ()).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    mark(&e.svc, "INBOX", 1, "\\Flagged").await;
    remote.set_flags("INBOX", a, &["\\Seen", "\\Flagged"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty(), "unread here is kept");
    assert_eq!(source_stores(&remote), vec![("INBOX".into(), vec![a], "-".into(), vec!["\\Seen".into()])], "and goes there");
    let log = activity(&e.svc).await;
    assert_eq!(log[0].details["counts"]["kept"], 1);
    assert_eq!(here(&e.svc, "INBOX", 1).await, "\\Flagged");
}

/// Gmail: All Mail is watched (a message archived there since it was
/// fetched still counts); the inbox is not asked separately.
#[tokio::test]
async fn gmail_changes_are_read_from_all_mail() {
    let remote = FakeRemote::gmail().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 1, &[]);
    let in_all = remote.file_also("INBOX", a, "[Gmail]/All Mail");
    remote.add("[Gmail]/All Mail", Some("<other@x>"), "Not fetched", 1, &[]);
    fetched(&e.svc, &remote, account.id, ("INBOX", a), "<a@x>", "lmtp", 0).await;
    cache(&e.svc, "INBOX", 4, "<a@x>", "").await;
    let account = set(&e.svc, account.id, false, true).await;
    run_account(&e.svc, USER, &account).await.unwrap();

    // Archived and starred in Gmail.
    remote.state.lock().unwrap().folders.get_mut("INBOX").unwrap().messages.remove(&a);
    remote.set_flags("[Gmail]/All Mail", in_all, &["\\Flagged"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(changed_since(&remote).into_iter().map(|(f, _)| f).collect::<Vec<_>>(), vec!["[Gmail]/All Mail".to_string()]);
    assert_eq!(here_stores(&e.local), vec![change("INBOX", &[4], "\\Flagged", true)]);
}

/// Without CONDSTORE: the first scan takes the state there as the starting
/// point; later scans (at most every SCAN_EVERY, always when asked for)
/// bring what changed.
#[tokio::test]
async fn without_condstore_recent_mail_is_scanned() {
    let remote = FakeRemote::new();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    // Read there before it was turned on (the fetch saw it unread).
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 1, &["\\Seen"]);
    let b = remote.add("INBOX", Some("<b@x>"), "Beta", 1, &[]);
    fetched(&e.svc, &remote, account.id, ("INBOX", a), "<a@x>", "lmtp", 0).await;
    fetched(&e.svc, &remote, account.id, ("INBOX", b), "<b@x>", "lmtp", 0).await;
    cache(&e.svc, "INBOX", 1, "<a@x>", "").await;
    cache(&e.svc, "INBOX", 2, "<b@x>", "").await;
    let account = set(&e.svc, account.id, false, true).await;

    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty(), "the first scan is the starting point");
    remote.set_flags("INBOX", b, &["\\Flagged"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty(), "not due yet");
    let metas = remote.state.lock().unwrap().meta_fetches.len();
    run_account_as(&e.svc, USER, &account, crate::activity_log::trigger::MANUAL).await.unwrap();
    assert_eq!(here_stores(&e.local), vec![change("INBOX", &[2], "\\Flagged", true)]);
    assert!(remote.state.lock().unwrap().meta_fetches.len() > metas);
    assert_eq!(here(&e.svc, "INBOX", 1).await, "", "what changed there before is not brought");
}

/// Imported mail is never touched; without a login here nothing is looked
/// at and the mark stays, so nothing is lost; a failure here waits.
#[tokio::test]
async fn imports_no_login_and_a_failure_here() {
    let remote = FakeRemote::new().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 1, &[]);
    let imp = remote.add("INBOX", Some("<imp@x>"), "Imported", 1, &[]);
    fetched(&e.svc, &remote, account.id, ("INBOX", a), "<a@x>", "lmtp", 0).await;
    fetched(&e.svc, &remote, account.id, ("INBOX", imp), "<imp@x>", "import", 0).await;
    cache(&e.svc, "INBOX", 1, "<a@x>", "").await;
    cache(&e.svc, "INBOX", 2, "<imp@x>", "").await;
    let account = set(&e.svc, account.id, false, true).await;
    run_account(&e.svc, USER, &account).await.unwrap();

    remote.set_flags("INBOX", imp, &["\\Seen"]);
    remote.set_flags("INBOX", a, &["\\Seen"]);
    e.svc.forget_session(USER);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty());
    assert!(changed_since(&remote).is_empty(), "nothing looked at without a login here");

    login(&e.svc);
    e.local.fail_with(Some(crate::imap::error::ImapError::ConnectionFailed(rave_mail::error::ConnectError::Unreachable)));
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(here(&e.svc, "INBOX", 1).await, "");
    let log = activity(&e.svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str()), (1, "failed"));
    assert!(log[0].retry_at.is_some_and(|r| r > now()));
    e.local.fail_with(None);
    here_stores(&e.local);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty(), "waits before trying again");
    e.svc.flags_in_retry_now(USER, account.id);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(here_stores(&e.local), vec![change("INBOX", &[1], "\\Seen", true)], "the import's message is left");
    assert_eq!(here(&e.svc, "INBOX", 2).await, "");
    assert_eq!(here(&e.svc, "INBOX", 1).await, "\\Seen");
}

/// More changes than a run takes: the lowest mod-sequences first, the rest
/// in the next run.
#[tokio::test]
async fn a_run_takes_at_most_max_per_run() {
    let remote = FakeRemote::new().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    let n = flags_in::MAX_PER_RUN + 3;
    for i in 0..n {
        let key = format!("<m{i}@x>");
        let uid = remote.add("INBOX", Some(&key), "M", 1, &[]);
        fetched(&e.svc, &remote, account.id, ("INBOX", uid), &key, "lmtp", 0).await;
        cache(&e.svc, "INBOX", uid, &key, "").await;
    }
    let account = set(&e.svc, account.id, false, true).await;
    run_account(&e.svc, USER, &account).await.unwrap();
    for uid in remote.uids("INBOX") {
        remote.set_flags("INBOX", uid, &["\\Flagged"]);
    }
    run_account(&e.svc, USER, &account).await.unwrap();
    let first: usize = here_stores(&e.local).iter().map(|c| c.1.len()).sum();
    assert_eq!(first, flags_in::MAX_PER_RUN);
    assert_eq!(activity(&e.svc).await[0].details["counts"]["capped"], true);
    run_account(&e.svc, USER, &account).await.unwrap();
    let second: usize = here_stores(&e.local).iter().map(|c| c.1.len()).sum();
    assert_eq!(second, 3);
}

/// CONDSTORE: a change at the source to mail just fetched but not in Rave's
/// cache yet (the run came before the sync here took it in) is asked for
/// again until it is here, then brought; mail fetched longer ago than
/// `HOLD_FOR` and not here holds nothing (it is gone here).
#[tokio::test]
async fn a_change_before_the_copy_is_cached_comes_later() {
    let remote = FakeRemote::gmail().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 1, &[]);
    let old = remote.add("INBOX", Some("<old@x>"), "Old", 1, &[]);
    let a_all = remote.file_also("INBOX", a, "[Gmail]/All Mail");
    let old_all = remote.file_also("INBOX", old, "[Gmail]/All Mail");
    fetched(&e.svc, &remote, account.id, ("INBOX", a), "<a@x>", "lmtp", 0).await;
    fetched(&e.svc, &remote, account.id, ("INBOX", old), "<old@x>", "lmtp", 0).await;
    let id = account.id;
    db::pool::with_user_db(&e.svc.db, USER, move |c| {
        c.execute("UPDATE fetch_ledger SET fetched_at = ?2 WHERE account_id = ?1 AND message_key = '<old@x>'", rusqlite::params![id, now() - 2 * flags_in::HOLD_FOR]).map(|_| ()).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let account = set(&e.svc, account.id, false, true).await;
    run_account(&e.svc, USER, &account).await.unwrap();

    // Read in Gmail's app before either is cached here.
    remote.set_flags("[Gmail]/All Mail", old_all, &["\\Seen"]);
    remote.set_flags("[Gmail]/All Mail", a_all, &["\\Seen"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(here_stores(&e.local).is_empty());
    assert_eq!(changed_since(&remote).len(), 1);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(changed_since(&remote).len(), 1, "asked again: the mark waits for it");

    // The sync here takes both in: the recent one comes, the old one does not.
    cache(&e.svc, "INBOX", 4, "<a@x>", "").await;
    cache(&e.svc, "INBOX", 5, "<old@x>", "").await;
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(here_stores(&e.local), vec![change("INBOX", &[4], "\\Seen", true)]);
    assert_eq!(here(&e.svc, "INBOX", 4).await, "\\Seen");
    assert_eq!(here(&e.svc, "INBOX", 5).await, "");

    // Brought: the mark moves on, nothing more is asked.
    changed_since(&remote);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert!(changed_since(&remote).is_empty());
    assert!(here_stores(&e.local).is_empty());
}

/// A team mailbox's copy of the same mail is not the user's: left as it
/// is. A folder here whose server refuses the change is left too, logged,
/// while the other folders still go and the run does not fail (it waited
/// up to 6 hours on every retry before).
#[tokio::test]
async fn shared_copies_are_left_and_a_refused_folder_does_not_fail_the_run() {
    let remote = FakeRemote::new().with_condstore();
    let e = env(&remote);
    let account = add_account(&e.svc).await;
    let a = remote.add("INBOX", Some("<a@x>"), "Alpha", 1, &[]);
    let b = remote.add("INBOX", Some("<b@x>"), "Beta", 1, &[]);
    let t = remote.add("INBOX", Some("<team@x>"), "Team", 1, &[]);
    for (uid, key) in [(a, "<a@x>"), (b, "<b@x>"), (t, "<team@x>")] {
        fetched(&e.svc, &remote, account.id, ("INBOX", uid), key, "lmtp", 0).await;
    }
    cache(&e.svc, "INBOX", 1, "<a@x>", "").await;
    cache(&e.svc, "Locked", 2, "<a@x>", "").await;
    cache(&e.svc, "Locked", 3, "<b@x>", "").await;
    cache(&e.svc, "INBOX", 4, "<team@x>", "").await;
    cache(&e.svc, "shared/team@example.com", 9, "<team@x>", "").await;
    e.local.refuse_stores_in("Locked");
    let account = set(&e.svc, account.id, false, true).await;
    run_account(&e.svc, USER, &account).await.unwrap();

    for uid in [a, b, t] {
        remote.set_flags("INBOX", uid, &["\\Seen"]);
    }
    run_account(&e.svc, USER, &account).await.unwrap();
    let mut stores = here_stores(&e.local);
    for s in &mut stores {
        s.1.sort_unstable();
    }
    assert_eq!(stores, vec![change("INBOX", &[1, 4], "\\Seen", true)], "never the team's copy");
    assert_eq!(here(&e.svc, "shared/team@example.com", 9).await, "");
    assert_eq!(here(&e.svc, "Locked", 2).await, "", "refused: as it is");
    assert_eq!(here(&e.svc, "INBOX", 1).await, "\\Seen");
    let log = activity(&e.svc).await;
    assert_eq!((log.len(), log[0].outcome.as_str(), log[0].retry_at), (1, "ok", None));
    assert_eq!((log[0].details["counts"]["updated"].as_u64(), log[0].details["counts"]["refused"].as_u64()), (Some(2), Some(1)));
    let rows = activity_messages(&e.svc, log[0].id).await;
    assert!(rows.contains(&("refused".into(), "<b@x>".into())), "{rows:?}");

    // No wait: the next change comes at the next run.
    remote.set_flags("INBOX", a, &["\\Seen", "\\Flagged"]);
    run_account(&e.svc, USER, &account).await.unwrap();
    assert_eq!(here_stores(&e.local), vec![change("INBOX", &[1], "\\Flagged", true)]);
}
