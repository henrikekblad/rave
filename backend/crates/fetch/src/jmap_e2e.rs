//! A JMAP account against a real JMAP server (#259), e.g. Stalwart. Run by hand:
//!
//! ```sh
//! docker run -d --name rave-e2e-stalwart -p 127.0.0.1:18080:8080 stalwartlabs/stalwart:v1.3.1
//! # finish its bootstrap (x:Bootstrap/set, see the server's log) and create a user, then
//! RAVE_E2E_JMAP=http://127.0.0.1:18080 RAVE_E2E_JMAP_USER=alice@example.com RAVE_E2E_JMAP_PASSWORD=... \
//!     cargo test -p rave-fetch jmap_e2e -- --ignored --nocapture
//! ```
//!
//! `jmap_e2e_send` sends as that user through the server's submission to a
//! second local user (`RAVE_E2E_JMAP_TO`, `RAVE_E2E_JMAP_TO_PASSWORD`) and
//! checks it arrives and is in the sender's Sent once.
//!
//! The server is reached over plain http on a private address, which the
//! test's policy allows (`FETCH_ALLOW_PLAIN_IMAP`, `FETCH_ALLOW_PRIVATE_HOSTS`).
//! Every run adds its own messages (with a run id in their Message-IDs).

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::cycle::run_account;
use super::remote::{NetPolicy, RealConnector, RemoteConnector, RemoteLogin, Security};
use super::*;
use crate::db::fetch_accounts::{self as fa, AccountFields};
use crate::imap::client::mock::MockImapClient;

const USER: &str = "e2e0002";

struct Server {
    base: String,
    user: String,
    password: String,
    http: reqwest::Client,
}

impl Server {
    /// The second user, the recipient of `jmap_e2e_send`.
    fn recipient_from_env() -> Option<Self> {
        Some(Server {
            base: std::env::var("RAVE_E2E_JMAP").ok()?,
            user: std::env::var("RAVE_E2E_JMAP_TO").ok()?,
            password: std::env::var("RAVE_E2E_JMAP_TO_PASSWORD").ok()?,
            http: reqwest::Client::new(),
        })
    }

    /// The subjects of the emails in the mailbox with this role.
    async fn subjects(&self, role: &str) -> Vec<String> {
        let mailbox = self.mailbox(role).await;
        let q = self.call("Email/query", json!({ "filter": { "inMailbox": mailbox }, "limit": 200 })).await;
        let r = self.call("Email/get", json!({ "ids": q["ids"], "properties": ["subject"] })).await;
        r["list"].as_array().unwrap().iter().filter_map(|e| e["subject"].as_str().map(str::to_string)).collect()
    }

    fn from_env() -> Option<Self> {
        Some(Server {
            base: std::env::var("RAVE_E2E_JMAP").ok()?,
            user: std::env::var("RAVE_E2E_JMAP_USER").ok()?,
            password: std::env::var("RAVE_E2E_JMAP_PASSWORD").ok()?,
            http: reqwest::Client::new(),
        })
    }

    async fn session(&self) -> Value {
        let r = self.http.get(format!("{}/jmap/session", self.base)).basic_auth(&self.user, Some(&self.password)).send().await.unwrap();
        r.json().await.unwrap()
    }

    /// One method call as the account (test set-up, not Rave's client).
    async fn call(&self, name: &str, args: Value) -> Value {
        let s = self.session().await;
        let account = s["primaryAccounts"]["urn:ietf:params:jmap:mail"].as_str().unwrap().to_string();
        let mut args = args;
        args["accountId"] = json!(account);
        let req = json!({ "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"], "methodCalls": [[name, args, "0"]] });
        let api = s["apiUrl"].as_str().unwrap().to_string();
        let r: Value = self.http.post(api).basic_auth(&self.user, Some(&self.password)).json(&req).send().await.unwrap().json().await.unwrap();
        let resp = r["methodResponses"][0].clone();
        assert_ne!(resp[0], "error", "{resp}");
        resp[1].clone()
    }

    async fn mailbox(&self, role: &str) -> String {
        let r = self.call("Mailbox/get", json!({ "ids": null })).await;
        r["list"].as_array().unwrap().iter().find(|m| m["role"] == role).unwrap()["id"].as_str().unwrap().to_string()
    }

    /// Put a message into a mailbox (upload, Email/import); its email id.
    async fn put(&self, mailbox: &str, message_id: &str, subject: &str, keywords: &[&str]) -> String {
        let s = self.session().await;
        let account = s["primaryAccounts"]["urn:ietf:params:jmap:mail"].as_str().unwrap().to_string();
        let raw = format!(
            "From: Bob <bob@example.com>\r\nTo: Alice <alice@example.com>\r\nSubject: {subject}\r\nDate: {}\r\nMessage-ID: {message_id}\r\n\r\nHello from the test.\r\n",
            chrono::Utc::now().to_rfc2822()
        );
        let upload = s["uploadUrl"].as_str().unwrap().replace("{accountId}", &account);
        let up: Value = self.http.post(upload).basic_auth(&self.user, Some(&self.password)).body(raw).send().await.unwrap().json().await.unwrap();
        let kw: serde_json::Map<String, Value> = keywords.iter().map(|k| (k.to_string(), json!(true))).collect();
        let r = self
            .call("Email/import", json!({ "emails": { "m": { "blobId": up["blobId"], "mailboxIds": { mailbox: true }, "keywords": kw } } }))
            .await;
        r["created"]["m"]["id"].as_str().unwrap_or_else(|| panic!("{r}")).to_string()
    }

    async fn keywords(&self, id: &str) -> Vec<String> {
        let r = self.call("Email/get", json!({ "ids": [id], "properties": ["keywords"] })).await;
        let mut k: Vec<String> = r["list"][0]["keywords"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
        k.sort();
        k
    }
}

#[tokio::test]
#[ignore = "needs a JMAP server: RAVE_E2E_JMAP"]
async fn jmap_e2e() {
    let Some(server) = Server::from_env() else { return };
    let run = chrono::Utc::now().timestamp();
    let url = reqwest::Url::parse(&server.base).unwrap();
    let port = url.port_or_known_default().unwrap();
    let connector = RealConnector {
        policy: NetPolicy { allowed_ports: vec![port], allow_private: true, allow_plain: true, extra_ca: None },
        max_literal: 51 << 20,
    };
    let probe = RemoteLogin {
        host: url.host_str().unwrap().to_string(),
        port,
        security: Security::Plain,
        username: server.user.clone(),
        password: server.password.clone(),
        xoauth2: false,
        jmap: None,
    };
    // Found through /.well-known/jmap (the server redirects to its session resource).
    let session_url = connector.discover_jmap(&format!("{}/", server.base), &probe, false).await.unwrap();
    println!("session resource: {session_url}");
    assert!(session_url.ends_with("/jmap/session"), "{session_url}");
    let wrong = RemoteLogin { password: "wrong".into(), ..probe.clone() };
    assert_eq!(connector.discover_jmap(&server.base, &wrong, false).await.unwrap_err().code, codes::AUTH_FAILED);

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let db = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    let local = Arc::new(MockImapClient::new());
    let svc = FetchService::new(&[7u8; 32], Arc::clone(&db), Arc::new(connector), local.clone(), None, true);
    svc.note_session(USER, ImapCredentials { host: "mail.here".into(), port: 993, tls: true, email: "alice@here".into(), password: "pw".into() });
    let f = AccountFields {
        name: "Stalwart".into(),
        host: probe.host.clone(),
        port,
        security: "plain".into(),
        username: server.user.clone(),
        auth: "password".into(),
        fetch_spam: true,
        enabled: true,
        apply_filters: false,
        cleanup_days: None,
        backfill_days: None,
        local_login: "alice@here".into(),
        deliver_folder: None,
        mirror_deletes: None,
        flags_to_source: None,
        flags_from_source: None,
    };
    let seal = svc.sealer(USER);
    let secret = server.password.clone();
    let su = session_url.clone();
    let id = db::pool::with_user_db(&db, USER, move |c| fa::insert_jmap_account_sealed(c, &f, &su, |id| seal(id, secret.as_bytes()), now() - 60))
        .await
        .unwrap();
    let account = svc.load(USER, id).await.unwrap();

    let inbox = server.mailbox("inbox").await;
    let junk = server.mailbox("junk").await;
    let trash = server.mailbox("trash").await;
    server.put(&inbox, &format!("<old-{run}@example.com>"), "Already there", &["$seen"]).await;

    // The folders as the fetch code sees them.
    let login = svc.login_for(USER, &account).await.unwrap();
    let mut s = svc.connector.connect(&login).await.unwrap();
    let folders = s.list_folders().await.unwrap();
    println!("folders: {:?}", folders.iter().map(|f| (&f.name, &f.attributes)).collect::<Vec<_>>());
    assert!(folders.iter().any(|f| f.name == "INBOX"));
    assert!(folders.iter().any(|f| f.has("\\Junk")) && folders.iter().any(|f| f.has("\\Trash")));

    // First run: only what comes from now on.
    let r = run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(r.fetched, 0, "{r:?}");
    let new = server.put(&inbox, &format!("<new-{run}@example.com>"), "New mail", &["$seen", "$flagged"]).await;
    server.put(&junk, &format!("<spam-{run}@example.com>"), "Spam", &[]).await;
    let r = run_account(&svc, USER, &account).await.unwrap();
    assert_eq!(r.fetched, 2, "{r:?}");
    let appended = local.appended_dated.lock().unwrap().clone();
    let folders_here: Vec<&str> = appended.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(folders_here, vec!["INBOX", "Junk"]);
    let text = String::from_utf8_lossy(&appended[0].1).to_string();
    assert!(text.starts_with("X-Rave-Fetched-From: Stalwart\r\n") && text.contains(&format!("Message-ID: <new-{run}@example.com>")), "{text}");
    assert_eq!(appended[0].2, vec!["\\Seen".to_string(), "\\Flagged".to_string()]);
    // Nothing new: nothing fetched.
    assert_eq!(run_account(&svc, USER, &account).await.unwrap(), cycle::Report::default());

    // The session as the cleanup and flags code use it.
    let mut s = svc.connector.connect(&login).await.unwrap();
    let sel = s.select("INBOX").await.unwrap();
    let uids = s.uids_after(0).await.unwrap();
    println!("INBOX: {sel:?}, uids {uids:?}");
    let metas = s.fetch_meta(&uids).await.unwrap();
    let mine = metas.iter().find(|m| m.message_id.as_deref() == Some(&format!("<new-{run}@example.com>"))).unwrap();
    let found = s.search_message_id(&format!("<new-{run}@example.com>")).await.unwrap();
    println!("search by Message-ID: {found:?} (uid {})", mine.uid);
    assert_eq!(found, vec![mine.uid], "found by the Message-ID noted when it was read, whatever the server's index has");
    s.store_flags(&[mine.uid], false, &["\\Flagged"]).await.unwrap();
    // (Stalwart adds keywords of its own, such as $hasnoattachment.)
    let kw = server.keywords(&new).await;
    assert!(kw.contains(&"$seen".to_string()) && !kw.contains(&"$flagged".to_string()), "{kw:?}");
    let trash_folder = folders.iter().find(|f| f.has("\\Trash")).unwrap().name.clone();
    s.move_to(&[mine.uid], &trash_folder).await.unwrap();
    let r = server.call("Email/get", json!({ "ids": [new], "properties": ["mailboxIds"] })).await;
    assert_eq!(r["list"][0]["mailboxIds"], json!({ trash: true }), "moved, out of the inbox");
    let sel2 = s.select("INBOX").await.unwrap();
    assert_eq!(sel2.exists + 1, sel.exists, "the numbering followed the move");
    assert!(!s.uids_after(0).await.unwrap().contains(&mine.uid));

    // Push (EventSource): new mail while waiting ends the wait at once.
    let wake = tokio::sync::Notify::new();
    let started = std::time::Instant::now();
    let (news, _) = tokio::join!(s.idle(Some(Duration::from_secs(60)), &wake), async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        server.put(&inbox, &format!("<pushed-{run}@example.com>"), "Pushed", &[]).await
    });
    println!("push: {news:?} after {:?}", started.elapsed());
    assert!(news.unwrap(), "pushed");
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[tokio::test]
#[ignore = "needs a JMAP server with two users: RAVE_E2E_JMAP, RAVE_E2E_JMAP_TO"]
async fn jmap_e2e_send() {
    use rave_mail::smtp::client::{jmap_can_send, send_via_jmap, SendableMessage};
    use rave_mail::smtp::types::{JmapRoute, SmtpCredentials};
    let (Some(server), Some(to)) = (Server::from_env(), Server::recipient_from_env()) else { return };
    let run = chrono::Utc::now().timestamp();
    let url = reqwest::Url::parse(&server.base).unwrap();
    let port = url.port_or_known_default().unwrap();
    let connector: Arc<dyn RemoteConnector> = Arc::new(RealConnector {
        policy: NetPolicy { allowed_ports: vec![port], allow_private: true, allow_plain: true, extra_ca: None },
        max_literal: 51 << 20,
    });
    let mut login = RemoteLogin {
        host: url.host_str().unwrap().to_string(),
        port,
        security: Security::Plain,
        username: server.user.clone(),
        password: server.password.clone(),
        xoauth2: false,
        jmap: None,
    };
    let session_url = connector.discover_jmap(&server.base, &login, false).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let db = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    login.jmap = Some(remote_jmap::JmapLogin { url: session_url, bearer: false, store: remote_jmap::UidStore { db, user_hash: USER.into(), account_id: 1 } });
    let jmap = JmapRoute { connector, login };
    jmap_can_send(&jmap).await.unwrap();
    let creds = SmtpCredentials {
        host: url.host_str().unwrap().to_string(),
        connect_host: String::new(),
        connect_hosts: vec![],
        port,
        tls: true,
        email: server.user.clone(),
        password: String::new(),
        tls_params: None,
        starttls: None,
        xoauth2: false,
        jmap: Some(jmap.clone()),
    };
    let subject = format!("Rave JMAP send {run}");
    let message = SendableMessage {
        from: format!("Alice <{}>", server.user),
        to: vec![to.user.clone()],
        cc: vec![],
        bcc: vec![],
        subject: subject.clone(),
        text_body: "Sent through JMAP submission.".into(),
        html_body: None,
        in_reply_to: None,
        reply_to: None,
        references: None,
        attachments: vec![],
        auto_submitted: false,
        filter_forward: false,
        pgp: None,
        calendar: None,
    };
    let id = send_via_jmap(&jmap, &creds, &message).await.unwrap();
    println!("sent {id}");

    let mut arrived = false;
    for _ in 0..30 {
        if to.subjects("inbox").await.contains(&subject) {
            arrived = true;
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert!(arrived, "delivered to {}", to.user);
    let sent = server.subjects("sent").await;
    assert_eq!(sent.iter().filter(|s| **s == subject).count(), 1, "in Sent once: {sent:?}");
    assert!(!server.subjects("drafts").await.contains(&subject), "not left in Drafts");
}
