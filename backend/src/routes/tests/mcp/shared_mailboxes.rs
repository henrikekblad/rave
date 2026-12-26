//! Shared mailboxes for AI agents (phase 2 of #122, `shared_mailbox::agents`):
//! every gate a token passes before it reaches a shared mailbox, reads or
//! changes it, writes or sends as it, and the mailbox's activity log.

use super::*;
use crate::db::shared_mailboxes::{self as store, Role};
use crate::shared_mailbox::names;

/// A shared mailbox in the server database and the member's data: its Inbox
/// (one message to it) and Archive, and the member's identity as it.
struct Mailbox {
    id: i64,
    owner: String,
    inbox: String,
    identity: i64,
}

/// `owner`'s mailbox (id `id`, unique per test: the owners Rave knows are
/// process-wide), the user a member with `role`; agents allowed or not; the
/// test token ticked on it or not.
async fn mailbox(e: &Env, owner: &str, id: i64, role: Role, allowed: bool, ticked: bool) -> Mailbox {
    let (o, token_id) = (owner.to_string(), token_id(&e.token));
    let owner_hash = crate::auth::user_data::hash_email(owner);
    crate::db::server::with_server_db(&e.server_db, move |c| {
        let made = store::create(c, &o, &owner_hash, "Team", b"sealed", 1, "admin@example.com").map_err(|e| e.to_string())?;
        c.execute("UPDATE shared_mailboxes SET id = ?2 WHERE id = ?1", rusqlite::params![made, id]).map_err(|e| e.to_string())?;
        store::set_member(c, id, LOGIN, role, 2, "admin@example.com").map_err(|e| e.to_string())?;
        store::set_agents_allowed(c, id, allowed).map_err(|e| e.to_string())?;
        if ticked {
            let mut ids = store::token_mailboxes(c, &token_id).map_err(|e| e.to_string())?;
            ids.push(id);
            store::set_token_mailboxes(c, &token_id, &ids).map_err(|e| e.to_string())?;
        }
        Ok::<_, String>(())
    })
    .await
    .unwrap();
    names::note_owner(owner, id, "Team");
    names::note_member(owner, LOGIN, Some(role));
    names::note_agents_allowed(owner, allowed);
    let inbox = format!("shared/{owner}");
    let to = format!(r#"[{{"name":null,"address":"{owner}"}}]"#);
    let identity = {
        let conn = e.db();
        folder(&conn, &inbox, "");
        folder(&conn, &format!("{inbox}/Archive"), "");
        message(&conn, &inbox, 1, "Team budget", "bob@example.com", &to, Some("<team-budget@example.com>"));
        crate::db::identities::ensure_shared_identity(&conn, id, owner, "Team").unwrap()
    };
    Mailbox { id, owner: owner.to_string(), inbox, identity }
}

fn token_id(token: &str) -> String {
    tokens::parse(token).unwrap().0.to_string()
}

async fn set_allowed(e: &Env, id: i64, owner: &str, allowed: bool) {
    crate::db::server::with_server_db(&e.server_db, move |c| store::set_agents_allowed(c, id, allowed).map_err(|e| e.to_string())).await.unwrap();
    names::note_agents_allowed(owner, allowed);
}

fn forget(m: &Mailbox) {
    names::note_agents_allowed(&m.owner, false);
    names::forget_owner(&m.owner);
}

/// The folder names list_folders gives.
async fn listed(e: &Env) -> Vec<Value> {
    let (err, text) = tool(e, "list_folders", json!({})).await;
    assert!(!err, "{text}");
    data_of(&text)["folders"].as_array().unwrap().clone()
}

fn has_folder(folders: &[Value], name: &str) -> bool {
    folders.iter().any(|f| f["name"] == name)
}

/// The identity ids list_accounts gives.
async fn identity_ids(e: &Env) -> Vec<i64> {
    let (_, text) = tool(e, "list_accounts", json!({})).await;
    data_of(&text)["identities"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect()
}

/// A session of the test token as the MCP endpoint makes it, with its reach now.
async fn agent_session(e: &Env, scope: &str) -> crate::auth::session::AccountSession {
    let token = crate::auth::app_tokens::VerifiedToken {
        id: token_id(&e.token),
        name: "Test agent".into(),
        user_hash: e.user_hash.clone(),
        login: LOGIN.into(),
        scope: scope.into(),
        resource: None,
    };
    let agent = crate::shared_mailbox::agents::load(&e.server_db, &token).await;
    crate::auth::session::AccountSession {
        account_id: format!("{}{}", crate::auth::session::AGENT_ACCOUNT_PREFIX, token.id),
        email: LOGIN.into(),
        password: String::new(),
        user_hash: e.user_hash.clone(),
        imap_host: String::new(),
        imap_port: 993,
        imap_tls: true,
        smtp_host: String::new(),
        smtp_port: 587,
        smtp_tls: true,
        last_accessed: std::time::Instant::now(),
        timeout_override: None,
        folder_key: [0; 32],
        auth_method: crate::auth::session::AuthMethod::Password,
        local_step_up: None,
        agent: Some(Arc::new(agent)),
        created_at: chrono::Utc::now().timestamp_millis(),
    }
}

async fn code_of(e: crate::error::AppError) -> (StatusCode, String) {
    let resp = axum::response::IntoResponse::into_response(e);
    let status = resp.status();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, v["error"]["code"].as_str().unwrap_or_default().to_string())
}

/// What a reached mailbox lets the agent do is nothing at all without the
/// gate: its folders, its mail, its address.
async fn assert_not_reached(e: &Env, m: &Mailbox) {
    let folders = listed(e).await;
    assert!(!has_folder(&folders, &m.inbox), "{folders:?}");
    let (err, text) = tool(e, "get_message", json!({ "folder": m.inbox, "uid": 1 })).await;
    assert!(err, "{text}");
    let (err, text) = tool(e, "move", json!({ "folder": m.inbox, "uids": [1], "to_folder": "Work" })).await;
    assert!(err, "{text}");
    assert!(!identity_ids(e).await.contains(&m.identity), "the mailbox's address is not offered");
    let (err, text) = tool(e, "create_draft", json!({ "to": ["bob@example.com"], "subject": "Hi", "body": "x", "from_identity_id": m.identity })).await;
    assert!(err && text.contains("shared mailbox"), "{text}");
    let err = crate::send::refuse_shared_for_agent(&agent_session(e, "mail.read mail.send").await, &e.pool, Some(m.identity)).await.unwrap_err();
    assert_eq!(code_of(err).await, (StatusCode::FORBIDDEN, "SHARED_MAILBOX_AGENTS".into()));
}

#[tokio::test]
async fn a_token_without_shared_mailboxes_reaches_none() {
    let e = env(Setup::default()).await;
    let m = mailbox(&e, "agents-none@example.com", 9811, Role::Send, true, false).await;
    assert_not_reached(&e, &m).await;
    let err = crate::shared_mailbox::agents::may_send_now(&e.server_db, &token_id(&e.token), LOGIN, m.id).await.unwrap_err();
    assert_eq!(code_of(err).await.1, "SHARED_MAILBOX_AGENTS");
    forget(&m);
}

#[tokio::test]
async fn a_mailbox_not_ticked_on_the_token_is_not_reached() {
    let e = env(Setup::default()).await;
    let ticked = mailbox(&e, "agents-ticked@example.com", 9821, Role::Send, true, true).await;
    let other = mailbox(&e, "agents-other@example.com", 9822, Role::Send, true, false).await;
    assert!(has_folder(&listed(&e).await, &ticked.inbox));
    assert_not_reached(&e, &other).await;
    forget(&ticked);
    forget(&other);
}

#[tokio::test]
async fn a_mailbox_without_agents_allowed_is_not_reached_until_an_administrator_allows_them() {
    let e = env(Setup::default()).await;
    let m = mailbox(&e, "agents-off@example.com", 9831, Role::Send, false, true).await;
    assert_not_reached(&e, &m).await;
    // From the next call on, as soon as the mailbox allows agents.
    set_allowed(&e, m.id, &m.owner, true).await;
    assert!(has_folder(&listed(&e).await, &m.inbox));
    // And gone again when it no longer does.
    set_allowed(&e, m.id, &m.owner, false).await;
    assert_not_reached(&e, &m).await;
    forget(&m);
}

#[tokio::test]
async fn a_read_only_members_agent_only_reads() {
    let mock = MockImapClient::new().with_bodies(vec![ImapMessageBody {
        uid: 1,
        text_plain: Some("The team's numbers".into()),
        text_html: None,
        attachments: vec![],
        raw_headers: "Message-ID: <team-budget@example.com>\r\n".into(),
        pgp_status: None,
    }]);
    let e = env(Setup { mock, ..Default::default() }).await;
    let m = mailbox(&e, "agents-read@example.com", 9841, Role::Read, true, true).await;
    let folders = listed(&e).await;
    let inbox = folders.iter().find(|f| f["name"] == m.inbox.as_str()).expect("listed");
    assert_eq!((inbox["shared_mailbox"].clone(), inbox["read_only"].clone(), inbox["special_use"].clone()), (json!("Team"), json!(true), json!("inbox")));
    let (err, text) = tool(&e, "get_message", json!({ "folder": m.inbox, "uid": 1 })).await;
    assert!(!err, "{text}");
    assert!(text.contains("The team's numbers"), "{text}");

    // Nothing the member could not do: no star, no move, no archive.
    let (err, text) = tool(&e, "set_flags", json!({ "folder": m.inbox, "uids": [1], "starred": true })).await;
    assert!(err, "{text}");
    let (err, text) = tool(&e, "move", json!({ "folder": m.inbox, "uids": [1], "to_folder": format!("{}/Archive", m.inbox) })).await;
    assert!(err, "{text}");
    let (err, text) = tool(&e, "archive", json!({ "folder": m.inbox, "uids": [1] })).await;
    assert!(err, "{text}");

    // Nor writes as it.
    assert!(!identity_ids(&e).await.contains(&m.identity));
    let (err, text) = tool(&e, "create_draft", json!({ "to": ["bob@example.com"], "subject": "Hi", "body": "x", "from_identity_id": m.identity })).await;
    assert!(err, "{text}");
    forget(&m);
}

#[tokio::test]
async fn sending_as_the_mailbox_needs_the_tokens_send_right() {
    let e = env(Setup { scopes: "mail.read mail.draft mail.organize", ..Default::default() }).await;
    let m = mailbox(&e, "agents-nosend@example.com", 9851, Role::Send, true, true).await;
    // It may draft as the mailbox (the member may send as it)…
    assert!(identity_ids(&e).await.contains(&m.identity));
    let (err, text) = tool(&e, "create_draft", json!({ "to": ["bob@example.com"], "subject": "Hi", "body": "x", "from_identity_id": m.identity })).await;
    assert!(!err, "{text}");
    // …but not send: the tool is out of its scopes, and the send path refuses too.
    let draft = json_tail(&text)["draft_id"].as_str().unwrap().to_string();
    let (err, text) = tool(&e, "send_draft", json!({ "draft_id": draft })).await;
    assert!(err && text.contains("mail.send"), "{text}");
    let session = agent_session(&e, "mail.read mail.draft mail.organize").await;
    let err = crate::send::refuse_shared_for_agent(&session, &e.pool, Some(m.identity)).await.unwrap_err();
    assert_eq!(code_of(err).await, (StatusCode::FORBIDDEN, "SHARED_MAILBOX_AGENTS".into()));
    // When the Outbox would send it, the token's scope is read again.
    let err = crate::shared_mailbox::agents::may_send_now(&e.server_db, &token_id(&e.token), LOGIN, m.id).await.unwrap_err();
    assert_eq!(code_of(err).await.1, "SHARED_MAILBOX_AGENTS");
    forget(&m);
}

#[tokio::test]
async fn sending_as_the_mailbox_needs_the_members_send_role() {
    let e = env(Setup::default()).await;
    let m = mailbox(&e, "agents-readsend@example.com", 9861, Role::Read, true, true).await;
    let session = agent_session(&e, "mail.read mail.send").await;
    let err = crate::send::refuse_shared_for_agent(&session, &e.pool, Some(m.identity)).await.unwrap_err();
    assert_eq!(code_of(err).await, (StatusCode::FORBIDDEN, "SHARED_MAILBOX_READ_ONLY".into()));
    let err = crate::shared_mailbox::agents::may_send_now(&e.server_db, &token_id(&e.token), LOGIN, m.id).await.unwrap_err();
    assert_eq!(code_of(err).await.1, "SHARED_MAILBOX_READ_ONLY");
    forget(&m);
}

#[tokio::test]
async fn with_every_gate_an_agent_reads_answers_and_sends_as_the_mailbox() {
    let mock = MockImapClient::new().with_bodies(vec![
        ImapMessageBody {
            uid: 1,
            text_plain: Some("Can the team send the numbers?".into()),
            text_html: None,
            attachments: vec![],
            raw_headers: "Message-ID: <team-budget@example.com>\r\n".into(),
            pgp_status: None,
        },
        ImapMessageBody {
            uid: 7,
            text_plain: Some("Here they are.".into()),
            text_html: None,
            attachments: vec![],
            raw_headers: "From: agents-ok@example.com\r\nTo: bob@example.com\r\n".into(),
            pgp_status: None,
        },
    ]);
    let e = env(Setup { mock, config: |c| c.smtp_host = Some("smtp.example.com".into()), ..Default::default() }).await;
    let m = mailbox(&e, "agents-ok@example.com", 9871, Role::Send, true, true).await;

    // Its folders and mail, marked as the mailbox's.
    let folders = listed(&e).await;
    let inbox = folders.iter().find(|f| f["name"] == m.inbox.as_str()).expect("listed");
    assert_eq!((inbox["shared_mailbox"].clone(), inbox["read_only"].clone()), (json!("Team"), json!(false)));
    let (err, text) = tool(&e, "get_message", json!({ "folder": m.inbox, "uid": 1 })).await;
    assert!(!err, "{text}");
    let (_, text) = tool(&e, "list_accounts", json!({})).await;
    let team = data_of(&text)["identities"].as_array().unwrap().iter().find(|i| i["id"] == m.identity).cloned().expect("offered");
    assert_eq!(team["shared_mailbox"], "Team");

    // A reply to its mail is from the mailbox.
    let (err, text) = tool(&e, "draft_reply", json!({ "folder": m.inbox, "uid": 1, "body": "Here they are." })).await;
    assert!(!err, "{text}");
    assert!(appended(&e).contains("From: Team <agents-ok@example.com>"), "{}", appended(&e));

    // Sent as the mailbox through the Outbox, the agent noted on the entry.
    let id = uuid::Uuid::new_v4().to_string();
    {
        let conn = e.db();
        message(&conn, "Drafts", 7, "Re: Team budget", "agents-ok@example.com", r#"[{"name":null,"address":"bob@example.com"}]"#, None);
        crate::db::drafts::upsert_staging(&conn, &id, Some(7), None).unwrap();
        crate::db::drafts::set_mcp_token(&conn, &id, "an-agent").unwrap();
    }
    let (err, text) = tool(&e, "send_draft", json!({ "draft_id": id })).await;
    assert!(!err, "{text}");
    let (from, agent, name): (Option<i64>, Option<String>, Option<String>) = e
        .db()
        .query_row("SELECT from_identity_id, agent_token_id, agent_token_name FROM outbox", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!((from, agent.as_deref(), name.as_deref()), (Some(m.identity), Some(token_id(&e.token).as_str()), Some("Test agent")));

    // When it goes, every gate again: fine now…
    crate::shared_mailbox::agents::may_send_now(&e.server_db, &token_id(&e.token), LOGIN, m.id).await.unwrap();
    // …refused once the mailbox no longer allows agents…
    set_allowed(&e, m.id, &m.owner, false).await;
    assert!(crate::shared_mailbox::agents::may_send_now(&e.server_db, &token_id(&e.token), LOGIN, m.id).await.is_err());
    set_allowed(&e, m.id, &m.owner, true).await;
    // …or the member is removed (which unticks the mailbox on their tokens).
    let (tid, mid) = (token_id(&e.token), m.id);
    crate::db::server::with_server_db(&e.server_db, move |c| store::mark_revoking(c, mid, LOGIN).map_err(|e| e.to_string())).await.unwrap();
    assert!(crate::shared_mailbox::agents::may_send_now(&e.server_db, &tid, LOGIN, m.id).await.is_err());
    let left = crate::db::server::with_server_db(&e.server_db, move |c| store::token_mailboxes(c, &tid).map_err(|e| e.to_string())).await.unwrap();
    assert!(left.is_empty(), "{left:?}");
    forget(&m);
}

#[tokio::test]
async fn a_draft_from_a_mailbox_the_agent_no_longer_reaches_is_neither_sent_nor_resaved_from_the_users_address() {
    let mock = MockImapClient::new().with_bodies(vec![ImapMessageBody {
        uid: 7,
        text_plain: Some("Here they are.".into()),
        text_html: None,
        attachments: vec![],
        raw_headers: "From: agents-gone@example.com\r\nTo: bob@example.com\r\n".into(),
        pgp_status: None,
    }]);
    let e = env(Setup { mock, config: |c| c.smtp_host = Some("smtp.example.com".into()), ..Default::default() }).await;
    let m = mailbox(&e, "agents-gone@example.com", 9881, Role::Send, true, true).await;
    let id = uuid::Uuid::new_v4().to_string();
    {
        let conn = e.db();
        message(&conn, "Drafts", 7, "Re: Team budget", "Agents-Gone@example.com", r#"[{"name":null,"address":"bob@example.com"}]"#, None);
        crate::db::drafts::upsert_staging(&conn, &id, Some(7), None).unwrap();
        crate::db::drafts::set_mcp_token(&conn, &id, "an-agent").unwrap();
    }
    // The agent made it while it reached the mailbox; now agents are no
    // longer allowed there.
    set_allowed(&e, m.id, &m.owner, false).await;

    let (err, text) = tool(&e, "send_draft", json!({ "draft_id": id })).await;
    assert!(err && text.contains("may not write as"), "{text}");
    let queued: i64 = e.db().query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get(0)).unwrap();
    assert_eq!(queued, 0, "nothing queued, not from the user's own address either");

    let (err, text) = tool(&e, "update_draft", json!({ "draft_id": id, "body": "New text" })).await;
    assert!(err && text.contains("may not write as"), "{text}");
    assert!(e.mock.appended.lock().unwrap().is_empty(), "not saved again from another address");
    forget(&m);
}

#[tokio::test]
async fn a_draft_from_a_mailbox_the_user_was_removed_from_is_neither_sent_nor_resaved_from_the_users_address() {
    let mock = MockImapClient::new().with_bodies(vec![ImapMessageBody {
        uid: 7,
        text_plain: Some("Here they are.".into()),
        text_html: None,
        attachments: vec![],
        raw_headers: "From: agents-removed@example.com\r\nTo: bob@example.com\r\n".into(),
        pgp_status: None,
    }]);
    let e = env(Setup { mock, config: |c| c.smtp_host = Some("smtp.example.com".into()), ..Default::default() }).await;
    let m = mailbox(&e, "agents-removed@example.com", 9891, Role::Send, true, true).await;
    let id = uuid::Uuid::new_v4().to_string();
    {
        let conn = e.db();
        message(&conn, "Drafts", 7, "Re: Team budget", "agents-removed@example.com", r#"[{"name":null,"address":"bob@example.com"}]"#, None);
        crate::db::drafts::upsert_staging(&conn, &id, Some(7), None).unwrap();
        crate::db::drafts::set_mcp_token(&conn, &id, "an-agent").unwrap();
    }
    // The member is removed: the membership and their identity as the
    // mailbox are gone; the draft stays in their own Drafts.
    let mid = m.id;
    crate::db::server::with_server_db(&e.server_db, move |c| {
        store::mark_revoking(c, mid, LOGIN).map_err(|e| e.to_string())?;
        store::forget_revoked(c, mid, LOGIN).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    names::note_member(&m.owner, LOGIN, None);
    crate::db::identities::remove_shared_identities(&e.db(), m.id, &[]).unwrap();
    let left: i64 = e.db().query_row("SELECT COUNT(*) FROM identities WHERE shared_mailbox_id IS NOT NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);

    let (err, text) = tool(&e, "send_draft", json!({ "draft_id": id })).await;
    assert!(err && text.contains("may not write as"), "{text}");
    let queued: i64 = e.db().query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get(0)).unwrap();
    assert_eq!(queued, 0, "nothing queued, not from the user's own address either");

    let (err, text) = tool(&e, "update_draft", json!({ "draft_id": id, "body": "New text" })).await;
    assert!(err && text.contains("may not write as"), "{text}");
    assert!(e.mock.appended.lock().unwrap().is_empty(), "not saved again from another address");
    forget(&m);
}

#[tokio::test]
async fn the_mailboxs_activity_log_names_the_agent_next_to_the_member() {
    let e = env(Setup::default()).await;
    let m = mailbox(&e, "agents-log@example.com", 9881, Role::Send, true, true).await;
    let owner_hash = crate::auth::user_data::hash_email(&m.owner);
    crate::auth::user_data::provision_user_data(e.data(), &owner_hash).unwrap();
    crate::shared_mailbox::record_send(&e.pool, &e.server_db, m.id, LOGIN, "From the agent", Some("Claude")).await;
    crate::shared_mailbox::record_send(&e.pool, &e.server_db, m.id, LOGIN, "From the member", None).await;
    let conn = test_open_db(e.data(), &owner_hash);
    let page = crate::db::activity_log::list(&conn, &crate::db::activity_log::Filter { limit: 10, ..Default::default() }).unwrap();
    let by_agent = page.entries.iter().find(|x| x.summary == "From the agent").expect("logged");
    assert_eq!((by_agent.source.as_str(), by_agent.source_name.as_str(), by_agent.kind.as_str()), ("member", LOGIN, "send"));
    assert_eq!(by_agent.details["agent"], "Claude");
    let own = page.entries.iter().find(|x| x.summary == "From the member").expect("logged");
    assert!(own.details.get("agent").is_none(), "{:?}", own.details);
    forget(&m);
}

// ---------------------------------------------------------------------------
// Settings → Apps & access: ticking mailboxes on a token
// ---------------------------------------------------------------------------

async fn call(app: &Router, headers: &[(&'static str, String)], method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("x-requested-with", "XMLHttpRequest").header("content-type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, v);
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    (status, serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
}

#[tokio::test]
async fn members_tick_only_mailboxes_that_allow_agents_and_adding_one_asks_for_the_password() {
    let (t, app, headers) = token_app(|_| {});
    let (server_db, admin, account_id) = (t.services.server_db.clone(), t.services.admin.clone(), t.auth.1.clone());
    let ids = crate::db::server::with_server_db(&server_db, |c| {
        let s = |e: crate::db::DbError| e.to_string();
        let open = store::create(c, "agents-api-open@example.com", "h1", "Open", b"x", 1, "a").map_err(s)?;
        let closed = store::create(c, "agents-api-closed@example.com", "h2", "Closed", b"x", 1, "a").map_err(s)?;
        let others = store::create(c, "agents-api-others@example.com", "h3", "Others", b"x", 1, "a").map_err(s)?;
        store::set_member(c, open, LOGIN, Role::Read, 2, "a").map_err(s)?;
        store::set_member(c, closed, LOGIN, Role::Send, 2, "a").map_err(s)?;
        store::set_member(c, others, "bob@example.com", Role::Send, 2, "a").map_err(s)?;
        store::set_agents_allowed(c, open, true).map_err(s)?;
        store::set_agents_allowed(c, others, true).map_err(s)?;
        Ok::<_, String>((open, closed, others))
    })
    .await
    .unwrap();
    let (open, closed, others) = ids;

    // The mailboxes the user is in, with their role and whether agents may go there.
    let (status, v) = call(&app, &headers, "GET", "/api/tokens/shared-mailboxes", None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let listed: Vec<(i64, String, bool)> = v["mailboxes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["id"].as_i64().unwrap(), m["role"].as_str().unwrap().to_string(), m["agents_allowed"].as_bool().unwrap()))
        .collect();
    assert_eq!(listed, [(closed, "send".to_string(), false), (open, "read".to_string(), true)]);

    // Not where agents are not allowed, not someone else's mailbox, not on a badge token.
    admin.stamp_ago(&account_id, std::time::Duration::from_secs(1));
    for bad in [closed, others] {
        let (status, v) = create_token(&app, &headers, json!({ "name": "A", "scopes": ["mail.read"], "shared_mailboxes": [bad] })).await;
        assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("SHARED_MAILBOX_AGENTS")), "{v}");
    }
    let (status, _) = create_token(&app, &headers, json!({ "name": "Badge", "shared_mailboxes": [open] })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Without a recent sign-in, a token reaching a shared mailbox is not made.
    admin.stamp_ago(&account_id, crate::routes::admin::REAUTH_TTL + std::time::Duration::from_secs(5));
    let body = json!({ "name": "Agent", "scopes": ["mail.read"], "shared_mailboxes": [open] });
    let (status, v) = create_token(&app, &headers, body.clone()).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("REAUTH_REQUIRED")), "{v}");
    // Without any, it is made with none (the default).
    let (status, v) = create_token(&app, &headers, json!({ "name": "Plain", "scopes": ["mail.read"] })).await;
    assert_eq!((status, v["shared_mailboxes"].clone()), (StatusCode::CREATED, json!([])), "{v}");
    admin.stamp_ago(&account_id, std::time::Duration::from_secs(1));
    let (status, v) = create_token(&app, &headers, body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    assert_eq!(v["shared_mailboxes"], json!([open]));
    let id = v["id"].as_str().unwrap().to_string();
    let (_, v) = call(&app, &headers, "GET", "/api/tokens", None).await;
    let row = v["tokens"].as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).cloned().unwrap();
    assert_eq!(row["shared_mailboxes"], json!([open]));

    // Unticking needs nothing more, and goes into the agents' audit log…
    admin.stamp_ago(&account_id, crate::routes::admin::REAUTH_TTL + std::time::Duration::from_secs(5));
    let uri = format!("/api/tokens/{id}");
    let (status, v) = call(&app, &headers, "PATCH", &uri, Some(json!({ "shared_mailboxes": [] }))).await;
    assert_eq!((status, v["shared_mailboxes"].clone()), (StatusCode::OK, json!([])), "{v}");
    let conn = test_open_db(&t.data, &t.hash);
    let (tool, summary): (String, String) =
        conn.query_row("SELECT tool, args_summary FROM mcp_audit ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((tool.as_str(), serde_json::from_str::<Value>(&summary).unwrap()), ("shared_mailboxes_changed", json!({ "from": [open], "to": [] })));
    // …ticking again asks for the password first.
    let (status, v) = call(&app, &headers, "PATCH", &uri, Some(json!({ "shared_mailboxes": [open] }))).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("REAUTH_REQUIRED")), "{v}");
    admin.stamp_ago(&account_id, std::time::Duration::from_secs(1));
    let (status, v) = call(&app, &headers, "PATCH", &uri, Some(json!({ "shared_mailboxes": [open, closed] }))).await;
    assert_eq!((status, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("SHARED_MAILBOX_AGENTS")), "{v}");
    let (status, v) = call(&app, &headers, "PATCH", &uri, Some(json!({ "shared_mailboxes": [open] }))).await;
    assert_eq!((status, v["shared_mailboxes"].clone()), (StatusCode::OK, json!([open])), "{v}");

    // Revoking the token takes its mailboxes with it.
    let (status, _) = call(&app, &headers, "DELETE", &uri, None).await;
    assert_eq!(status, StatusCode::OK);
    let left = crate::db::server::with_server_db(&server_db, move |c| store::token_mailboxes(c, &id).map_err(|e| e.to_string())).await.unwrap();
    assert!(left.is_empty());
}
