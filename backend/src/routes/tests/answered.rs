//! A reply sent marks the message it answers `\Answered`, a forward the
//! message it forwards `$Forwarded`, on the server and in Rave's cache
//! (`send::original`, board #325). The Outbox's sends (undo delay, Send later)
//! are tested with its worker (`realtime::outbox_worker`).

use super::*;
use crate::realtime::events::MailEvent;
use crate::send::original::{self, ANSWERED, FORWARDED, MAX_COPIES};
use serde_json::json;

/// A shared mailbox Rave manages (its owner noted as the registry does).
const TEAM_OWNER: &str = "answered-team@example.com";
const TEAM_INBOX: &str = "shared/answered-team@example.com";
const TEAM_ID: i64 = 932_501;

/// Folders with a copy of the original (`<orig@example.com>`): INBOX UID 1,
/// Archive UID 7, a Rave shared mailbox's inbox UID 3, another owner's
/// Dovecot share UID 4 and a Stalwart group folder UID 5; and another
/// message (INBOX UID 2).
fn originals(t: &TestEnv) {
    let conn = t.db();
    let copies = [
        ("INBOX", 1, "<orig@example.com>"),
        ("Archive", 7, "<orig@example.com>"),
        (TEAM_INBOX, 3, "<orig@example.com>"),
        ("shared/bob@example.com/Projects", 4, "<orig@example.com>"),
        ("Shared Folders/family@example.com/INBOX", 5, "<orig@example.com>"),
        ("INBOX", 2, "<other@example.com>"),
    ];
    for (folder, uid, mid) in copies {
        // Not upsert_folder: INBOX twice would cascade away its first message.
        crate::db::folders::insert_folder_if_new(&conn, folder, Some("/"), "").unwrap();
        crate::db::messages::upsert_message(&conn, folder, uid, UpsertMessageParams { message_id: Some(mid), in_reply_to: None, references_header: None, subject: "Offer", from_address: "bob@example.com", from_name: "Bob", to_json: "[]", cc_json: "[]", date: "2026-12-01", date_epoch: 0, flags_csv: "\\Seen", size: 0, has_attachments: false, snippet: "", reaction: None })
            .unwrap();
    }
}

fn flags_of(t: &TestEnv, folder: &str, uid: u32) -> String {
    t.db().query_row("SELECT flags FROM messages WHERE folder = ?1 AND uid = ?2", rusqlite::params![folder, uid], |r| r.get(0)).unwrap()
}

/// A login of its own: a send rings the user's sync worker
/// (`ring_after_append`), and the sync's tests run as alice@example.com.
fn env(smtp: MockSmtpClient) -> (TestEnv, Arc<MockImapClient>) {
    let imap = Arc::new(MockImapClient::new());
    let t = TestEnv::builder("answered-alice@example.com").smtp_host().imap(imap.clone()).smtp(Arc::new(smtp)).build();
    crate::shared_mailbox::names::note_owner(TEAM_OWNER, TEAM_ID, "Team");
    originals(&t);
    (t, imap)
}

fn stores(imap: &MockImapClient) -> Vec<(String, Vec<u32>, Vec<String>, bool)> {
    let mut s = imap.flag_changes.lock().unwrap().clone();
    s.sort();
    s
}

/// The folders announced as `FlagsChanged` until `n` have come (the send
/// route marks in a task of its own, after answering).
async fn announced(events: &mut tokio::sync::broadcast::Receiver<MailEvent>, n: usize) -> Vec<String> {
    let mut folders = Vec::new();
    while folders.len() < n {
        match tokio::time::timeout(std::time::Duration::from_secs(5), events.recv()).await {
            Ok(Ok(MailEvent::FlagsChanged { folder })) => folders.push(folder),
            Ok(Ok(_)) => {}
            other => panic!("expected FlagsChanged, got {other:?}"),
        }
    }
    folders.sort();
    folders
}

async fn mark(t: &TestEnv, imap: &MockImapClient, shared: Option<i64>, in_reply_to: Option<&str>, forwarded: Option<&str>) -> Vec<String> {
    let creds = crate::imap::client::ImapCredentials { host: "imap.example.com".into(), port: 993, tls: true, email: "answered-alice@example.com".into(), password: "x".into() };
    let mut folders = original::mark(imap, &t.services.db_pool_manager, &t.hash, &creds, shared, original::originals(in_reply_to, forwarded)).await;
    folders.sort();
    folders
}

#[tokio::test]
async fn a_reply_marks_the_users_own_copies_answered_after_it_went() {
    let (t, imap) = env(MockSmtpClient::new());
    let mut events = t.services.event_bus.subscribe(&t.hash).await;
    let body = json!({ "to": ["bob@example.com"], "subject": "Re: Offer", "text_body": "Yes", "in_reply_to": "<orig@example.com>", "references": "<orig@example.com>" });
    let (status, json) = t.json("POST", "/api/messages/send", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{json}");

    assert_eq!(announced(&mut events, 2).await, ["Archive", "INBOX"], "open views show it without a reload");
    assert_eq!(stores(&imap), vec![
        ("Archive".to_string(), vec![7], vec![ANSWERED.to_string()], true),
        ("INBOX".to_string(), vec![1], vec![ANSWERED.to_string()], true),
    ]);
    assert_eq!(flags_of(&t, "INBOX", 1), "\\Seen,\\Answered");
    assert_eq!(flags_of(&t, "Archive", 7), "\\Seen,\\Answered");
    // A private reply is no answer for the team, nor for folders another
    // owner or a Stalwart group shares.
    for (folder, uid) in [(TEAM_INBOX, 3), ("shared/bob@example.com/Projects", 4), ("Shared Folders/family@example.com/INBOX", 5), ("INBOX", 2)] {
        assert_eq!(flags_of(&t, folder, uid), "\\Seen", "{folder}");
    }

    // Answered again: already marked, nothing more to store.
    assert!(mark(&t, &imap, None, Some("<orig@example.com>"), None).await.is_empty());
    assert_eq!(imap.flag_changes.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_forward_marks_what_it_forwards_forwarded() {
    let (t, imap) = env(MockSmtpClient::new());
    let mut events = t.services.event_bus.subscribe(&t.hash).await;
    let body = json!({ "to": ["carol@example.com"], "subject": "Fwd: Offer", "text_body": "FYI", "forwarded": "<orig@example.com>" });
    let (status, json) = t.json("POST", "/api/messages/send", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(announced(&mut events, 2).await, ["Archive", "INBOX"]);
    assert_eq!(flags_of(&t, "INBOX", 1), "\\Seen,$Forwarded");
    assert_eq!(flags_of(&t, "Archive", 7), "\\Seen,$Forwarded");
    assert!(stores(&imap).iter().all(|(_, _, flags, add)| flags == &[FORWARDED] && *add));
}

#[tokio::test]
async fn a_send_as_a_shared_mailbox_marks_only_that_mailbox() {
    let (t, imap) = env(MockSmtpClient::new());
    assert_eq!(mark(&t, &imap, Some(TEAM_ID), Some("<orig@example.com>"), None).await, [TEAM_INBOX]);
    assert_eq!(flags_of(&t, TEAM_INBOX, 3), "\\Seen,\\Answered");
    for (folder, uid) in [("INBOX", 1), ("Archive", 7), ("shared/bob@example.com/Projects", 4)] {
        assert_eq!(flags_of(&t, folder, uid), "\\Seen", "{folder}");
    }
    // A mailbox Rave does not know (any more): nothing.
    assert!(mark(&t, &imap, Some(TEAM_ID + 1), Some("<orig@example.com>"), None).await.is_empty());
}

#[tokio::test]
async fn a_new_message_or_an_unknown_original_marks_nothing() {
    let (t, imap) = env(MockSmtpClient::new());
    assert!(mark(&t, &imap, None, None, None).await.is_empty());
    assert!(mark(&t, &imap, None, Some("<not-here@example.com>"), None).await.is_empty());
    assert!(imap.flag_changes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_store_the_server_refuses_leaves_the_send_sent_and_the_cache_as_it_was() {
    let (t, imap) = env(MockSmtpClient::new());
    imap.refuse_stores_in("INBOX");
    let mut events = t.services.event_bus.subscribe(&t.hash).await;
    let body = json!({ "to": ["bob@example.com"], "subject": "Re: Offer", "text_body": "Yes", "in_reply_to": "<orig@example.com>" });
    let (status, json) = t.json("POST", "/api/messages/send", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(announced(&mut events, 1).await, ["Archive"], "only the folder that took it");
    assert_eq!(flags_of(&t, "INBOX", 1), "\\Seen");
    assert_eq!(flags_of(&t, "Archive", 7), "\\Seen,\\Answered");
}

#[tokio::test]
async fn a_message_id_on_many_messages_marks_only_so_many() {
    let (t, imap) = env(MockSmtpClient::new());
    let conn = t.db();
    for uid in 100..100 + 2 * MAX_COPIES as u32 {
        crate::db::messages::upsert_message(&conn, "Archive", uid, UpsertMessageParams { message_id: Some("<reused@example.com>"), in_reply_to: None, references_header: None, subject: "Newsletter", from_address: "news@example.com", from_name: "", to_json: "[]", cc_json: "[]", date: "2026-12-01", date_epoch: 0, flags_csv: "", size: 0, has_attachments: false, snippet: "", reaction: None })
            .unwrap();
    }
    drop(conn);
    mark(&t, &imap, None, Some("<reused@example.com>"), None).await;
    let marked: usize = stores(&imap).iter().map(|(_, uids, _, _)| uids.len()).sum();
    assert_eq!(marked, MAX_COPIES);
    let cached: i64 = t.db().query_row("SELECT COUNT(*) FROM messages WHERE message_id = '<reused@example.com>' AND flags LIKE '%Answered%'", [], |r| r.get(0)).unwrap();
    assert_eq!(cached, MAX_COPIES as i64);
}

#[tokio::test]
async fn a_reply_the_server_refused_marks_nothing() {
    let (t, imap) = env(MockSmtpClient::new().with_error(SmtpError::Rejected("550 mailbox unavailable".into())));
    let body = json!({ "to": ["bob@example.com"], "subject": "Re: Offer", "text_body": "Yes", "in_reply_to": "<orig@example.com>" });
    let (status, _) = t.json("POST", "/api/messages/send", Some(body)).await;
    assert_ne!(status, StatusCode::OK);
    assert!(imap.flag_changes.lock().unwrap().is_empty());
    assert_eq!(flags_of(&t, "INBOX", 1), "\\Seen");
}
