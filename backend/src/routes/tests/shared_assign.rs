//! A shared mailbox's conversations among its members (board #262,
//! `routes::shared_conversations`, `shared_mailbox::assign` and
//! `::presence`): two members who can edit (alice, bob), one who only
//! reads (carol) and a user who is no member (dave), each with their own
//! copy of the mailbox's Inbox.

use super::*;
use crate::db::shared_mailboxes::{self as store, Role};
use crate::realtime::events::MailEvent;
use crate::shared_mailbox::names;
use serde_json::{Value, json};

const ALICE: &str = "alice@example.com";
const BOB: &str = "bob@example.com";
const CAROL: &str = "carol@example.com";
const DAVE: &str = "dave@example.com";

type Auth = (String, String, String);

struct Env {
    t: TestEnv,
    id: i64,
    owner: String,
    folder: String,
    bob: (Auth, String),
    carol: (Auth, String),
    dave: (Auth, String),
}

impl Env {
    /// The folder's id in `auth`'s session.
    fn fid(&self, auth: &Auth) -> String {
        crate::folder_cipher::FolderCipher::from_session_token(&auth.2).encrypt(&self.folder).to_string()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        crate::shared_mailbox::assign::forget_mailbox(self.id);
        names::forget_owner(&self.owner);
    }
}

/// The Inbox in a member's copy: two conversations (1 + its reply 2, and 3).
fn seed(conn: &rusqlite::Connection, folder: &str) {
    crate::db::folders::upsert_folder(conn, UpsertFolderParams { name: folder, delimiter: None, parent: None, flags_csv: "", is_subscribed: true, total_count: 3, unread_count: 0, uid_validity: 1, highest_modseq: 0 }).unwrap();
    let rows: [(u32, &str, Option<&str>, &str); 3] = [
        (1, "<order-1@example.com>", None, "Order 1"),
        (2, "<order-1-re@example.com>", Some("<order-1@example.com>"), "Re: Order 1"),
        (3, "<invoice-7@example.com>", None, "Invoice 7"),
    ];
    for (uid, mid, irt, subject) in rows {
        crate::db::messages::upsert_message(conn, folder, uid, UpsertMessageParams { message_id: Some(mid), in_reply_to: irt, references_header: irt, subject, from_address: "customer@example.com", from_name: "Customer", to_json: "[]", cc_json: "[]", date: "2024-01-01", date_epoch: i64::from(uid) * 100, flags_csv: "\\Seen", size: 1, has_attachments: false, snippet: "", reaction: None })
            .unwrap();
    }
}

/// The mailbox `owner` (id unique per test: the owners are process-wide).
async fn env(owner: &str, id: i64) -> Env {
    let t = TestEnv::builder(ALICE).build();
    let bob = t.add_user(BOB);
    let carol = t.add_user(CAROL);
    let dave = t.add_user(DAVE);
    let o = owner.to_string();
    crate::db::server::with_server_db(&t.services.server_db, move |c| {
        let made = store::create(c, &o, &crate::auth::user_data::hash_email(&o), "Support", b"sealed", 1, "admin@example.com").map_err(|e| e.to_string())?;
        c.execute("UPDATE shared_mailboxes SET id = ?2 WHERE id = ?1", rusqlite::params![made, id]).map_err(|e| e.to_string())?;
        for (login, role) in [(ALICE, Role::Send), (BOB, Role::Send), (CAROL, Role::Read)] {
            store::set_member(c, id, login, role, 2, "admin@example.com").map_err(|e| e.to_string())?;
        }
        Ok::<_, String>(())
    })
    .await
    .unwrap();
    names::note_owner(owner, id, "Support");
    for (login, role) in [(ALICE, Role::Send), (BOB, Role::Send), (CAROL, Role::Read)] {
        names::note_member(owner, login, Some(role));
    }
    let folder = format!("shared/{owner}");
    for hash in [&t.hash, &bob.1, &carol.1, &dave.1] {
        seed(&test_open_db(&t.data, hash), &folder);
    }
    Env { t, id, owner: owner.to_string(), folder, bob, carol, dave }
}

/// The uids of a list of the folder (`extra`: its filters).
async fn listed(e: &Env, auth: &Auth, extra: &str) -> Vec<u64> {
    let (status, json) = e.t.json_as(auth, "GET", &format!("/api/folders/{}/messages?per_page=50{extra}", e.fid(auth)), None).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    json["messages"].as_array().unwrap().iter().map(|m| m["uid"].as_u64().unwrap()).collect()
}

async fn assign(e: &Env, auth: &Auth, uids: &[u32], assignee: Option<&str>) -> (StatusCode, Value) {
    e.t.json_as(auth, "POST", "/api/shared-mailboxes/assign", Some(json!({ "folder_id": e.fid(auth), "uids": uids, "assignee": assignee }))).await
}

/// The next SharedConversations or SharedPresence event in `rx` (others skipped).
async fn next_shared(rx: &mut tokio::sync::broadcast::Receiver<MailEvent>) -> MailEvent {
    loop {
        let ev = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv()).await.expect("an event").expect("open");
        if matches!(ev, MailEvent::SharedConversations { .. } | MailEvent::SharedPresence { .. }) {
            return ev;
        }
    }
}

#[tokio::test]
async fn a_member_assigns_a_conversation_and_everyone_sees_it() {
    let e = env("assign-basic@example.com", 926_201).await;
    let mut alice_rx = e.t.services.event_bus.subscribe(&e.t.hash).await;
    let mut carol_rx = e.t.services.event_bus.subscribe(&e.carol.1).await;

    // Bob gives alice the order (its reply's row stands for the conversation).
    let (status, json) = assign(&e, &e.bob.0, &[2], Some("Alice@Example.com")).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["threads"], json!(["<order-1@example.com>"]));
    assert_eq!(json["assignee"], ALICE);

    // Alice is told, with the notice; carol only that it changed.
    match next_shared(&mut alice_rx).await {
        MailEvent::SharedConversations { mailbox_id, threads, assigned: Some(n) } => {
            assert_eq!((mailbox_id, threads), (e.id, vec!["<order-1@example.com>".to_string()]));
            assert_eq!((n.by.as_str(), n.subject.as_str(), n.folder.as_str(), n.uid, n.count), (BOB, "Re: Order 1", e.folder.as_str(), 2, 1));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(next_shared(&mut carol_rx).await, MailEvent::SharedConversations { assigned: None, .. }));

    // Everyone's lists: Assigned to me (alice's and bob's), Unassigned.
    assert_eq!(listed(&e, &e.t.auth, "&assigned=me").await, [2]);
    assert_eq!(listed(&e, &e.t.auth, "&assigned=me&threads=false").await, [2, 1]);
    assert!(listed(&e, &e.bob.0, "&assigned=me").await.is_empty());
    assert_eq!(listed(&e, &e.carol.0, "&assigned=none").await, [3]);
    assert_eq!(listed(&e, &e.carol.0, "").await, [3, 2]);
    let (status, json) = e.t.json_as(&e.t.auth, "GET", &format!("/api/folders/{}/messages?assigned=someone", e.fid(&e.t.auth)), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");
    // Outside a shared mailbox the filter changes nothing.
    let inbox = crate::folder_cipher::FolderCipher::from_session_token(&e.t.auth.2).encrypt("INBOX");
    let (status, _) = e.t.json("GET", &format!("/api/folders/{inbox}/messages?assigned=me"), None).await;
    assert_ne!(status, StatusCode::BAD_REQUEST);

    // The conversations as the reading pane asks: who it is assigned to.
    let (status, json) = e.t.json_as(&e.carol.0, "POST", &format!("/api/shared-mailboxes/{}/conversations", e.id), Some(json!({ "threads": ["<order-1@example.com>", "<invoice-7@example.com>"] }))).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let convs = json["conversations"].as_array().unwrap();
    assert_eq!(convs.len(), 1, "only those with an assignment or answer: {json}");
    assert_eq!(convs[0]["assigned"]["assignee"], ALICE);
    assert_eq!(convs[0]["assigned"]["assigned_by"], BOB);

    // The reading pane asks by the open message: its thread key comes back.
    let body = json!({ "folder_id": e.fid(&e.carol.0), "uids": [2, 99] });
    let (status, json) = e.t.json_as(&e.carol.0, "POST", &format!("/api/shared-mailboxes/{}/conversations", e.id), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["rows"], json!([{ "uid": 2, "thread": "<order-1@example.com>" }]));
    assert_eq!(json["conversations"][0]["assigned"]["assignee"], ALICE);
    // Not a folder of this mailbox.
    let inbox = crate::folder_cipher::FolderCipher::from_session_token(&e.carol.0.2).encrypt("INBOX");
    let (status, _) = e.t.json_as(&e.carol.0, "POST", &format!("/api/shared-mailboxes/{}/conversations", e.id), Some(json!({ "folder_id": inbox.to_string(), "uids": [1] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Alice takes it herself, then hands it back to nobody (no notice to herself).
    assert_eq!(assign(&e, &e.t.auth, &[1], Some(ALICE)).await.0, StatusCode::OK);
    assert!(matches!(next_shared(&mut alice_rx).await, MailEvent::SharedConversations { assigned: None, .. }));
    let (status, json) = assign(&e, &e.t.auth, &[1, 3], None).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["assignee"], Value::Null);
    assert_eq!(listed(&e, &e.t.auth, "&assigned=none").await, [3, 2]);

    // Kept in the server database: loaded again at start.
    let all = crate::db::server::with_server_db(&e.t.services.server_db, |c| crate::db::shared_assignments::all(c).map_err(|e| e.to_string())).await.unwrap();
    assert!(all.iter().all(|a| a.mailbox_id != e.id));
}

#[tokio::test]
async fn only_editors_assign_and_only_to_editors() {
    let e = env("assign-rights@example.com", 926_202).await;
    // Carol only reads.
    let (status, json) = assign(&e, &e.carol.0, &[1], Some(CAROL)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{json}");
    assert_eq!(json["error"]["code"], crate::error::codes::SHARED_MAILBOX_READ_ONLY);
    // To someone who only reads, or no member: refused.
    for who in [CAROL, DAVE, "nobody@example.com"] {
        let (status, json) = assign(&e, &e.bob.0, &[1], Some(who)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{who}: {json}");
        assert_eq!(json["error"]["code"], crate::error::codes::SHARED_MAILBOX_ASSIGNEE);
    }
    // Dave is no member: the folder is not there for him.
    let (status, _) = assign(&e, &e.dave.0, &[1], Some(ALICE)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The user's own folders have no assignments.
    let inbox = crate::folder_cipher::FolderCipher::from_session_token(&e.bob.0.2).encrypt("INBOX");
    let (status, json) = e.t.json_as(&e.bob.0, "POST", "/api/shared-mailboxes/assign", Some(json!({ "folder_id": inbox.to_string(), "uids": [1], "assignee": BOB }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");
    assert_eq!(json["error"]["code"], crate::error::codes::SHARED_MAILBOX_ONLY);
    // Nothing given.
    assert_eq!(assign(&e, &e.bob.0, &[], Some(BOB)).await.0, StatusCode::BAD_REQUEST);
    assert!(crate::shared_mailbox::assign::assigned(e.id, &["<order-1@example.com>".into()]).is_empty(), "nothing was assigned");
}

#[tokio::test]
async fn members_see_each_other_here_and_nobody_else_does() {
    let e = env("assign-members@example.com", 926_203).await;
    let (status, json) = e.t.json_as(&e.carol.0, "GET", &format!("/api/shared-mailboxes/{}/members", e.id), None).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let members: Vec<(String, String)> = json["members"].as_array().unwrap().iter().map(|m| (m["login"].as_str().unwrap().into(), m["role"].as_str().unwrap().into())).collect();
    assert_eq!(members, [(ALICE.into(), "send".into()), (BOB.into(), "send".into()), (CAROL.into(), "read".into())]);
    let id = e.id;
    for (method, uri, body) in [
        ("GET", format!("/api/shared-mailboxes/{id}/members"), None),
        ("POST", format!("/api/shared-mailboxes/{id}/conversations"), Some(json!({ "threads": ["<order-1@example.com>"] }))),
        ("GET", format!("/api/shared-mailboxes/{id}/presence"), None),
        ("POST", format!("/api/shared-mailboxes/{id}/presence"), Some(json!({ "client": "tab1", "thread": "<order-1@example.com>", "state": "viewing" }))),
        ("POST", format!("/api/shared-mailboxes/{id}/presence/leave"), Some(json!({ "client": "tab1" }))),
        ("GET", "/api/shared-mailboxes/999999/members".to_string(), None),
    ] {
        let (status, json) = e.t.json_as(&e.dave.0, method, &uri, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {json}");
    }
}

#[tokio::test]
async fn presence_is_told_to_the_members_and_goes_with_the_window() {
    let e = env("assign-presence@example.com", 926_204).await;
    let mut alice_rx = e.t.services.event_bus.subscribe(&e.t.hash).await;
    let uri = format!("/api/shared-mailboxes/{}/presence", e.id);
    // Bob opens the order, then starts a reply in the same window.
    let (status, json) = e.t.json_as(&e.bob.0, "POST", &uri, Some(json!({ "client": "w1", "thread": "<order-1@example.com>", "state": "viewing" }))).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["heartbeat_secs"], crate::shared_mailbox::presence::HEARTBEAT_SECS);
    match next_shared(&mut alice_rx).await {
        MailEvent::SharedPresence { mailbox_id, people } => {
            assert_eq!(mailbox_id, e.id);
            assert_eq!(people.len(), 1);
            assert_eq!((people[0].login.as_str(), people[0].state), (BOB, crate::shared_mailbox::presence::State::Viewing));
        }
        other => panic!("{other:?}"),
    }
    e.t.json_as(&e.bob.0, "POST", &uri, Some(json!({ "client": "w1", "thread": "<order-1@example.com>", "state": "replying" }))).await;
    assert!(matches!(next_shared(&mut alice_rx).await, MailEvent::SharedPresence { people, .. } if people[0].state == crate::shared_mailbox::presence::State::Replying));
    // Carol (who only reads) may say she reads it; everyone sees both.
    let (status, json) = e.t.json_as(&e.carol.0, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["people"].as_array().unwrap().len(), 1);
    // Bad input.
    for body in [json!({ "client": "a b", "thread": "<x@example.com>", "state": "viewing" }), json!({ "client": "w1", "thread": "", "state": "viewing" })] {
        assert_eq!(e.t.json_as(&e.bob.0, "POST", &uri, Some(body)).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(e.t.json_as(&e.bob.0, "POST", &uri, Some(json!({ "client": "w1", "thread": "<x@example.com>", "state": "typing" }))).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    // The window closes: gone, and told.
    let (status, json) = e.t.json_as(&e.bob.0, "POST", &format!("{uri}/leave"), Some(json!({ "client": "w1" }))).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["people"], json!([]));
    assert!(matches!(next_shared(&mut alice_rx).await, MailEvent::SharedPresence { people, .. } if people.is_empty()));
}

#[tokio::test]
async fn a_reply_from_rave_is_answered_by_its_member_and_a_removed_member_loses_theirs() {
    let e = env("assign-answer@example.com", 926_205).await;
    assert_eq!(assign(&e, &e.bob.0, &[3], Some(ALICE)).await.0, StatusCode::OK);
    let mock = Arc::new(MockImapClient::new());
    let creds = crate::imap::client::ImapCredentials { host: "imap.example.com".into(), port: 993, tls: true, email: ALICE.into(), password: "x".into() };
    // Alice answers the order's reply (References: the order).
    crate::shared_mailbox::assign::record_answer(
        &e.t.services.server_db,
        &e.t.services.db_pool_manager,
        &e.t.services.event_bus,
        mock.as_ref(),
        &creds,
        crate::shared_mailbox::assign::SentReply {
            user_hash: &e.t.hash,
            mailbox_id: e.id,
            member: ALICE,
            in_reply_to: Some("<order-1-re@example.com>"),
            references: Some("<order-1@example.com> <order-1-re@example.com>"),
            agent: None,
        },
    )
    .await;
    // Not a reply: nothing.
    crate::shared_mailbox::assign::record_answer(&e.t.services.server_db, &e.t.services.db_pool_manager, &e.t.services.event_bus, mock.as_ref(), &creds, crate::shared_mailbox::assign::SentReply { user_hash: &e.t.hash, mailbox_id: e.id, member: BOB, in_reply_to: None, references: None, agent: None }).await;
    let (_, json) = e.t.json_as(&e.carol.0, "POST", &format!("/api/shared-mailboxes/{}/conversations", e.id), Some(json!({ "threads": ["<order-1@example.com>", "<invoice-7@example.com>"] }))).await;
    let convs = json["conversations"].as_array().unwrap();
    let order = convs.iter().find(|c| c["thread"] == "<order-1@example.com>").expect("answered");
    assert_eq!(order["answers"][0]["member"], ALICE);
    assert_eq!(order["answers"][0]["in_reply_to"], "<order-1-re@example.com>");
    assert!(order.get("assigned").is_none());
    assert_eq!(convs.iter().find(|c| c["thread"] == "<invoice-7@example.com>").unwrap()["assigned"]["assignee"], ALICE);

    // Alice leaves the mailbox: what she was assigned goes to nobody; her answers stay.
    crate::shared_mailbox::assign::forget_assignee(&e.t.services.server_db, &e.t.services.event_bus, e.id, ALICE).await;
    let (_, json) = e.t.json_as(&e.bob.0, "POST", &format!("/api/shared-mailboxes/{}/conversations", e.id), Some(json!({ "threads": ["<order-1@example.com>", "<invoice-7@example.com>"] }))).await;
    let convs = json["conversations"].as_array().unwrap();
    assert_eq!(convs.len(), 1, "{json}");
    assert_eq!(convs[0]["answers"][0]["member"], ALICE);
}
