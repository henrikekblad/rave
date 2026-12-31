//! A reply sent marks the message it answers `\Answered`, a forward the
//! message it forwards `$Forwarded`, on the server and in Rave's cache
//! (`send::original`, board #325). The Outbox's sends (undo delay, Send later) are
//! tested with its worker (`realtime::outbox_worker`).

use super::*;
use crate::realtime::events::MailEvent;
use serde_json::json;

/// The original in INBOX (UID 1) and a copy of it in Archive (UID 7), and
/// another message (INBOX UID 2).
fn originals(t: &TestEnv) {
    let conn = t.db();
    for folder in ["INBOX", "Archive"] {
        crate::db::folders::upsert_folder(&conn, UpsertFolderParams { name: folder, delimiter: None, parent: None, flags_csv: "", is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 0, highest_modseq: 0 })
            .unwrap();
    }
    for (folder, uid, mid) in [("INBOX", 1, "<orig@example.com>"), ("Archive", 7, "<orig@example.com>"), ("INBOX", 2, "<other@example.com>")] {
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
    originals(&t);
    (t, imap)
}

#[tokio::test]
async fn a_reply_marks_every_copy_of_what_it_answers_answered() {
    let (t, imap) = env(MockSmtpClient::new());
    let mut events = t.services.event_bus.subscribe(&t.hash).await;
    let body = json!({ "to": ["bob@example.com"], "subject": "Re: Offer", "text_body": "Yes", "in_reply_to": "<orig@example.com>", "references": "<orig@example.com>" });
    let (status, json) = t.json("POST", "/api/messages/send", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{json}");

    let mut stores = imap.flag_changes.lock().unwrap().clone();
    stores.sort();
    assert_eq!(stores, vec![
        ("Archive".to_string(), vec![7], vec!["\\Answered".to_string()], true),
        ("INBOX".to_string(), vec![1], vec!["\\Answered".to_string()], true),
    ]);
    assert_eq!(flags_of(&t, "INBOX", 1), "\\Seen,\\Answered");
    assert_eq!(flags_of(&t, "Archive", 7), "\\Seen,\\Answered");
    assert_eq!(flags_of(&t, "INBOX", 2), "\\Seen", "another message is left alone");
    let mut announced = Vec::new();
    while let Ok(e) = events.try_recv() {
        if let MailEvent::FlagsChanged { folder } = e {
            announced.push(folder);
        }
    }
    announced.sort();
    assert_eq!(announced, ["Archive", "INBOX"], "open views show it without a reload");

    // Answered again: already marked, nothing more to store.
    let body = json!({ "to": ["bob@example.com"], "subject": "Re: Offer", "text_body": "And", "in_reply_to": "<orig@example.com>" });
    assert_eq!(t.json("POST", "/api/messages/send", Some(body)).await.0, StatusCode::OK);
    assert_eq!(imap.flag_changes.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_forward_marks_what_it_forwards_forwarded() {
    let (t, imap) = env(MockSmtpClient::new());
    let body = json!({ "to": ["carol@example.com"], "subject": "Fwd: Offer", "text_body": "FYI", "forwarded": "<orig@example.com>" });
    let (status, json) = t.json("POST", "/api/messages/send", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(flags_of(&t, "INBOX", 1), "\\Seen,$Forwarded");
    assert_eq!(flags_of(&t, "Archive", 7), "\\Seen,$Forwarded");
    assert!(imap.flag_changes.lock().unwrap().iter().all(|(_, _, flags, add)| flags == &["$Forwarded"] && *add));
}

#[tokio::test]
async fn a_new_message_or_an_unknown_original_marks_nothing() {
    let (t, imap) = env(MockSmtpClient::new());
    for body in [
        json!({ "to": ["bob@example.com"], "subject": "Hello", "text_body": "Hi" }),
        json!({ "to": ["bob@example.com"], "subject": "Re: Old", "text_body": "Hi", "in_reply_to": "<not-here@example.com>" }),
    ] {
        assert_eq!(t.json("POST", "/api/messages/send", Some(body)).await.0, StatusCode::OK);
    }
    assert!(imap.flag_changes.lock().unwrap().is_empty());
    assert_eq!(flags_of(&t, "INBOX", 1), "\\Seen");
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
