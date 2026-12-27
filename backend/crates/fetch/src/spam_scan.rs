//! Optional spam scanning of fetched mail with Rspamd (`RSPAMD_SCAN`).
//!
//! - Only mail fetched from another account's inbox, after the ledger has
//!   ruled out what came before and before it is delivered here (LMTP or IMAP
//!   APPEND, see `deliver`). Never the source's spam folder, a whole-account
//!   import or a file import, and never an account whose user turned it off
//!   (`db::fetch_accounts::spam_scan`).
//! - The message goes to Rspamd's `/checkv2` as it came from the source,
//!   with the envelope sender and the user's login as hints. Rspamd's verdict
//!   becomes two headers at the top of the message: [`SPAM_HEADER`] (`Yes` or
//!   `No`) and [`SCORE_HEADER`] (the score, and which scanner said what).
//!   Subject and body stay as they are.
//! - The headers are Rave's: any copy a message brings (a sender can write
//!   anything) is removed from every fetched message, scanned or not, before
//!   Rave adds its own.
//! - A verdict moves, rejects or deletes nothing and reports nothing to the
//!   source: the filter condition "Marked as spam" reads [`SPAM_HEADER`] and
//!   does what the user's rule says (Sieve when the server filters, Rave's own
//!   rules otherwise). Another scanner can set the same header later.
//! - Fail open: when Rspamd does not answer within
//!   `RSPAMD_SCAN_TIMEOUT_SECS`, is down or answers something else, the
//!   message is delivered without the headers. The first failure after a
//!   success is logged as a warning, the rest at debug level, and they are
//!   counted ([`Stats`]). After [`BREAK_AFTER`] failures in a row Rspamd is
//!   not asked for [`BREAK_FOR`] (mail goes on unscanned without waiting
//!   for the timeout each time); then it is tried again.
//! - Message bodies go only to the configured URL: no redirects followed, no
//!   `HTTP(S)_PROXY`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::deliver::strip_header;
use crate::config::AppConfig;

/// `Yes` when the scanner took the message for spam, else `No`; and its
/// value for spam (in the rave-sieve crate, whose Sieve code reads them too).
pub use rave_sieve::rules::{SPAM_HEADER, SPAM_YES};
/// The scanner's score and verdict, for people: `7.42 (rspamd: add header)`.
pub const SCORE_HEADER: &str = "X-Rave-Spam-Score";

/// Rspamd actions that mean spam. `soft reject` (greylisting, rate limits)
/// and `no action` do not.
const SPAM_ACTIONS: &[&str] = &["reject", "add header", "rewrite subject"];

/// Failures in a row after which Rspamd is not asked for a while.
pub const BREAK_AFTER: u32 = 5;
/// How long Rspamd is not asked after [`BREAK_AFTER`] failures in a row.
pub const BREAK_FOR: Duration = Duration::from_secs(60);

/// What Rspamd made of a message.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub spam: bool,
    pub score: f64,
    /// Rspamd's action (`no action`, `add header`, `reject`, ...).
    pub action: String,
}

/// Why a scan gave no verdict (the message is delivered unscanned).
#[derive(Debug, Clone, PartialEq)]
pub enum ScanError {
    /// No answer within the timeout.
    Timeout,
    /// No connection (Rspamd down, a wrong URL).
    Unreachable(String),
    /// An HTTP status other than 200.
    Status(u16),
    /// An answer that is not Rspamd's JSON.
    Invalid(String),
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScanError::Timeout => write!(f, "no answer in time"),
            ScanError::Unreachable(e) => write!(f, "unreachable: {e}"),
            ScanError::Status(s) => write!(f, "answered HTTP {s}"),
            ScanError::Invalid(e) => write!(f, "unexpected answer: {e}"),
        }
    }
}

/// Counts since the server started.
#[derive(Debug, Default)]
pub struct Stats {
    pub scanned: AtomicU64,
    pub spam: AtomicU64,
    /// Delivered unscanned because Rspamd failed.
    pub failed: AtomicU64,
}

/// The scanner of this server.
pub struct Scanner {
    /// `.../checkv2`.
    url: String,
    http: reqwest::Client,
    timeout: Duration,
    pub stats: Stats,
    /// The last scan failed: the next failure is not logged as a warning again.
    down: AtomicBool,
    /// Failures since the last answer.
    streak: AtomicU32,
    /// Not asked until then ([`BREAK_AFTER`] failures in a row).
    paused_until: Mutex<Option<Instant>>,
    break_for: Duration,
}

/// `/checkv2`'s answer, the parts Rave reads.
#[derive(Deserialize)]
struct CheckV2 {
    #[serde(default)]
    is_skipped: bool,
    /// The module that decided early (GTUBE, a settings rule, a
    /// multimap prefilter): its action stands although the rest was
    /// skipped.
    #[serde(default)]
    passthrough_module: Option<String>,
    #[serde(default)]
    score: f64,
    #[serde(default)]
    action: String,
}

impl Scanner {
    /// The scanner `RSPAMD_SCAN` asks for, or `None`.
    pub fn from_config(config: &AppConfig) -> Option<Scanner> {
        let base = config.rspamd_scan_url();
        if config.rspamd_scan && base.is_none() {
            tracing::warn!("RSPAMD_SCAN is on but neither RSPAMD_SCAN_URL nor RSPAMD_URL is set: fetched mail is not scanned");
        }
        Some(Scanner::new(&base?, config.rspamd_scan_timeout()))
    }

    /// A scanner for Rspamd's API at `base` (`http://rspamd:11334`).
    pub fn new(base: &str, timeout: Duration) -> Scanner {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(timeout)
            .timeout(timeout)
            .build()
            .unwrap_or_default();
        Scanner {
            url: format!("{}/checkv2", base.trim_end_matches('/')),
            http,
            timeout,
            stats: Stats::default(),
            down: AtomicBool::new(false),
            streak: AtomicU32::new(0),
            paused_until: Mutex::new(None),
            break_for: BREAK_FOR,
        }
    }

    /// Ask Rspamd about `raw`; `sender`: the envelope sender (may be empty),
    /// `rcpt`: the user's login here. `Ok(None)`: Rspamd skipped it
    /// without a decision (a verdict decided early, e.g. GTUBE's, counts).
    pub async fn check(&self, raw: &[u8], sender: &str, rcpt: &str) -> Result<Option<Verdict>, ScanError> {
        let mut req = self.http.post(&self.url).header("Content-Type", "message/rfc822");
        // Hints only (header values must be one clean line).
        let clean = |v: &str| v.trim().chars().all(|c| c.is_ascii_graphic()) && !v.trim().is_empty();
        if clean(sender) {
            req = req.header("From", sender.trim());
        }
        if clean(rcpt) {
            req = req.header("Rcpt", rcpt.trim());
        }
        let resp = req.body(raw.to_vec()).send().await.map_err(|e| {
            if e.is_timeout() { ScanError::Timeout } else { ScanError::Unreachable(e.without_url().to_string()) }
        })?;
        if !resp.status().is_success() {
            return Err(ScanError::Status(resp.status().as_u16()));
        }
        let body: CheckV2 = resp.json().await.map_err(|e| {
            if e.is_timeout() { ScanError::Timeout } else { ScanError::Invalid(e.without_url().to_string()) }
        })?;
        if body.is_skipped && body.passthrough_module.is_none() {
            return Ok(None);
        }
        if !body.score.is_finite() {
            return Err(ScanError::Invalid("score is not a number".into()));
        }
        let action = body.action.trim().to_ascii_lowercase();
        Ok(Some(Verdict { spam: SPAM_ACTIONS.contains(&action.as_str()), score: body.score, action }))
    }

    /// [`check`](Self::check), failing open: `None` when there is no
    /// verdict, the failure logged and counted.
    pub async fn scan(&self, raw: &[u8], sender: &str, rcpt: &str) -> Option<Verdict> {
        if self.paused_until.lock().unwrap().is_some_and(|t| Instant::now() < t) {
            self.stats.failed.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        match self.check(raw, sender, rcpt).await {
            Ok(v) => {
                self.streak.store(0, Ordering::Relaxed);
                *self.paused_until.lock().unwrap() = None;
                if self.down.swap(false, Ordering::Relaxed) {
                    tracing::info!("Spam scanning: Rspamd answers again");
                }
                self.stats.scanned.fetch_add(1, Ordering::Relaxed);
                if v.as_ref().is_some_and(|v| v.spam) {
                    self.stats.spam.fetch_add(1, Ordering::Relaxed);
                }
                v
            }
            Err(e) => {
                let failed = self.stats.failed.fetch_add(1, Ordering::Relaxed) + 1;
                if self.streak.fetch_add(1, Ordering::Relaxed) + 1 >= BREAK_AFTER {
                    *self.paused_until.lock().unwrap() = Some(Instant::now() + self.break_for);
                }
                if self.down.swap(true, Ordering::Relaxed) {
                    tracing::debug!(error = %e, failed, "Spam scanning: Rspamd failed, message delivered unscanned");
                } else {
                    tracing::warn!(
                        error = %e,
                        failed,
                        timeout_secs = self.timeout.as_secs(),
                        pause_after = BREAK_AFTER,
                        pause_secs = self.break_for.as_secs(),
                        "Spam scanning: Rspamd failed, fetched mail is delivered unscanned until it answers (after failures in a row it is not asked for a while)"
                    );
                }
                None
            }
        }
    }
}

/// The header lines for a verdict, to go at the top of the message.
pub fn headers(v: &Verdict) -> Vec<u8> {
    let action: String = v.action.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '_').take(40).collect();
    format!(
        "{SPAM_HEADER}: {}\r\n{SCORE_HEADER}: {:.2} (rspamd: {})\r\n",
        if v.spam { SPAM_YES } else { "No" },
        v.score,
        if action.is_empty() { "no action" } else { action.as_str() },
    )
    .into_bytes()
}

/// The message without any copy of Rave's spam headers (in the header
/// section only; the body is not touched).
pub fn strip_reserved(raw: Vec<u8>) -> Vec<u8> {
    strip_header(strip_header(raw, SPAM_HEADER), SCORE_HEADER)
}

/// A mock of Rspamd's `/checkv2` for tests.
#[cfg(test)]
pub mod mock {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};

    /// How the mock answers.
    #[derive(Debug, Clone)]
    pub enum Answer {
        /// This score and action.
        Verdict(f64, &'static str),
        /// `is_skipped: true`.
        Skipped,
        /// Decided early by GTUBE: `is_skipped: true` with `reject`.
        Gtube,
        /// After this long (longer than the test's timeout).
        Slow(Duration),
        /// This HTTP status.
        Status(u16),
        /// Not JSON.
        Garbage,
    }

    /// What the mock was sent: (`From`, `Rcpt`, body).
    pub type Seen = Arc<Mutex<Vec<(Option<String>, Option<String>, Vec<u8>)>>>;

    #[derive(Clone)]
    struct St {
        answer: Answer,
        seen: Seen,
    }

    async fn checkv2(State(st): State<St>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
        let h = |n: &str| headers.get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
        st.seen.lock().unwrap().push((h("from"), h("rcpt"), body.to_vec()));
        match st.answer {
            Answer::Verdict(score, action) => {
                axum::Json(serde_json::json!({ "is_skipped": false, "score": score, "required_score": 15.0, "action": action, "symbols": {} })).into_response()
            }
            Answer::Skipped => axum::Json(serde_json::json!({ "is_skipped": true, "score": 0.0, "action": "no action" })).into_response(),
            // As Rspamd 4.3 answers the GTUBE test string.
            Answer::Gtube => axum::Json(serde_json::json!({ "passthrough_module": "GTUBE", "is_skipped": true, "score": 15.0, "required_score": 15.0, "action": "reject" })).into_response(),
            Answer::Slow(d) => {
                tokio::time::sleep(d).await;
                axum::Json(serde_json::json!({ "score": 20.0, "action": "reject" })).into_response()
            }
            Answer::Status(s) => StatusCode::from_u16(s).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR).into_response(),
            Answer::Garbage => "<html>proxy error</html>".into_response(),
        }
    }

    /// Serve the mock on a free local port: its base URL and what it is sent.
    pub async fn serve(answer: Answer) -> (String, Seen) {
        let seen: Seen = Arc::default();
        let app = axum::Router::new().route("/checkv2", axum::routing::post(checkv2)).with_state(St { answer, seen: seen.clone() });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    /// A base URL nothing listens on.
    pub async fn closed() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{addr}")
    }
}

#[cfg(test)]
mod tests {
    use super::mock::{self, Answer};
    use super::*;

    const MSG: &[u8] = b"From: bob@example.com\r\nSubject: Hello\r\n\r\nHi Alice\r\n";

    fn scanner(url: &str) -> Scanner {
        Scanner::new(url, Duration::from_millis(500))
    }

    #[tokio::test]
    async fn spam_and_ham_by_rspamds_action() {
        let (url, seen) = mock::serve(Answer::Verdict(9.5, "add header")).await;
        let s = scanner(&url);
        let v = s.scan(MSG, "bounce@example.com", "alice@example.com").await.unwrap();
        assert_eq!(v, Verdict { spam: true, score: 9.5, action: "add header".into() });
        let (from, rcpt, body) = seen.lock().unwrap()[0].clone();
        assert_eq!((from.as_deref(), rcpt.as_deref(), body.as_slice()), (Some("bounce@example.com"), Some("alice@example.com"), MSG));

        for (action, spam) in [("reject", true), ("rewrite subject", true), ("no action", false), ("soft reject", false), ("greylist", false)] {
            let (url, _) = mock::serve(Answer::Verdict(1.0, action)).await;
            assert_eq!(scanner(&url).scan(MSG, "", "alice@example.com").await.map(|v| v.spam), Some(spam), "{action}");
        }
        assert_eq!(s.stats.scanned.load(Ordering::Relaxed), 1);
        assert_eq!(s.stats.spam.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn an_empty_sender_is_no_hint() {
        let (url, seen) = mock::serve(Answer::Verdict(0.0, "no action")).await;
        scanner(&url).scan(MSG, "", "alice@example.com").await.unwrap();
        assert_eq!(seen.lock().unwrap()[0].0, None);
    }

    #[tokio::test]
    async fn fails_open_on_timeout_down_errors_and_garbage() {
        let (slow, _) = mock::serve(Answer::Slow(Duration::from_secs(5))).await;
        let s = Scanner::new(&slow, Duration::from_millis(200));
        let started = std::time::Instant::now();
        assert_eq!(s.check(MSG, "", "alice@example.com").await, Err(ScanError::Timeout));
        assert!(started.elapsed() < Duration::from_secs(3), "the timeout holds");
        assert_eq!(s.scan(MSG, "", "alice@example.com").await, None);

        let s = scanner(&mock::closed().await);
        assert!(matches!(s.check(MSG, "", "a").await, Err(ScanError::Unreachable(_))));
        let (url, _) = mock::serve(Answer::Status(500)).await;
        assert_eq!(scanner(&url).check(MSG, "", "a").await, Err(ScanError::Status(500)));
        let (url, _) = mock::serve(Answer::Garbage).await;
        assert!(matches!(scanner(&url).check(MSG, "", "a").await, Err(ScanError::Invalid(_))));

        // Counted, and back when it answers.
        assert_eq!((s.scan(MSG, "", "a").await, s.scan(MSG, "", "a").await), (None, None));
        assert_eq!(s.stats.failed.load(Ordering::Relaxed), 2);
        assert!(s.down.load(Ordering::Relaxed));
    }

    #[tokio::test]
    async fn after_failures_in_a_row_rspamd_is_not_asked_for_a_while() {
        let (slow, seen) = mock::serve(Answer::Slow(Duration::from_secs(5))).await;
        let mut s = Scanner::new(&slow, Duration::from_millis(100));
        s.break_for = Duration::from_millis(400);
        for _ in 0..BREAK_AFTER {
            assert_eq!(s.scan(MSG, "", "a").await, None);
        }
        // Paused: no wait for the timeout, nothing sent.
        let started = std::time::Instant::now();
        for _ in 0..20 {
            assert_eq!(s.scan(MSG, "", "a").await, None);
        }
        assert!(started.elapsed() < Duration::from_millis(100));
        assert_eq!(seen.lock().unwrap().len(), BREAK_AFTER as usize);
        assert_eq!(s.stats.failed.load(Ordering::Relaxed), u64::from(BREAK_AFTER) + 20);
        // Tried again after the pause; one more failure pauses again.
        tokio::time::sleep(Duration::from_millis(450)).await;
        assert_eq!(s.scan(MSG, "", "a").await, None);
        assert_eq!(seen.lock().unwrap().len(), BREAK_AFTER as usize + 1);
        assert_eq!(s.scan(MSG, "", "a").await, None);
        assert_eq!(seen.lock().unwrap().len(), BREAK_AFTER as usize + 1);
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let (target, seen) = mock::serve(Answer::Verdict(9.0, "reject")).await;
        let app = axum::Router::new().route(
            "/checkv2",
            axum::routing::post(move || {
                let to = format!("{target}/checkv2");
                async move { axum::response::Redirect::temporary(&to) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        assert_eq!(scanner(&format!("http://{addr}")).check(MSG, "", "a").await, Err(ScanError::Status(307)));
        assert!(seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_skipped_message_gets_no_verdict() {
        let (url, _) = mock::serve(Answer::Skipped).await;
        assert_eq!(scanner(&url).check(MSG, "", "a").await, Ok(None));
    }

    #[tokio::test]
    async fn a_verdict_decided_early_counts() {
        let (url, _) = mock::serve(Answer::Gtube).await;
        let v = scanner(&url).check(MSG, "", "a").await.unwrap().expect("a verdict");
        assert!(v.spam, "{v:?}");
        assert_eq!(v.action, "reject");
    }

    #[test]
    fn headers_say_yes_or_no_with_the_score() {
        let v = Verdict { spam: true, score: 7.4199, action: "add header".into() };
        assert_eq!(headers(&v), b"X-Rave-Spam: Yes\r\nX-Rave-Spam-Score: 7.42 (rspamd: add header)\r\n".to_vec());
        let v = Verdict { spam: false, score: -0.5, action: "no action\r\nBcc: x".into() };
        assert_eq!(headers(&v), b"X-Rave-Spam: No\r\nX-Rave-Spam-Score: -0.50 (rspamd: no actionBcc x)\r\n".to_vec());
    }

    #[test]
    fn senders_copies_of_the_headers_go() {
        let raw = b"X-Rave-Spam: No\r\nFrom: bob@example.com\r\nx-rave-spam-score: -100\r\n folded\r\nSubject: s\r\n\r\nX-Rave-Spam: No\r\n".to_vec();
        assert_eq!(strip_reserved(raw), b"From: bob@example.com\r\nSubject: s\r\n\r\nX-Rave-Spam: No\r\n".to_vec());
    }

    #[test]
    fn scanning_is_off_unless_turned_on() {
        let mut c: AppConfig = figment::Figment::new().extract().unwrap();
        c.rspamd_url = Some("http://rspamd.example.com:11334".into());
        assert!(Scanner::from_config(&c).is_none());
        c.rspamd_scan = true;
        assert_eq!(Scanner::from_config(&c).unwrap().url, "http://rspamd.example.com:11334/checkv2");
    }
}
