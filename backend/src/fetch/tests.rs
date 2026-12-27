//! Fetched mail and the server's sync: against the in-memory remote server
//! (rave-fetch's `fake`) and the mock local IMAP client, with the server's
//! side of fetching installed ([`super::Host`]).
use std::sync::Arc;
use std::time::Duration;

use super::cycle::run_account;
use super::fake::{service_with, FakeRemote};
use super::*;
use crate::db;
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
    ImapCredentials { host: "mail.here".into(), port: 993, tls: true, email: "anna@here".into(), password: "pw".into() }
}

fn fields(fetch_spam: bool, backfill: Option<u32>) -> AccountFields {
    AccountFields {
        name: "Gmail".into(),
        host: "imap.example.com".into(),
        port: 993,
        security: "tls".into(),
        username: "anna@gmail.example".into(),
        auth: "password".into(),
        fetch_spam,
        enabled: true,
        apply_filters: true,
        cleanup_days: None,
        backfill_days: backfill,
        local_login: "anna@here".into(),
        deliver_folder: None,
        mirror_deletes: None,
        flags_to_source: None,
        flags_from_source: None,
    }
}

/// Delivered mail wakes the user's sync worker, so it reaches the cache, the
/// counts and search within seconds without a Rave window (#172); a run
/// that delivers nothing leaves it be.
#[tokio::test]
async fn a_delivery_wakes_the_users_sync() {
    // A user of its own: the worker bells are process-wide.
    const WOKEN: &str = "ab12ee";
    install_host();
    let e = env();
    crate::auth::user_data::provision_user_data(e._tmp.path().to_str().unwrap(), WOKEN).unwrap();
    let remote = FakeRemote::new();
    let local = Arc::new(MockImapClient::new());
    let svc = service_with(Arc::clone(&e.db), remote.clone(), None, local.clone());
    svc.note_session(WOKEN, local_creds());
    let seal = svc.sealer(WOKEN);
    let f = fields(false, None);
    let id = db::pool::with_user_db(&svc.db, WOKEN, move |c| fa::insert_account_sealed(c, &f, |id| seal(id, b"secret"), now() - 3600)).await.unwrap();
    let account = svc.load(WOKEN, id).await.unwrap();
    let bell = crate::realtime::worker::test_bell(WOKEN);

    run_account(&svc, WOKEN, &account).await.unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(50), bell.notified()).await.is_err(), "nothing delivered");

    remote.add("INBOX", Some("<new@x>"), "New", 0, &[]);
    assert_eq!(run_account(&svc, WOKEN, &account).await.unwrap().fetched, 1);
    tokio::time::timeout(Duration::from_secs(1), bell.notified()).await.expect("the sync was rung");
}

