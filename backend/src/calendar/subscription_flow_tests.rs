//! Calendar subscriptions end to end against a local HTTP server standing in
//! for a calendar host (listed in the private-host allowlist as
//! `127.0.0.1/32`): conditional fetches, redirects, refusals, caps, and the
//! events the calendar then shows.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get as route_get;

use super::*;
use crate::calendar::http::{CalendarHttp, PrivateHosts};

const USER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Weekly at 09:00 Stockholm time through the spring change, one occurrence
/// moved, one excluded; and an all-day event.
const FEED: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//Fixtures//EN\r\nX-WR-CALNAME:Club fixtures\r\n\
BEGIN:VEVENT\r\nUID:training@example.com\r\nDTSTART;TZID=Europe/Stockholm:20270304T090000\r\nDTEND;TZID=Europe/Stockholm:20270304T100000\r\n\
RRULE:FREQ=WEEKLY;COUNT=5\r\nEXDATE;TZID=Europe/Stockholm:20270318T090000\r\nSUMMARY:Training\r\nLOCATION:Field 2\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:training@example.com\r\nRECURRENCE-ID;TZID=Europe/Stockholm:20270325T090000\r\nDTSTART;TZID=Europe/Stockholm:20270325T180000\r\n\
DTEND;TZID=Europe/Stockholm:20270325T190000\r\nSUMMARY:Training (evening)\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:cup@example.com\r\nDTSTART;VALUE=DATE:20270320\r\nSUMMARY:Cup day\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT1H\r\nEND:VALARM\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";

#[derive(Default)]
struct Hits {
    feed: AtomicUsize,
    not_modified: AtomicUsize,
}

async fn serve(hits: Arc<Hits>) -> String {
    let feed_hits = Arc::clone(&hits);
    let app = axum::Router::new()
        .route(
            "/feed.ics",
            route_get(move |headers: HeaderMap| {
                let hits = Arc::clone(&feed_hits);
                async move {
                    hits.feed.fetch_add(1, Ordering::SeqCst);
                    if headers.get("if-none-match").and_then(|v| v.to_str().ok()) == Some("\"v1\"") {
                        hits.not_modified.fetch_add(1, Ordering::SeqCst);
                        return StatusCode::NOT_MODIFIED.into_response();
                    }
                    ([("content-type", "text/calendar"), ("etag", "\"v1\"")], FEED).into_response()
                }
            }),
        )
        .route("/moved", route_get(|| async { (StatusCode::MOVED_PERMANENTLY, [("location", "/feed.ics")]) }))
        .route("/to-lan", route_get(|| async { (StatusCode::FOUND, [("location", "http://10.1.2.3/feed.ics")]) }))
        .route("/to-metadata", route_get(|| async { (StatusCode::FOUND, [("location", "http://169.254.169.254/latest/meta-data/")]) }))
        .route("/loop", route_get(|| async { (StatusCode::FOUND, [("location", "/loop")]) }))
        .route(
            "/big.ics",
            route_get(|| async {
                let mut body = String::from("BEGIN:VCALENDAR\r\n");
                body.push_str(&"X-FILLER:".repeat(MAX_BIG / 9));
                ([("content-type", "text/calendar")], body)
            }),
        )
        .route("/login", route_get(|| async { ([("content-type", "text/html")], "<html><body>Please sign in</body></html>") }))
        .route("/gone", route_get(|| async { StatusCode::GONE }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

/// A body over the 10 MB cap.
const MAX_BIG: usize = crate::calendar::http::MAX_BODY_BYTES + 1024;

struct Fixture {
    _tmp: tempfile::TempDir,
    pool: Arc<db::pool::DbPoolManager>,
    svc: Arc<Subscriptions>,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let pool = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    let http = CalendarHttp::new(PrivateHosts::parse("127.0.0.1/32").unwrap()).unwrap();
    let svc = Arc::new(Subscriptions::new(http, SecretBox::derive(&[3u8; 32], "calendar-source-secret", false), Arc::clone(&pool)));
    Fixture { _tmp: tmp, pool, svc }
}

impl Fixture {
    async fn add(&self, url: &str) -> i64 {
        let (url, host) = self.svc.check_url(url).unwrap();
        let svc = Arc::clone(&self.svc);
        db::pool::with_user_db(&self.pool, USER, move |c| subscriptions_insert(c, &host, svc, url)).await.unwrap()
    }

    /// One scheduled sync (as the supervisor runs it).
    async fn sync(&self, id: i64) -> Result<Synced, String> {
        assert!(self.svc.claim(USER, id));
        let r = self.svc.sync_claimed(USER, id).await;
        self.svc.release(USER, id);
        r
    }

    async fn view(&self, id: i64) -> SubscriptionView {
        db::pool::with_user_db(&self.pool, USER, move |c| get(c, id)).await.unwrap().unwrap()
    }

    async fn events(&self) -> Vec<db::calendar::CalendarEvent> {
        db::pool::with_user_db(&self.pool, USER, |c| super::super::store::events_in_range(c, "2027-01-01T00:00:00", "2027-12-31T00:00:00"))
            .await
            .unwrap()
    }
}

fn subscriptions_insert(c: &Connection, host: &str, svc: Arc<Subscriptions>, url: String) -> crate::db::DbResult<i64> {
    insert(c, host, host, &Changes::default(), move |id| svc.seal(USER, id, &url))
}

#[tokio::test]
async fn a_feed_is_fetched_expanded_and_then_asked_for_conditionally() {
    let hits = Arc::new(Hits::default());
    let base = serve(Arc::clone(&hits)).await;
    let f = fixture();
    // Through a redirect (followed, re-checked, not kept).
    let id = f.add(&format!("{base}/moved")).await;
    assert_eq!(f.sync(id).await.unwrap(), Synced::Updated { events: 5 });

    let v = f.view(id).await;
    assert_eq!((v.name.as_str(), v.status.as_str(), v.events, v.error.as_deref()), ("Club fixtures", "ok", 5, None));
    assert_eq!(v.host, "127.0.0.1");
    assert!(v.next_sync_at > now() + 5 * 3600, "next fetch about six hours away");

    let events = f.events().await;
    let mut training: Vec<(&str, &str)> =
        events.iter().filter(|e| e.title.starts_with("Training")).map(|e| (e.start_time.as_str(), e.title.as_str())).collect();
    training.sort();
    // 09:00 in Stockholm: 08:00Z before 28 March 2027, 07:00Z after; 18 March
    // excluded; 25 March moved to the evening.
    assert_eq!(
        training,
        [
            ("2027-03-04T08:00:00Z", "Training"),
            ("2027-03-11T08:00:00Z", "Training"),
            ("2027-03-25T17:00:00Z", "Training (evening)"),
            ("2027-04-01T07:00:00Z", "Training")
        ]
    );
    let cup = events.iter().find(|e| e.title == "Cup day").unwrap();
    assert_eq!((cup.start_time.as_str(), cup.end_time.as_str(), cup.all_day), ("2027-03-20T00:00:00", "2027-03-20T23:59:59", true));
    assert!(events.iter().all(|e| e.source == "subscription" && e.id.starts_with(&format!("cal:{}:", v.calendar_id))));

    // The feed's own alarms remind nobody.
    let due = db::pool::with_user_db(&f.pool, USER, |c| {
        let t = chrono::DateTime::parse_from_rfc3339("2027-03-04T06:00:00Z").unwrap().timestamp();
        super::super::store::due_reminders(c, t, t + 3 * 3600)
    })
    .await
    .unwrap();
    assert!(due.is_empty());

    // Again: the server answers 304 to the ETag, nothing changes.
    assert_eq!(f.sync(id).await.unwrap(), Synced::Unchanged);
    assert_eq!(hits.not_modified.load(Ordering::SeqCst), 1);
    assert_eq!(f.view(id).await.events, 5);

    // "Refresh now" runs, then refuses for a minute.
    assert!(f.svc.refresh_now(USER, id).await.is_ok());
    assert!(f.svc.refresh_now(USER, id).await.is_err());
}

#[tokio::test]
async fn refused_and_broken_feeds_keep_the_last_good_copy() {
    let hits = Arc::new(Hits::default());
    let base = serve(Arc::clone(&hits)).await;
    let f = fixture();
    let id = f.add(&format!("{base}/feed.ics")).await;
    f.sync(id).await.unwrap();
    assert_eq!(f.view(id).await.events, 5);

    for (path, code) in [
        ("/to-lan", codes::REFUSED),
        ("/to-metadata", codes::REFUSED),
        ("/loop", codes::REDIRECTS),
        ("/big.ics", codes::TOO_LARGE),
        ("/login", codes::NOT_CALENDAR),
        ("/gone", codes::NOT_FOUND),
    ] {
        let (url, host) = f.svc.check_url(&format!("{base}{path}")).unwrap();
        let sealed = f.svc.seal(USER, id, &url);
        db::pool::with_user_db(&f.pool, USER, move |c| update(c, id, &Changes::default(), Some((sealed, host)))).await.unwrap();
        assert!(f.sync(id).await.is_err(), "{path}");
        let v = f.view(id).await;
        assert_eq!((v.status.as_str(), v.error.as_deref()), ("error", Some(code)), "{path}");
        assert_eq!(v.events, 5, "{path}: the last good copy stays");
    }
    // Errors that will repeat wait the whole interval; others retry within minutes.
    let v = f.view(id).await;
    assert!(v.next_sync_at >= now() + 6 * 3600 - 5, "not_found waits the interval");
    // The LAN and metadata addresses were never contacted (only the fake was).
    assert_eq!(hits.feed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn private_hosts_need_the_allowlist() {
    let hits = Arc::new(Hits::default());
    let base = serve(Arc::clone(&hits)).await;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::auth::user_data::provision_user_data(&dir, USER).unwrap();
    let pool = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    // Nothing listed: the fake on loopback is refused before any request.
    let svc = Subscriptions::new(CalendarHttp::new(PrivateHosts::default()).unwrap(), SecretBox::derive(&[3u8; 32], "x", false), pool);
    assert_eq!(svc.check_url(&format!("{base}/feed.ics")).unwrap_err().code, codes::REFUSED);
    let http_named = base.replace("127.0.0.1", "localhost");
    assert_eq!(svc.check_url(&format!("{http_named}/feed.ics")).unwrap_err().code, codes::HTTP_NOT_ALLOWED);
    let https = base.replace("http://", "https://");
    assert_eq!(svc.check_url(&format!("{https}/feed.ics")).unwrap_err().code, codes::REFUSED);
    // A name that resolves to loopback is refused when it connects.
    let named = https.replace("127.0.0.1", "localhost");
    let err = svc.http.fetch(&format!("{named}/feed.ics"), &Validators::default()).await.unwrap_err();
    assert_eq!(err.code, codes::REFUSED);
    assert_eq!(hits.feed.load(Ordering::SeqCst), 0);
}
