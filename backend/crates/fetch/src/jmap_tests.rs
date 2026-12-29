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

/// A server that caps the page and gives no total: every page is read, up
/// to the first shorter than the limit it said it used.
#[tokio::test]
async fn a_capped_query_without_a_total_reads_every_page() {
    let e = env();
    let server = FakeJmap::new();
    server.state.lock().unwrap().omit_total = true;
    for i in 0..7 {
        server.add("mb-inbox", Some(&format!("<old{i}@example.com>")), "Old", 3, &["$seen"]);
    }
    let (svc, _) = setup(&e, &server);
    svc.note_session(USER, local_creds());
    let account = add_account(&svc, fields(false, None)).await;
    run_account(&svc, USER, &account).await.unwrap();
    let map = db::pool::with_user_db(&svc.db, USER, move |c| db::jmap_uids::mailbox(c, account.id, "mb-inbox")).await.unwrap().unwrap();
    assert_eq!((map.count, map.next_uid), (7, 8), "pages of three, not only the first");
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

// ---------------------------------------------------------------------------
// Flags both ways, deletions passed on, the whole account
// ---------------------------------------------------------------------------

/// The copy here of a source email (Rave's cache), with these flags.
async fn cache_copy(svc: &FetchService, server: &FakeJmap, id: &str, folder: &'static str, uid: u32, message_id: &'static str, flags: &'static str) {
    use crate::db::folders::UpsertFolderParams;
    use crate::db::messages::UpsertMessageParams;
    let (from, date, size) = server.copy_fields(id);
    db::pool::with_user_db(&svc.db, USER, move |c| {
        let known: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM folders WHERE name = ?1)", [folder], |r| r.get(0)).unwrap();
        if !known {
            db::folders::upsert_folder(c, UpsertFolderParams { name: folder, delimiter: Some("/"), parent: None, flags_csv: "", is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 1, highest_modseq: 0 })?;
        }
        db::messages::upsert_message(c, folder, uid, UpsertMessageParams { message_id: Some(message_id), in_reply_to: None, references_header: None, subject: "s", from_address: &from, from_name: "", to_json: "[]", cc_json: "[]", date: "", date_epoch: date, flags_csv: flags, size, has_attachments: false, snippet: "", reaction: None })
    })
    .await
    .unwrap();
}

async fn mark(svc: &FetchService, folder: &'static str, uid: u32, flags: &'static str) {
    db::pool::with_user_db(&svc.db, USER, move |c| db::messages::update_message_flags(c, folder, uid, flags)).await.unwrap();
}

async fn switch(svc: &FetchService, id: i64, to_source: bool, from_source: bool) -> fa::FetchAccount {
    let f = AccountFields { flags_to_source: Some(to_source), flags_from_source: Some(from_source), ..fields(false, None) };
    db::pool::with_user_db(&svc.db, USER, move |c| fa::update_account(c, id, &f, None, now())).await.unwrap();
    svc.load(USER, id).await.unwrap()
}

#[tokio::test]
async fn read_and_starred_go_both_ways() {
    let e = env();
    let server = FakeJmap::new();
    let (svc, local) = setup(&e, &server);
    svc.note_session(USER, local_creds());
    let account = add_account(&svc, fields(false, None)).await;
    let account = switch(&svc, account.id, true, true).await;
    run_account(&svc, USER, &account).await.unwrap();
    let id = server.add("mb-inbox", Some("<a@example.com>"), "Alpha", 0, &[]);
    assert_eq!(run_account(&svc, USER, &account).await.unwrap().fetched, 1);
    // Rave's sync takes the delivered copy into its cache.
    cache_copy(&svc, &server, &id, "INBOX", 1, "<a@example.com>", "").await;
    run_account(&svc, USER, &account).await.unwrap();

    // Read here: $seen at the source.
    mark(&svc, "INBOX", 1, "\\Seen").await;
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(server.keywords(&id), vec!["$seen"]);
    assert!(std::mem::take(&mut *local.flag_changes.lock().unwrap()).is_empty(), "Rave's own change is not brought back");

    // Starred at the source: starred here.
    server.set_keywords(&id, &["$seen", "$flagged"]);
    run_account(&svc, USER, &account).await.unwrap();
    let changes = std::mem::take(&mut *local.flag_changes.lock().unwrap());
    assert_eq!(changes, vec![("INBOX".to_string(), vec![1], vec!["\\Flagged".to_string()], true)]);
    assert_eq!(server.keywords(&id), vec!["$flagged", "$seen"], "not sent back again");
}

#[tokio::test]
async fn a_deletion_here_goes_to_the_trash_at_the_source() {
    let e = env();
    let server = FakeJmap::new();
    let (svc, _) = setup(&e, &server);
    svc.note_session(USER, local_creds());
    let account = add_account(&svc, fields(false, None)).await;
    run_account(&svc, USER, &account).await.unwrap();
    let id = server.add("mb-inbox", Some("<gone@example.com>"), "Delete me", 0, &[]);
    let kept = server.add("mb-inbox", Some("<kept@example.com>"), "Keep me", 0, &[]);
    assert_eq!(run_account(&svc, USER, &account).await.unwrap().fetched, 2);
    cache_copy(&svc, &server, &id, "INBOX", 1, "<gone@example.com>", "").await;
    cache_copy(&svc, &server, &kept, "INBOX", 2, "<kept@example.com>", "").await;
    let since = now() - 30;
    let account = {
        let aid = account.id;
        db::pool::with_user_db(&svc.db, USER, move |c| {
            c.execute("UPDATE fetch_accounts SET mirror_deletes = ?2, mirror_since = ?3 WHERE id = ?1", rusqlite::params![aid, fa::mirror::DELETED, since]).unwrap();
            Ok::<_, crate::db::DbError>(())
        })
        .await
        .unwrap();
        svc.load(USER, aid).await.unwrap()
    };
    // Deleted for good here.
    db::pool::with_user_db(&svc.db, USER, move |c| {
        fa::record_deleted(c, "INBOX", Some(&[1]), fa::origin::USER, now())?;
        c.execute("DELETE FROM messages WHERE folder = 'INBOX' AND uid = 1", []).unwrap();
        Ok::<_, crate::db::DbError>(())
    })
    .await
    .unwrap();
    let preview = svc.cleanup_now(USER, account.id, None, false).await.unwrap();
    let m = preview.mirror.unwrap();
    assert_eq!((m.deleted, m.moved, m.trash.as_deref()), (1, 0, Some("Trash")), "{m:?}");
    run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(server.mailboxes_of(&id), vec!["mb-trash"], "moved, out of the inbox");
    assert_eq!(server.mailboxes_of(&kept), vec!["mb-inbox"]);
    assert!(server.calls().contains(&"Email/set".to_string()));
}

#[tokio::test]
async fn the_whole_account_is_imported_once_where_it_belongs() {
    use super::import::{self, Clock, Outcome, RunState};
    use crate::db::fetch_import as fi;
    struct At(i64);
    impl Clock for At {
        fn now(&self) -> i64 {
            self.0
        }
    }
    let e = env();
    let server = FakeJmap::new();
    server.mailbox("mb-sent", "Sent Items", None, Some("sent"));
    server.mailbox("mb-work", "Work", None, None);
    server.mailbox("mb-clients", "Clients", Some("mb-work"), None);
    server.mailbox("mb-bills", "Räkningar", None, None);
    let both = server.add("mb-inbox", Some("<inbox@example.com>"), "Inbox mail", 30, &["$seen", "$label2"]);
    server.also_in(&both, "mb-work");
    server.add("mb-inbox", None, "No Message-ID", 29, &[]);
    server.add("mb-sent", Some("<sent@example.com>"), "Sent mail", 28, &["$seen"]);
    server.add("mb-work", Some("<work@example.com>"), "Work mail", 24, &["$flagged", "$answered"]);
    server.add("mb-clients", Some("<client@example.com>"), "Client mail", 23, &[]);
    server.add("mb-bills", Some("<bill@example.com>"), "A bill", 22, &[]);
    server.add("mb-trash", Some("<trash@example.com>"), "Thrown away", 25, &[]);
    let (svc, local) = setup(&e, &server);
    svc.note_session(USER, local_creds());
    let account = add_account(&svc, fields(false, None)).await;
    let (id, at) = (account.id, 1_800_000_000);
    db::pool::with_user_db(&svc.db, USER, move |c| {
        fi::set_kind(c, id, Some(&fi::FolderChoices { folders: Vec::new(), prefix: None }), at)?;
        fi::start(c, id, at)
    })
    .await
    .unwrap();
    let mut rs = RunState::default();
    let stop = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(import::run_once(&svc, USER, id, &At(at), &mut rs, &stop).await, Outcome::Done);
    let appended: Vec<(String, String, Vec<String>)> =
        local.appended_dated.lock().unwrap().iter().map(|(f, m, fl, _)| (f.clone(), String::from_utf8_lossy(m).into_owned(), fl.clone())).collect();
    let folder_of = |subject: &str| -> Vec<String> {
        appended.iter().filter(|(_, m, _)| m.contains(&format!("Subject: {subject}\r\n"))).map(|(f, _, _)| f.clone()).collect()
    };
    assert_eq!(folder_of("Inbox mail"), vec!["INBOX"], "once, though it is in two mailboxes");
    assert_eq!(folder_of("No Message-ID"), vec!["INBOX"]);
    assert_eq!(folder_of("Sent mail"), vec!["Sent"]);
    assert_eq!(folder_of("Work mail"), vec!["Work"]);
    assert_eq!(folder_of("Client mail"), vec!["Work/Clients"]);
    assert_eq!(folder_of("A bill"), vec!["R&AOQ-kningar"]);
    assert!(folder_of("Thrown away").is_empty(), "Trash only when ticked");
    let inbox = appended.iter().find(|(_, m, _)| m.contains("Subject: Inbox mail")).unwrap();
    assert_eq!(inbox.2, vec!["\\Seen".to_string(), "$label2".to_string()]);
    // Run again: nothing twice.
    db::pool::with_user_db(&svc.db, USER, move |c| fi::start(c, id, at)).await.unwrap();
    let downloads = server.state.lock().unwrap().downloads;
    assert_eq!(import::run_once(&svc, USER, id, &At(at), &mut rs, &stop).await, Outcome::Done);
    assert_eq!(local.appended_dated.lock().unwrap().len(), appended.len());
    assert_eq!(server.state.lock().unwrap().downloads, downloads);
}

#[tokio::test]
async fn new_mail_is_pushed_as_idle_reports_it() {
    let e = env();
    let server = FakeJmap::new();
    let (svc, _) = setup(&e, &server);
    let account = add_account(&svc, fields(false, None)).await;
    let login = svc.login_for(USER, &account).await.unwrap();
    let mut s = svc.connector.connect(&login).await.unwrap();
    s.select("INBOX").await.unwrap();
    let wake = tokio::sync::Notify::new();
    let hour = Some(Duration::from_secs(3600));
    // Nothing new: waits until woken.
    wake.notify_one();
    assert!(!s.idle(hour, &wake).await.unwrap());
    // New mail: reported at once.
    server.add("mb-inbox", Some("<pushed@example.com>"), "Pushed", 0, &[]);
    assert!(s.idle(hour, &wake).await.unwrap());
    let sel = s.select("INBOX").await.unwrap();
    assert_eq!(s.uids_after(sel.uid_next - 2).await.unwrap(), vec![sel.uid_next - 1]);
}

// ---------------------------------------------------------------------------
// Sending as a JMAP account (EmailSubmission)
// ---------------------------------------------------------------------------

mod sending {
    use super::*;
    use rave_mail::smtp::client::{jmap_can_send, send_via_jmap, SendableMessage, SmtpError};
    use rave_mail::smtp::types::{JmapRoute, SmtpCredentials};

    fn message(from: &str) -> SendableMessage {
        SendableMessage {
            from: format!("Alice <{from}>"),
            to: vec!["bob@example.com".into()],
            cc: vec!["carol@example.com".into()],
            bcc: vec!["dave@example.com".into()],
            subject: "Lunch".into(),
            text_body: "At noon?".into(),
            html_body: None,
            in_reply_to: None,
            reply_to: None,
            references: None,
            attachments: vec![],
            auto_submitted: false,
            filter_forward: false,
            pgp: None,
            calendar: None,
        }
    }

    async fn route(svc: &FetchService, account: &fa::FetchAccount) -> (JmapRoute, SmtpCredentials) {
        let login = svc.login_for(USER, account).await.unwrap();
        let jmap = JmapRoute { connector: Arc::clone(&svc.connector), login: login.clone() };
        let creds = SmtpCredentials {
            host: account.host.clone(),
            connect_host: account.host.clone(),
            connect_hosts: vec![],
            port: account.port,
            tls: true,
            email: login.username.clone(),
            password: String::new(),
            tls_params: None,
            starttls: None,
            xoauth2: false,
            jmap: Some(jmap.clone()),
        };
        (jmap, creds)
    }

    /// Imported into Drafts, sent with the whole envelope (Bcc too, which is
    /// not in the headers), then filed in Sent by the server: one copy there.
    #[tokio::test]
    async fn a_message_is_submitted_and_filed_in_sent_once() {
        let e = env();
        let server = FakeJmap::new();
        server.offer_sending();
        let (svc, _) = setup(&e, &server);
        let account = add_account(&svc, fields(false, None)).await;
        let (jmap, creds) = route(&svc, &account).await;
        jmap_can_send(&jmap).await.unwrap();

        let id = send_via_jmap(&jmap, &creds, &message("alice@example.com")).await.unwrap();
        assert!(id.starts_with('<') && id.ends_with("@example.com>"), "{id}");
        let sent = server.state.lock().unwrap().sent.clone();
        assert_eq!(sent.len(), 1);
        let (email, from, mut rcpt) = sent[0].clone();
        rcpt.sort();
        assert_eq!(from, "alice@example.com");
        assert_eq!(rcpt, vec!["bob@example.com", "carol@example.com", "dave@example.com"]);
        assert_eq!(server.emails_in("mb-sent"), vec![email.clone()]);
        assert!(server.emails_in("mb-drafts").is_empty(), "moved out of Drafts");
        assert_eq!(server.keywords(&email), vec!["$seen".to_string()], "no $draft once sent");
        let raw = String::from_utf8(server.state.lock().unwrap().emails[&email].raw.clone()).unwrap();
        assert!(raw.contains("Subject: Lunch") && raw.contains(&format!("Message-ID: {id}")), "{raw}");
        assert!(!raw.to_ascii_lowercase().contains("dave@example.com"), "Bcc stays out of the message");
        let calls = server.calls();
        assert!(calls.ends_with(&["Email/import".to_string(), "EmailSubmission/set".to_string()]), "{calls:?}");
    }

    /// A refused submission leaves nothing in Drafts and is not retried.
    #[tokio::test]
    async fn a_refused_message_is_not_kept() {
        let e = env();
        let server = FakeJmap::new();
        server.offer_sending();
        server.state.lock().unwrap().refuse_submission = Some("forbiddenToSend".into());
        let (svc, _) = setup(&e, &server);
        let account = add_account(&svc, fields(false, None)).await;
        let (jmap, creds) = route(&svc, &account).await;
        let err = send_via_jmap(&jmap, &creds, &message("alice@example.com")).await.unwrap_err();
        assert!(matches!(&err, SmtpError::Rejected(d) if d.contains("forbiddenToSend")), "{err}");
        assert!(server.emails_in("mb-drafts").is_empty());
        assert!(server.state.lock().unwrap().sent.is_empty());

        // An address the server has no identity for: refused before anything is uploaded.
        server.state.lock().unwrap().refuse_submission = None;
        let uploaded = server.state.lock().unwrap().blobs.len();
        let err = send_via_jmap(&jmap, &creds, &message("other@example.net")).await.unwrap_err();
        assert!(matches!(&err, SmtpError::Rejected(d) if d.contains("forbiddenFrom")), "{err}");
        assert_eq!(server.state.lock().unwrap().blobs.len(), uploaded);
    }

    /// The server sent the message but its answer was lost: not sent again
    /// (the outbox does not retry it), and the user is told to check Sent.
    #[tokio::test]
    async fn a_submission_whose_answer_is_lost_is_not_sent_again() {
        let e = env();
        let server = FakeJmap::new();
        server.offer_sending();
        server.state.lock().unwrap().lose_answer_to = Some("EmailSubmission/set".into());
        let (svc, _) = setup(&e, &server);
        let account = add_account(&svc, fields(false, None)).await;
        let (jmap, creds) = route(&svc, &account).await;
        let err = send_via_jmap(&jmap, &creds, &message("alice@example.com")).await.unwrap_err();
        assert!(matches!(&err, SmtpError::Unconfirmed(_)), "{err}");
        assert_eq!(server.state.lock().unwrap().sent.len(), 1, "sent once");
        assert_eq!(server.emails_in("mb-sent").len(), 1, "its copy in Sent is kept");
    }

    /// A server without the submission capability: a clear refusal, and
    /// none of sending's methods are called.
    #[tokio::test]
    async fn a_server_without_submission_says_so() {
        let e = env();
        let server = FakeJmap::new();
        let (svc, _) = setup(&e, &server);
        let account = add_account(&svc, fields(false, None)).await;
        let (jmap, creds) = route(&svc, &account).await;
        assert!(matches!(jmap_can_send(&jmap).await, Err(SmtpError::NotOffered)));
        assert!(matches!(send_via_jmap(&jmap, &creds, &message("alice@example.com")).await, Err(SmtpError::NotOffered)));
        assert!(server.calls().is_empty(), "{:?}", server.calls());
        // A wrong token is a failed login, as for SMTP.
        let mut wrong = jmap.clone();
        wrong.login.password = "wrong".into();
        assert!(matches!(jmap_can_send(&wrong).await, Err(SmtpError::AuthenticationFailed)));
    }
}
