//! The store of fetched S/MIME revocation lists: what is due when, what is
//! forgotten, what survives a restart, and a fetch from a local server
//! standing in for an authority's distribution point.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// An empty list by a test CA, due in 100 years (testdata/smime/make-crl.sh).
const TEST_CRL: &[u8] = include_bytes!("../testdata/smime/test.crl");
const URL: &str = "http://crl.example.com/mail-ca.crl";

fn store() -> (tempfile::TempDir, CrlStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = CrlStore::new(dir.path().to_path_buf());
    (dir, store)
}

#[test]
fn a_list_noted_when_a_message_is_opened_is_due_only_after_a_delay() {
    let (_dir, s) = store();
    let t = 1_000_000;
    s.note(URL, t);
    // Not at once: the fetch must not follow the opening of a message.
    assert!(s.due(t).is_empty());
    assert!(s.due(t + *NEW_DELAY_SECS.start() - 1).is_empty());
    assert_eq!(s.due(t + *NEW_DELAY_SECS.end()).len(), 1);
    // Nothing is fetched here, and nothing is at hand yet.
    assert!(s.crl(URL).is_none());
    // Noting it again changes nothing.
    s.note(URL, t + 10);
    assert_eq!(s.lock().len(), 1);
}

#[test]
fn a_fetched_list_is_due_again_at_least_daily_and_a_failure_backs_off() {
    let (_dir, s) = store();
    let t = 1_000_000;
    s.note(URL, t);
    let crl = Crl::from_bytes(TEST_CRL).unwrap();
    s.fetched(URL, TEST_CRL, crl, Validators { etag: Some("\"v1\"".into()), last_modified: None }, t).unwrap();
    assert!(s.crl(URL).is_some());
    // Its nextUpdate is a century away: due in a day.
    assert!(s.due(t + REFRESH_SECS - 1).is_empty());
    let due = s.due(t + REFRESH_SECS);
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].1.etag.as_deref(), Some("\"v1\""), "asked conditionally");
    // Failures: an hour, then two, the list kept meanwhile.
    let t2 = t + REFRESH_SECS;
    s.failed(URL, t2);
    assert!(s.due(t2 + RETRY_SECS - 1).is_empty());
    assert_eq!(s.due(t2 + RETRY_SECS).len(), 1);
    s.failed(URL, t2);
    assert!(s.due(t2 + RETRY_SECS * 2 - 1).is_empty());
    assert!(s.crl(URL).is_some());
    for _ in 0..20 {
        s.failed(URL, t2);
    }
    assert_eq!(s.due(t2 + REFRESH_SECS).len(), 1, "never more than a day");
    // Not modified: kept, due again in a day.
    s.unchanged(URL, t2);
    assert!(s.due(t2 + REFRESH_SECS - 1).is_empty());
}

#[test]
fn a_list_no_certificate_names_any_more_is_forgotten() {
    let (_dir, s) = store();
    let t = 1_000_000;
    s.note(URL, t);
    s.fetched(URL, TEST_CRL, Crl::from_bytes(TEST_CRL).unwrap(), Validators::default(), t).unwrap();
    let file = s.file_of(URL);
    assert!(file.exists());
    // Named again within the time: kept.
    s.note(URL, t + FORGET_AFTER_SECS - 10);
    let _ = s.due(t + FORGET_AFTER_SECS + 10);
    assert!(s.crl(URL).is_some());
    let _ = s.due(t + 2 * FORGET_AFTER_SECS);
    assert!(s.crl(URL).is_none());
    assert!(!file.exists());
}

#[test]
fn the_lists_kept_survive_a_restart_and_a_broken_file_is_fetched_again() {
    let (dir, s) = store();
    let t = 1_000_000;
    let other = "http://crl.example.com/other.crl";
    s.note(URL, t);
    s.note(other, t);
    s.fetched(URL, TEST_CRL, Crl::from_bytes(TEST_CRL).unwrap(), Validators::default(), t).unwrap();
    s.fetched(other, TEST_CRL, Crl::from_bytes(TEST_CRL).unwrap(), Validators { etag: Some("\"x\"".into()), last_modified: None }, t).unwrap();
    s.save_index().unwrap();
    std::fs::write(s.file_of(other), b"not a list").unwrap();

    let again = CrlStore::new(dir.path().to_path_buf());
    again.load();
    assert!(again.crl(URL).is_some());
    assert!(again.crl(other).is_none());
    let lock = again.lock();
    assert_eq!(lock[URL].rec.fetched_at, Some(t));
    assert_eq!((lock[other].rec.fetched_at, lock[other].rec.etag.clone()), (None, None), "fetched again, not conditionally");
    drop(lock);

    // A broken index: started over, not a failure.
    std::fs::write(dir.path().join("index.json"), b"{").unwrap();
    let fresh = CrlStore::new(dir.path().to_path_buf());
    fresh.load();
    assert!(fresh.lock().is_empty());
}

#[test]
fn not_more_lists_than_the_limit_are_kept() {
    let (_dir, s) = store();
    for i in 0..MAX_LISTS + 10 {
        s.note(&format!("http://crl.example.com/{i}.crl"), 1_000);
    }
    assert_eq!(s.lock().len(), MAX_LISTS);
    s.note(&format!("http://crl.example.com/{}", "a".repeat(rave_smime::MAX_CRL_URL_LEN)), 1_000);
    assert_eq!(s.lock().len(), MAX_LISTS);
}

#[tokio::test]
async fn a_due_list_is_fetched_through_the_guarded_client() {
    let hits = Arc::new(AtomicUsize::new(0));
    let h = Arc::clone(&hits);
    let app = axum::Router::new()
        .route(
            "/ca.crl",
            axum::routing::get(move || {
                let h = Arc::clone(&h);
                async move {
                    h.fetch_add(1, Ordering::Relaxed);
                    ([(axum::http::header::CONTENT_TYPE, "application/pkix-crl")], TEST_CRL)
                }
            }),
        )
        .route("/broken.crl", axum::routing::get(|| async { "<html>not a list</html>" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let (_dir, s) = store();
    let s = Arc::new(s);
    let (good, broken) = (format!("http://{addr}/ca.crl"), format!("http://{addr}/broken.crl"));
    let t = now() - *NEW_DELAY_SECS.end() - 1;
    s.note(&good, t);
    s.note(&broken, t);
    let agent = "Rave test";
    let accept = "application/pkix-crl";
    // Not allowed to reach the loopback address unless listed.
    let refused = CalendarHttp::for_signed_files(PrivateHosts::default(), agent, accept, rave_smime::MAX_CRL_BYTES).unwrap();
    run_once(&s, &refused).await;
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    assert!(s.crl(&good).is_none());
    // Listed: fetched, kept and saved; the page that is no list is not.
    let s2 = Arc::new(CrlStore::new(s.dir.clone()));
    s2.note(&good, t);
    s2.note(&broken, t);
    let listed = CalendarHttp::for_signed_files(PrivateHosts::parse("127.0.0.1/32").unwrap(), agent, accept, rave_smime::MAX_CRL_BYTES).unwrap();
    run_once(&s2, &listed).await;
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    assert_eq!(s2.crl(&good).unwrap().next_update(), Crl::from_bytes(TEST_CRL).unwrap().next_update());
    assert!(s2.crl(&broken).is_none());
    assert_eq!(s2.lock()[&broken].rec.failures, 1);
    assert!(s2.dir.join("index.json").exists());
    // Too large: refused.
    let small = CalendarHttp::for_signed_files(PrivateHosts::parse("127.0.0.1/32").unwrap(), agent, accept, 16).unwrap();
    assert!(small.fetch(&good, &Validators::default()).await.is_err());
}
