//! A notification's buttons (`routes::push_actions`, #170) through the
//! router: Mark as read, Archive and Delete on mail named by folder and
//! UIDs, and the app's quick reply.

use super::*;

fn folder(conn: &rusqlite::Connection, name: &str, flags: &str) {
    crate::db::folders::upsert_folder(
        conn,
        UpsertFolderParams { name, delimiter: Some("/"), parent: None, flags_csv: flags, is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 1, highest_modseq: 0 },
    )
    .unwrap();
}

fn count(data_dir: &TempDir, user_hash: &str, sql: &str) -> i64 {
    test_open_db(data_dir.path().to_str().unwrap(), user_hash).query_row(sql, [], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn mark_as_read_takes_the_folder_by_name() {
    let data_dir = TempDir::new().unwrap();
    let (app, _, b, a, t, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (b.as_str(), a.as_str(), t.as_str());
    let (status, json) = post_json(app.clone(), "/api/push/actions/mail", r#"{"action":"read","folder":"INBOX","uids":[2,1]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(count(&data_dir, &user_hash, "SELECT COUNT(*) FROM messages WHERE folder = 'INBOX' AND flags LIKE '%\\Seen%'"), 2);

    let (status, _) = post_json(app.clone(), "/api/push/actions/mail", r#"{"action":"read","folder":"INBOX","uids":[]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "no mail");
    let many: Vec<u32> = (1..=101).collect();
    let body = serde_json::json!({ "action": "read", "folder": "INBOX", "uids": many }).to_string();
    let (status, _) = post_json(app.clone(), "/api/push/actions/mail", body, auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "too many");
    let (status, _) = post_json(app, "/api/push/actions/mail", r#"{"action":"forget","folder":"INBOX","uids":[1]}"#.into(), auth).await;
    assert!(status.is_client_error(), "unknown action");
}

#[tokio::test]
async fn archive_moves_to_the_archive_folder_and_leaves_archived_mail() {
    let data_dir = TempDir::new().unwrap();
    let (app, _, b, a, t, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (b.as_str(), a.as_str(), t.as_str());
    let (status, _) = post_json(app.clone(), "/api/push/actions/mail", r#"{"action":"archive","folder":"INBOX","uids":[1]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no archive folder yet");

    folder(&test_open_db(data_dir.path().to_str().unwrap(), &user_hash), "Saved", "\\Archive");
    let (status, json) = post_json(app.clone(), "/api/push/actions/mail", r#"{"action":"archive","folder":"INBOX","uids":[1]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["failed_uids"], serde_json::json!([]));
    assert_eq!(count(&data_dir, &user_hash, "SELECT COUNT(*) FROM messages WHERE folder = 'INBOX'"), 1, "uid 2 stays");

    let (status, json) = post_json(app, "/api/push/actions/mail", r#"{"action":"archive","folder":"Saved","uids":[5]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["done"], 0, "in the archive already");
}

/// Gmail (issue #287): no archive folder, so Archive files the mail in All
/// Mail (`\All`), which on Gmail only drops the Inbox label. Another
/// server's `\All` (Dovecot's virtual plugin) refuses moves: no archive.
#[tokio::test]
async fn on_gmail_archive_moves_to_all_mail() {
    let data_dir = TempDir::new().unwrap();
    let (app, _, b, a, t, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (b.as_str(), a.as_str(), t.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    folder(&conn, "[Gmail]/All Mail", "\\All,\\HasNoChildren");
    folder(&conn, "[Gmail]/Trash", "\\HasNoChildren,\\Trash");
    // A server without X-GM-EXT-1 (Dovecot's virtual \All): no archive.
    crate::db::folders::set_all_mail_takes_moves(&conn, false).unwrap();
    let (status, _) = post_json(app.clone(), "/api/push/actions/mail", r#"{"action":"archive","folder":"INBOX","uids":[1]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "not Gmail: no archive");

    crate::db::folders::set_all_mail_takes_moves(&conn, true).unwrap();
    let (status, json) = post_json(app.clone(), "/api/push/actions/mail", r#"{"action":"archive","folder":"INBOX","uids":[1]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["failed_uids"], serde_json::json!([]));
    assert_eq!(count(&data_dir, &user_hash, "SELECT COUNT(*) FROM messages WHERE folder = 'INBOX'"), 1, "uid 2 stays");

    let (status, json) = post_json(app, "/api/push/actions/mail", r#"{"action":"archive","folder":"[Gmail]/All Mail","uids":[5]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["done"], 0, "in the archive already");
}

#[tokio::test]
async fn delete_moves_to_the_trash_and_never_deletes_for_good() {
    let data_dir = TempDir::new().unwrap();
    let (app, _, b, a, t, user_hash) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (b.as_str(), a.as_str(), t.as_str());
    folder(&test_open_db(data_dir.path().to_str().unwrap(), &user_hash), "Deleted", "\\Trash");
    let (status, json) = post_json(app.clone(), "/api/push/actions/mail", r#"{"action":"trash","folder":"INBOX","uids":[1,2]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(count(&data_dir, &user_hash, "SELECT COUNT(*) FROM messages WHERE folder = 'INBOX'"), 0);

    let (status, _) = post_json(app, "/api/push/actions/mail", r#"{"action":"trash","folder":"Deleted","uids":[1]}"#.into(), auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "already in the trash: no permanent delete");
}

/// A shared mailbox alice may change, with its mail in its Inbox and her
/// own Archive and Trash next to it.
fn shared_env(owner: &str, id: i64, data_dir: &TempDir) -> (axum::Router, String, String, String, String) {
    use crate::db::shared_mailboxes::Role;
    crate::shared_mailbox::names::note_owner(owner, id, "Team");
    crate::shared_mailbox::names::note_member(owner, "alice@example.com", Some(Role::Send));
    let inbox = format!("shared/{owner}");
    let (app, _, b, a, t, user_hash) = setup_bulk_test_messages(data_dir, &inbox);
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    folder(&conn, "Archive", "\\Archive");
    folder(&conn, "Trash", "\\Trash");
    (app, b, a, t, user_hash)
}

#[tokio::test]
async fn a_shared_mailboxs_mail_goes_to_its_own_archive_and_trash() {
    let owner = "push-team@example.com";
    let data_dir = TempDir::new().unwrap();
    let (app, b, a, t, user_hash) = shared_env(owner, 9701, &data_dir);
    let auth = (b.as_str(), a.as_str(), t.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    folder(&conn, &format!("shared/{owner}/Archive"), "");
    folder(&conn, &format!("shared/{owner}/Trash"), "");
    drop(conn);

    let body = serde_json::json!({ "action": "archive", "folder": format!("shared/{owner}"), "uids": [1] }).to_string();
    let (status, json) = post_json(app.clone(), "/api/push/actions/mail", body, auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let body = serde_json::json!({ "action": "trash", "folder": format!("shared/{owner}"), "uids": [2] }).to_string();
    let (status, json) = post_json(app.clone(), "/api/push/actions/mail", body, auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(count(&data_dir, &user_hash, "SELECT COUNT(*) FROM messages WHERE folder IN ('Archive', 'Trash')"), 0, "not the member's own folders");
    assert_eq!(count(&data_dir, &user_hash, &format!("SELECT COUNT(*) FROM messages WHERE folder = 'shared/{owner}'")), 0);

    // In the shared mailbox's own trash already: refused, as for the own one.
    let body = serde_json::json!({ "action": "trash", "folder": format!("shared/{owner}/Trash"), "uids": [1] }).to_string();
    let (status, _) = post_json(app.clone(), "/api/push/actions/mail", body, auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let body = serde_json::json!({ "action": "archive", "folder": format!("shared/{owner}/Archive"), "uids": [1] }).to_string();
    let (status, json) = post_json(app, "/api/push/actions/mail", body, auth).await;
    assert_eq!((status, json["done"].as_i64()), (StatusCode::OK, Some(0)), "{json}");
}

#[tokio::test]
async fn a_shared_mailbox_without_an_archive_or_trash_refuses() {
    let owner = "push-bare@example.com";
    let data_dir = TempDir::new().unwrap();
    let (app, b, a, t, user_hash) = shared_env(owner, 9702, &data_dir);
    let auth = (b.as_str(), a.as_str(), t.as_str());
    for (action, detail) in [("archive", "archive"), ("trash", "trash")] {
        let body = serde_json::json!({ "action": action, "folder": format!("shared/{owner}"), "uids": [1] }).to_string();
        let (status, json) = post_json(app.clone(), "/api/push/actions/mail", body, auth).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{action}: {json}");
        assert_eq!(json["error"]["code"], crate::error::codes::SHARED_MAILBOX_NO_FOLDER, "{json}");
        assert_eq!(json["error"]["detail"], detail, "{json}");
    }
    assert_eq!(count(&data_dir, &user_hash, &format!("SELECT COUNT(*) FROM messages WHERE folder = 'shared/{owner}'")), 2, "nothing moved");
}

/// A Stalwart group (`Shared Folders/<group>`, board #327): Delete files
/// the mail in the group's own Deleted Items, not in the member's, so it
/// stays in the group; a group without one refuses.
#[tokio::test]
async fn a_server_shared_groups_mail_goes_to_its_own_trash() {
    let group = "Shared Folders/family@example.com";
    let inbox = format!("{group}/INBOX");
    let data_dir = TempDir::new().unwrap();
    let (app, _, b, a, t, user_hash) = setup_bulk_test_messages(&data_dir, &inbox);
    let auth = (b.as_str(), a.as_str(), t.as_str());
    let conn = test_open_db(data_dir.path().to_str().unwrap(), &user_hash);
    folder(&conn, "Deleted Items", "\\Trash");
    let ns = r#"{"personal":[{"prefix":"","delimiter":"/"}],"other_users":[{"prefix":"Shared Folders","delimiter":"/"}],"shared":[]}"#;
    crate::db::folders::set_namespaces_json(&conn, Some(ns)).unwrap();

    let body = serde_json::json!({ "action": "trash", "folder": inbox, "uids": [1] }).to_string();
    let (status, json) = post_json(app.clone(), "/api/push/actions/mail", body.clone(), auth).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no trash in the group: {json}");
    assert_eq!(json["error"]["code"], crate::error::codes::SHARED_MAILBOX_NO_FOLDER, "{json}");

    folder(&conn, &format!("{group}/Deleted Items"), "");
    let (status, json) = post_json(app, "/api/push/actions/mail", body, auth).await;
    assert_eq!((status, json["done"].as_i64()), (StatusCode::OK, Some(1)), "{json}");
    assert_eq!(count(&data_dir, &user_hash, "SELECT COUNT(*) FROM messages WHERE folder = 'Deleted Items'"), 0, "not the member's own trash");
    assert_eq!(count(&data_dir, &user_hash, &format!("SELECT COUNT(*) FROM messages WHERE folder = '{inbox}'")), 1);
}

#[tokio::test]
async fn mail_actions_need_a_session() {
    let data_dir = TempDir::new().unwrap();
    let (app, _, b, a, _, _) = setup_bulk_test_messages(&data_dir, "INBOX");
    let (status, _) = post_json(app, "/api/push/actions/mail", r#"{"action":"read","folder":"INBOX","uids":[1]}"#.into(), (&b, &a, "expired")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// A user with an identity for support@ and INBOX/1 from Bob to support@,
/// and an Outbox to queue in.
fn reply_env(raw_headers: &str) -> TestEnv {
    let mock = MockImapClient::new().with_bodies(vec![ImapMessageBody {
        uid: 1,
        text_plain: Some("Can you send the numbers?\nThanks".into()),
        text_html: None,
        attachments: vec![],
        raw_headers: raw_headers.into(),
        pgp_status: None,
    }]);
    let t = TestEnv::builder("alice@example.com").config(|c| c.smtp_host = Some("smtp.example.com".into())).imap(Arc::new(mock)).build();
    let conn = test_open_db(&t.data, &t.hash);
    folder(&conn, "INBOX", "");
    crate::db::messages::upsert_message(
        &conn,
        "INBOX",
        1,
        UpsertMessageParams {
            message_id: Some("<budget@example.com>"),
            in_reply_to: None,
            references_header: None,
            subject: "Budget 2027",
            from_address: "bob@example.com",
            from_name: "Bob Sender",
            to_json: r#"[{"name":"Support","address":"support@example.com"}]"#,
            cc_json: "[]",
            date: "2026-11-02T10:00:00Z",
            date_epoch: 1_793_000_000,
            flags_csv: "",
            size: 1000,
            has_attachments: false,
            snippet: "Can you send the numbers?",
            reaction: None,
        },
    )
    .unwrap();
    for (name, email, default) in [("Alice", "alice@example.com", true), ("Support Team", "support@example.com", false)] {
        let data = crate::db::identities::CreateIdentity { display_name: name.into(), email: email.into(), signature_html: String::new(), is_default: default };
        crate::db::identities::create_identity(&conn, &data).unwrap();
    }
    t
}

fn queued(t: &TestEnv) -> crate::db::outbox::OutboxEntry {
    let conn = test_open_db(&t.data, &t.hash);
    let id: String = conn.query_row("SELECT id FROM outbox", [], |r| r.get(0)).unwrap();
    crate::db::outbox::get(&conn, &id).unwrap().unwrap()
}

#[tokio::test]
async fn a_quick_reply_is_queued_as_the_webs_reply_would_be() {
    let t = reply_env("Message-ID: <budget@example.com>\r\nReferences: <older@example.com>\r\n");
    let app = create_router(t.services.clone());
    let auth = (t.auth.0.as_str(), t.auth.1.as_str(), t.auth.2.as_str());
    let body = r#"{"folder":"INBOX","uid":1,"text":"Here they are.\n"}"#.to_string();
    let (status, json) = post_json(app, "/api/push/actions/reply", body, auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert!(json["id"].is_string() && json["send_after"].is_string());

    let e = queued(&t);
    assert_eq!(e.to_addrs, vec!["Bob Sender <bob@example.com>".to_string()]);
    assert!(e.cc_addrs.is_empty());
    assert_eq!(e.subject, "Re: Budget 2027");
    assert_eq!(e.in_reply_to.as_deref(), Some("<budget@example.com>"));
    assert_eq!(e.references_hdr.as_deref(), Some("<older@example.com> <budget@example.com>"));
    let support = crate::db::identities::list_identities(&test_open_db(&t.data, &t.hash)).unwrap().into_iter().find(|i| i.email == "support@example.com").unwrap();
    assert_eq!(e.from_identity_id, Some(support.id), "from the address it was sent to");
    assert!(e.text_body.starts_with("Here they are.\n\nOn 2026-11-02 10:00, bob@example.com wrote:\n"), "{}", e.text_body);
    assert!(e.text_body.contains("> Can you send the numbers?\n> Thanks\n"), "{}", e.text_body);
}

#[tokio::test]
async fn a_quick_reply_goes_to_the_reply_to_address() {
    let t = reply_env("Message-ID: <budget@example.com>\r\nReply-To: Desk <desk@example.com>\r\n");
    let app = create_router(t.services.clone());
    let auth = (t.auth.0.as_str(), t.auth.1.as_str(), t.auth.2.as_str());
    let (status, json) = post_json(app, "/api/push/actions/reply", r#"{"folder":"INBOX","uid":1,"text":"Sure"}"#.into(), auth).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let e = queued(&t);
    assert_eq!(e.to_addrs, vec!["Desk <desk@example.com>".to_string()]);
    assert_eq!(e.references_hdr.as_deref(), Some("<budget@example.com>"));
}

#[tokio::test]
async fn a_quick_reply_to_another_domain_or_to_several_is_refused() {
    for headers in [
        // A forged From with someone else's Reply-To.
        "Message-ID: <budget@example.com>\r\nReply-To: Collector <collector@example.net>\r\n",
        "Message-ID: <budget@example.com>\r\nReply-To: desk@example.com, team@example.com\r\n",
    ] {
        let t = reply_env(headers);
        let app = create_router(t.services.clone());
        let auth = (t.auth.0.as_str(), t.auth.1.as_str(), t.auth.2.as_str());
        let (status, json) = post_json(app, "/api/push/actions/reply", r#"{"folder":"INBOX","uid":1,"text":"Sure"}"#.into(), auth).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{headers}: {json}");
        assert_eq!(json["error"]["code"], crate::error::codes::QUICK_REPLY_OPEN_IN_APP, "{json}");
        let n: i64 = test_open_db(&t.data, &t.hash).query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "nothing queued");
    }
}

#[tokio::test]
async fn an_empty_quick_reply_is_refused() {
    let t = reply_env("Message-ID: <budget@example.com>\r\n");
    let app = create_router(t.services.clone());
    let auth = (t.auth.0.as_str(), t.auth.1.as_str(), t.auth.2.as_str());
    let (status, _) = post_json(app.clone(), "/api/push/actions/reply", r#"{"folder":"INBOX","uid":1,"text":"  \n "}"#.into(), auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let long = "x".repeat(10_001);
    let body = serde_json::json!({ "folder": "INBOX", "uid": 1, "text": long }).to_string();
    let (status, _) = post_json(app, "/api/push/actions/reply", body, auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let conn = test_open_db(&t.data, &t.hash);
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn done_completes_the_task() {
    let data_dir = TempDir::new().unwrap();
    let (app, _, b, a, t, _) = setup_bulk_test_messages(&data_dir, "INBOX");
    let auth = (b.as_str(), a.as_str(), t.as_str());
    let (_, v) = send_json(app.clone(), "GET", "/api/tasks/lists", None, auth).await;
    let list = v["lists"][0]["id"].as_i64().unwrap();
    let body = serde_json::json!({ "list_id": list, "title": "Call the plumber" }).to_string();
    let (status, task) = send_json(app.clone(), "POST", "/api/tasks", Some(body), auth).await;
    assert_eq!(status, StatusCode::CREATED, "{task}");
    let id = task["id"].as_str().unwrap();

    let (status, done) = post_json(app.clone(), "/api/push/actions/task", serde_json::json!({ "id": id }).to_string(), auth).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["completed"], true);
    let (status, _) = post_json(app, "/api/push/actions/task", r#"{"id":"no-such-task"}"#.into(), auth).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
