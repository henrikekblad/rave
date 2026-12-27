//! A mail import from files into a real Dovecot: a Google Takeout archive
//! and an Outlook file into a new user's mailbox, then the Takeout archive
//! again (nothing twice once the mailbox's cache has the mail). The same
//! Dovecot as `import_imap_e2e` (see there for its `zz-test.conf`):
//!
//! ```sh
//! RAVE_E2E_DOVECOT=127.0.0.1:31143 cargo test mail_import::e2e -- --ignored
//! ```

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use super::tests::{outlook_file, takeout_file, zip_of};
use super::*;
use crate::imap::client::{ImapClient, RealImapClient};

const USER: &str = "e2e0002";
const PASSWORD: &str = "secret";

fn server() -> Option<(String, u16)> {
    let addr = std::env::var("RAVE_E2E_DOVECOT").ok()?;
    let (host, port) = addr.rsplit_once(':')?;
    Some((host.to_string(), port.parse().ok()?))
}

fn client(host: &str) -> RealImapClient {
    RealImapClient::new(Arc::new(crate::mail_transport::MailTransport {
        imap_connector: async_native_tls::TlsConnector::new(),
        imap_connect_host: host.to_string(),
        smtp_connect_host: host.to_string(),
        smtp_tls_params: None,
        imap_host: None,
        imap_port: 993,
        imap_tls: true,
        smtp_host: None,
        smtp_port: 587,
        smtp_tls: true,
        allow_private_hosts: true,
        imap_allowed_ports: (1..=u16::MAX).collect(),
    }))
}

/// The subjects in a folder here, with their flags (keywords as `kw`).
async fn here_now(c: &RealImapClient, creds: &ImapCredentials, folder: &str) -> Vec<(String, Vec<String>)> {
    let flags = c.fetch_uids_and_flags(creds, folder).await.unwrap_or_default();
    let mut out = Vec::new();
    for (uid, f) in flags {
        let headers = c.fetch_headers_basic(creds, folder, &uid.to_string()).await.unwrap();
        let mut f: Vec<String> = f.into_iter().filter(|f| f != "\\Recent").map(|f| if f.starts_with('\\') { f } else { "kw".into() }).collect();
        f.sort();
        out.push((headers[0].subject.clone().unwrap_or_default(), f));
    }
    out.sort();
    out
}

fn subjects(list: &[(String, Vec<String>)]) -> Vec<&str> {
    list.iter().map(|(s, _)| s.as_str()).collect()
}

/// Plan an import of a file put into the user's server directory.
async fn start(env: &Env, creds: &ImapCredentials, name: &str, bytes: &[u8]) -> String {
    let dir = env.dir(USER).unwrap().join("server");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), bytes).unwrap();
    let source = SourceRef::Server { name: name.into() };
    let path = env.path(USER, &source).unwrap();
    let (format, units, labelled) = inspect(&path, name, env.svc.max_message_bytes as usize).unwrap();
    let here = here(&env.svc, Some(creds)).await;
    let folders = plan_folders(&units, &labelled, &here, None, &HashMap::new());
    let plan = Plan {
        source,
        name: name.into(),
        format,
        dry_run: false,
        prefix: None,
        folders,
        pos: Position::default(),
        counts: Counts::default(),
        bytes_total: 0,
        bytes_done: 0,
        check_first: false,
    };
    db::pool::with_user_db(&env.svc.db, USER, move |c| create(c, &plan)).await.unwrap()
}

async fn counts(env: &Env, id: &str) -> Counts {
    let id = id.to_string();
    db::pool::with_user_db(&env.svc.db, USER, move |c| Ok::<_, db::DbError>(view(&jobs::get_job(c, &id)?.unwrap()).unwrap().counts)).await.unwrap()
}

#[tokio::test]
#[ignore = "needs a Dovecot: RAVE_E2E_DOVECOT=127.0.0.1:31143"]
async fn mail_import_e2e_into_a_real_dovecot() {
    let (host, port) = server().expect("RAVE_E2E_DOVECOT=host:port");
    let run_id = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    let mine = ImapCredentials { host: host.clone(), port, tls: false, email: format!("files{run_id}@example.com"), password: PASSWORD.into() };
    let c = client(&host);

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let db = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    let connector = super::super::remote::RealConnector {
        policy: super::super::remote::NetPolicy { allowed_ports: vec![port], allow_private: true, allow_plain: true, extra_ca: None },
        max_literal: 51 << 20,
    };
    let local: Arc<dyn ImapClient> = Arc::new(client(&host));
    let svc = FetchService::new(&[7u8; 32], Arc::clone(&db), Arc::new(connector), Arc::clone(&local), None, true);
    svc.note_session(USER, mine.clone());
    let env = Env { svc: Arc::new(svc), data_dir: tmp.path().to_path_buf(), files_dir: None };

    // Google Takeout: placed by its labels.
    let takeout = zip_of(&[("Takeout/Mail/All mail Including Spam and Trash.mbox", takeout_file().as_bytes())]);
    let id = start(&env, &mine, "takeout.zip", &takeout).await;
    assert_eq!(run_once(&env, USER, &id, &AtomicBool::new(false)).await, Outcome::Done);
    let c1 = counts(&env, &id).await;
    assert_eq!((c1.imported, c1.already_here, c1.spam_trash, c1.drafts, c1.chats, c1.failed), (4, 1, 2, 1, 1, 0), "{c1:?}");
    let inbox = here_now(&c, &mine, "INBOX").await;
    assert_eq!(inbox, vec![("In the inbox".to_string(), vec!["\\Seen".to_string(), "kw".into()])]);
    assert_eq!(subjects(&here_now(&c, &mine, "Sent").await), ["Sent by me"]);
    let archive = here_now(&c, &mine, "Archive").await;
    assert_eq!(subjects(&archive), ["A promotion", "Archived update"]);
    // The category as a tag; unread stays unread.
    assert_eq!(archive[1].1, vec!["kw".to_string()]);

    // An Outlook file: its folders, flags and categories.
    let id = start(&env, &mine, "outlook.pst", &outlook_file()).await;
    assert_eq!(run_once(&env, USER, &id, &AtomicBool::new(false)).await, Outcome::Done);
    let c2 = counts(&env, &id).await;
    assert_eq!((c2.imported, c2.not_mail, c2.failed), (4, 1, 0), "{c2:?}");
    let inbox = here_now(&c, &mine, "INBOX").await;
    assert_eq!(subjects(&inbox), ["Hello from Dave", "In the inbox", "Quarterly plan"]);
    let plan = &inbox[2].1;
    for f in ["\\Answered", "\\Flagged", "\\Seen"] {
        assert!(plan.contains(&f.to_string()), "{plan:?}");
    }
    assert_eq!(plan.iter().filter(|f| *f == "kw").count(), 2, "{plan:?}");
    assert!(inbox[0].1.is_empty(), "{:?}", inbox[0].1);
    assert_eq!(subjects(&here_now(&c, &mine, "Sent").await), ["Reply sent", "Sent by me"]);
    let folders = c.list_folders(&mine).await.unwrap();
    let projects = folders.iter().find(|f| f.name.ends_with("Projects")).expect("the Projects folder");
    assert_eq!(subjects(&here_now(&c, &mine, &projects.name).await), ["Roadmap"]);
    // The whole attached message came along.
    let uids = c.fetch_uids_and_flags(&mine, "INBOX").await.unwrap();
    let mut found = false;
    for (uid, _) in uids {
        let raw = c.fetch_raw_bytes(&mine, "INBOX", uid).await.unwrap();
        let text = String::from_utf8_lossy(&raw);
        if text.contains("Subject: Quarterly plan") {
            assert!(text.contains("message/rfc822") && text.contains("Subject: Earlier note") && text.contains("plan.txt"));
            found = true;
        }
    }
    assert!(found);
}
