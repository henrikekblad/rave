//! App tokens: `rave_<id>_<secret>`, a narrow bearer credential a user makes
//! in Settings → Apps & access for a program of their own (the Linux badge
//! script, an AI agent, a phone's calendar app, a mounted drive), so it needs
//! neither the mail password nor a browser session. The id is
//! public (it names the row); the secret is 32 random bytes, base64url, shown
//! once and stored only as its SHA-256.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

/// OAuth access tokens (the server's `mcp::oauth` issues them): `rvat_` and
/// 32 random bytes.
pub const ACCESS_PREFIX: &str = "rvat_";

// The scopes and kinds of tokens, which the database's queries need too, are
// in rave-db (`db::token_scopes`); here at their old paths.
pub use rave_db::token_scopes::*;

/// The user is told this long before a token's end date (seconds; 3 days).
pub const EXPIRY_WARNING_SECS: i64 = 3 * 24 * 3600;

/// A token past its end date stays listed this long, then goes (30 days).
pub const EXPIRED_KEEP_SECS: i64 = 30 * 24 * 3600;

/// The latest end date a token may get (seconds ahead; about 10 years).
pub const MAX_EXPIRY_AHEAD_SECS: i64 = 10 * 366 * 24 * 3600;

/// Why an end date is refused: it has passed, or is absurdly far ahead.
pub fn expiry_problem(expires_at: i64, now: i64) -> Option<&'static str> {
    if expires_at <= now {
        Some("The expiry date has passed")
    } else if expires_at > now.saturating_add(MAX_EXPIRY_AHEAD_SECS) {
        Some("The expiry date is too far ahead")
    } else {
        None
    }
}

/// Whether going from end date `old` to `new` gives the token longer (a
/// later date, or none): like adding a scope, only after re-authentication.
pub fn expiry_widens(old: Option<i64>, new: Option<i64>) -> bool {
    match (old, new) {
        (Some(_), None) => true,
        (Some(o), Some(n)) => n > o,
        (None, _) => false,
    }
}

/// A new token: its id, the whole token (shown once) and the secret's hash.
pub struct Minted {
    pub id: String,
    pub token: String,
    pub secret_sha256: String,
}

pub fn mint() -> Minted {
    let mut id = [0u8; 9];
    let mut secret = [0u8; 32];
    rand::rng().fill_bytes(&mut id);
    rand::rng().fill_bytes(&mut secret);
    // Hex id: no '_' in it, so the token splits unambiguously.
    let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
    let secret = URL_SAFE_NO_PAD.encode(secret);
    Minted { token: format!("{PREFIX}{id}_{secret}"), secret_sha256: hash_secret(&secret), id }
}

pub fn hash_secret(secret: &str) -> String {
    Sha256::digest(secret.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// `(id, secret)` of a token in the `rave_<id>_<secret>` form.
pub fn parse(token: &str) -> Option<(&str, &str)> {
    let (id, secret) = token.strip_prefix(PREFIX)?.split_once('_')?;
    let hex = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    (hex(id) && !secret.is_empty() && secret.len() <= 128).then_some((id, secret))
}

/// Compare two hashes without stopping at the first difference.
pub fn same_hash(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Failed bearer authentications per client address: after `max` within
/// `window`, further failures from the address get 429 instead of 401 until
/// the window has passed. Only failures are throttled: a genuine token still
/// works from a blocked address, so guesses from someone sharing it (a NAT, a
/// proxy) cannot lock the token's owner out. Guessing a 256-bit secret is
/// hopeless anyway; this tells a misconfigured client to back off.
pub struct FailureLimiter {
    max: u32,
    window: Duration,
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

impl FailureLimiter {
    pub fn new(max: u32, window: Duration) -> Self {
        Self { max, window, failures: Mutex::new(HashMap::new()) }
    }

    pub fn blocked(&self, ip: IpAddr) -> bool {
        let map = self.failures.lock().unwrap();
        map.get(&ip).is_some_and(|(n, since)| *n >= self.max && since.elapsed() < self.window)
    }

    pub fn fail(&self, ip: IpAddr) {
        let mut map = self.failures.lock().unwrap();
        // Bounded: forget windows that are over once the map grows.
        if map.len() > 10_000 {
            map.retain(|_, (_, since)| since.elapsed() < self.window);
        }
        let entry = map.entry(ip).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= self.window {
            *entry = (0, Instant::now());
        }
        entry.0 += 1;
    }
}

/// Shared by the token and badge routes (an `Extension`): the failure
/// limiter, and revocations, so an open badge stream ends at once.
pub struct AppTokenState {
    pub limiter: FailureLimiter,
    revoked: broadcast::Sender<String>,
    /// How often an open stream sends a keep-alive (and checks its token).
    pub keepalive: Duration,
}

impl Default for AppTokenState {
    fn default() -> Self {
        Self {
            limiter: FailureLimiter::new(20, Duration::from_secs(600)),
            revoked: broadcast::channel(64).0,
            keepalive: Duration::from_secs(30),
        }
    }
}

impl AppTokenState {
    pub fn announce_revoked(&self, id: &str) {
        // No receiver: no stream open, nothing to end.
        let _ = self.revoked.send(id.to_string());
    }

    pub fn revocations(&self) -> broadcast::Receiver<String> {
        self.revoked.subscribe()
    }
}

/// A bearer token that checked out: genuine, not revoked, its user open.
#[derive(Debug, Clone)]
pub struct VerifiedToken {
    pub id: String,
    pub name: String,
    pub user_hash: String,
    pub login: String,
    pub scope: String,
    /// An OAuth access token (the server's `mcp::oauth`): the MCP URL it was
    /// issued for (RFC 8707). `None` for a `rave_` token.
    pub resource: Option<String>,
}

/// Why a bearer request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BearerRefusal {
    /// Too many failures from this address: 429.
    RateLimited,
    /// No token, a wrong or revoked one, or its user is shut down, disabled
    /// or has to change their password first: 401.
    Invalid,
    /// An agent token unused for [`MCP_IDLE_EXPIRY_SECS`], or a WebDAV app
    /// password unused for `FILES_WEBDAV_IDLE_DAYS`: 401 (the user makes a new one).
    Expired,
    /// An OAuth access token past its lifetime: 401 (the client refreshes it).
    AccessExpired,
    /// The token's (or the OAuth connection's) own end date, then (Unix
    /// seconds), has passed: 401 (the user makes a new one).
    ExpiredOn(i64),
}

/// Check `Authorization: Bearer rave_…` (the badge API and MCP share this),
/// or an OAuth access token (`rvat_…`, MCP only by its scopes): the token
/// exists and its secret matches, its user may still be read.
/// Failures count against the address's failure limiter, and once it is
/// blocked they are answered 429; a genuine token passes regardless. A
/// request without any `Authorization` header is no guess (an MCP client's
/// first request, which discovers OAuth from the 401): refused, not counted.
/// The scope is the caller's to check.
pub async fn verify_bearer(
    headers: &axum::http::HeaderMap,
    ip: IpAddr,
    state: &AppTokenState,
    server_db: &std::sync::Arc<rave_db::server::ServerDb>,
    pool: &rave_db::pool::DbPoolManager,
) -> Result<VerifiedToken, BearerRefusal> {
    if !headers.contains_key(axum::http::header::AUTHORIZATION) {
        return Err(BearerRefusal::Invalid);
    }
    let bearer = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    verify_token(bearer, ip, state, server_db, pool).await
}

/// [`verify_bearer`] for a token already taken from its header (`None`: a
/// header that held none, counted as a failure): WebDAV's Basic password.
pub async fn verify_token(
    bearer: Option<&str>,
    ip: IpAddr,
    state: &AppTokenState,
    server_db: &std::sync::Arc<rave_db::server::ServerDb>,
    pool: &rave_db::pool::DbPoolManager,
) -> Result<VerifiedToken, BearerRefusal> {
    let refuse = || {
        if state.limiter.blocked(ip) {
            return BearerRefusal::RateLimited;
        }
        state.limiter.fail(ip);
        BearerRefusal::Invalid
    };
    // An OAuth access token: found by its hash, with its connection.
    let mut resource = None;
    let stored = if let Some(token) = bearer.filter(|t| t.starts_with(ACCESS_PREFIX) && t.len() <= 256) {
        let hash = hash_secret(token);
        let found = rave_db::server::with_server_db(server_db, move |c| rave_db::oauth::find_access(c, &hash)).await.ok().flatten();
        let Some(access) = found else {
            tracing::debug!(%ip, "OAuth access token refused");
            return Err(refuse());
        };
        // The connection's end comes first: refreshing would not help.
        if let Some(at) = access.grant.expires_at.filter(|&at| past_expiry(Some(at), chrono::Utc::now().timestamp())) {
            return Err(BearerRefusal::ExpiredOn(at));
        }
        if access.expires_at <= chrono::Utc::now().timestamp() {
            return Err(BearerRefusal::AccessExpired);
        }
        resource = Some(access.resource);
        let mut grant = access.grant;
        // A token issued for fewer scopes: those the connection still has.
        if let Some(narrow) = &access.scope {
            grant.scope = grant.scope.split_whitespace().filter(|s| has_scope(narrow, s)).collect::<Vec<_>>().join(" ");
        }
        grant
    } else {
        let Some((id, hash)) = bearer.and_then(parse).map(|(id, secret)| (id.to_string(), hash_secret(secret))) else {
            return Err(refuse());
        };
        let stored = rave_db::server::with_server_db(server_db, move |c| rave_db::app_tokens::find(c, &id)).await.ok().flatten();
        // An OAuth connection is no rave_ token (its stored hash is empty anyway).
        let Some(stored) = stored.filter(|t| t.oauth_client_id.is_none() && same_hash(&t.secret_sha256, &hash)) else {
            tracing::debug!(%ip, "App token refused");
            return Err(refuse());
        };
        stored
    };
    // Genuine, but no longer good (not a guess, not counted): the user is
    // shut down or disabled, or an administrator set a new password the user
    // has to replace first.
    if pool.gate().is_closed(&stored.user_hash) || pool.flags().is_disabled(&stored.login) || pool.flags().must_change(&stored.login) {
        return Err(BearerRefusal::Invalid);
    }
    let now = chrono::Utc::now().timestamp();
    if let Some(at) = stored.expires_at.filter(|&at| past_expiry(Some(at), now)) {
        return Err(BearerRefusal::ExpiredOn(at));
    }
    if idle_expired(&stored.scope, stored.created_at, stored.last_used_at, now) {
        return Err(BearerRefusal::Expired);
    }
    Ok(VerifiedToken { id: stored.id, name: stored.name, user_hash: stored.user_hash, login: stored.login, scope: stored.scope, resource })
}

/// `last_used_at` is written at most this often (seconds).
const TOUCH_EVERY: i64 = 300;

/// Note a token's use (`last_used_at`, at most every [`TOUCH_EVERY`]): by
/// the unread badge, AI agents (the server's MCP) and WebDAV. Only logged when
/// it fails.
pub async fn touch(server_db: &std::sync::Arc<rave_db::server::ServerDb>, id: &str) {
    let (id, now) = (id.to_string(), chrono::Utc::now().timestamp());
    if let Err(e) = rave_db::server::with_server_db(server_db, move |c| rave_db::app_tokens::touch(c, &id, now, TOUCH_EVERY)).await {
        tracing::debug!(error = %e, "Could not note the app token's use");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minted_tokens_parse_and_hash() {
        let m = mint();
        let (id, secret) = parse(&m.token).unwrap();
        assert_eq!(id, m.id);
        assert!(secret.len() >= 43, "32 bytes of base64url");
        assert!(same_hash(&hash_secret(secret), &m.secret_sha256));
        assert!(!m.secret_sha256.contains(secret));
        assert_ne!(mint().token, m.token);
    }

    #[test]
    fn malformed_tokens_are_refused() {
        for bad in ["", "rave_", "rave__abc", "rave_abc_", "rav_abc_def", "rave_xyz_def", "Bearer rave_ab_cd"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        // The secret may contain '_' (base64url).
        assert_eq!(parse("rave_0a1b_c_d-e"), Some(("0a1b", "c_d-e")));
    }

    #[test]
    fn scopes_and_hashes() {
        assert!(has_scope("unread:read", SCOPE_UNREAD));
        assert!(has_scope("other unread:read", SCOPE_UNREAD));
        assert!(!has_scope("unread:readx", SCOPE_UNREAD));
        assert!(!same_hash("abcd", "abce"));
        assert!(!same_hash("abcd", "abc"));
    }

    #[test]
    fn mcp_scopes_are_kept_apart_from_the_badge_scope() {
        assert!(!is_mcp(SCOPE_UNREAD));
        // Tokens with only the newer scopes are agent tokens too (revoked on a password change).
        assert!(is_mcp(SCOPE_CONTACTS_READ) && is_mcp(SCOPE_CONTACTS_WRITE) && is_mcp(SCOPE_SETTINGS_READ));
        assert!(is_mcp("mail.read calendar.read"));
        assert_eq!(mcp_scope_list(&["calendar.read".into(), "mail.read".into(), "mail.read".into()]).unwrap(), "mail.read calendar.read");
        assert!(mcp_scope_list(&[]).is_err());
        assert!(mcp_scope_list(&[SCOPE_UNREAD.into()]).is_err(), "a badge scope never joins MCP scopes");
        assert!(mcp_scope_list(&["mail.read".into(), "mail.everything".into()]).is_err());
        assert!(widens("mail.read", "mail.read mail.send"));
        assert!(widens("mail.read calendar.read", "mail.send"), "a swap adds one");
        assert!(needs_recent_sign_in("mail.read mail.send".split_whitespace()));
        assert!(needs_recent_sign_in(["chat.send"].into_iter()) && needs_recent_sign_in([SCOPE_FILES_WRITE].into_iter()));
        assert!(!needs_recent_sign_in("mail.read mail.draft mail.organize calendar.write files.read".split_whitespace()));
        assert!(!widens("mail.read calendar.read", "mail.read"));
        assert!(!widens("mail.read", "mail.read"));
    }

    #[cfg(feature = "matrix")]
    #[test]
    fn chat_scopes_are_mcp_scopes() {
        assert!(is_mcp(SCOPE_CHAT_READ) && is_mcp(SCOPE_CHAT_SEND));
        assert_eq!(mcp_scope_list(&["chat.send".into(), "chat.read".into(), "mail.read".into()]).unwrap(), "mail.read chat.read chat.send");
    }

    #[test]
    fn kinds_and_end_dates() {
        assert_eq!(kind("mail.read", false), "agent");
        assert_eq!(kind("mail.read", true), "connection");
        assert_eq!(kind("calendar:dav files:webdav", false), "caldav");
        assert_eq!(kind("files:webdav", false), "webdav");
        assert_eq!(kind("contacts:dav", false), "caldav", "a phone's app password, calendars or contacts");
        assert_eq!(dav_scope_list("contacts:dav calendar:dav contacts:dav").unwrap(), "calendar:dav contacts:dav");
        assert!(is_app_password("contacts:dav") && is_carddav("files:webdav contacts:dav") && !is_caldav("contacts:dav"));
        assert_eq!(kind(SCOPE_UNREAD, false), "badge");
        assert!(!past_expiry(None, 100));
        assert!(!past_expiry(Some(101), 100));
        assert!(past_expiry(Some(100), 100));
        assert!(expiry_problem(100, 100).is_some(), "now is past");
        assert!(expiry_problem(101, 100).is_none());
        assert!(expiry_problem(100 + MAX_EXPIRY_AHEAD_SECS + 1, 100).is_some());
        assert!(expiry_widens(Some(10), None), "never ends: longer");
        assert!(expiry_widens(Some(10), Some(11)));
        assert!(!expiry_widens(Some(10), Some(9)));
        assert!(!expiry_widens(Some(10), Some(10)));
        assert!(!expiry_widens(None, Some(10)), "an end where there was none: shorter");
        assert!(!expiry_widens(None, None));
    }

    #[test]
    fn limiter_blocks_after_max_failures_per_address() {
        let l = FailureLimiter::new(3, Duration::from_secs(60));
        let (a, b): (IpAddr, IpAddr) = ("192.0.2.1".parse().unwrap(), "192.0.2.2".parse().unwrap());
        for _ in 0..3 {
            assert!(!l.blocked(a));
            l.fail(a);
        }
        assert!(l.blocked(a));
        assert!(!l.blocked(b));
        let l = FailureLimiter::new(1, Duration::from_millis(1));
        l.fail(a);
        std::thread::sleep(Duration::from_millis(5));
        assert!(!l.blocked(a), "the window passed");
    }

    #[test]
    fn agent_tokens_and_app_passwords_expire_when_idle() {
        let now = 1_000_000_000;
        let old = now - MCP_IDLE_EXPIRY_SECS - 1;
        assert!(idle_expired("mail.read", old, None, now), "never used");
        assert!(idle_expired("mail.read", old - 10, Some(old), now));
        assert!(!idle_expired("mail.read", old, Some(now - 10), now), "used lately");
        assert!(!idle_expired("mail.read", now - 10, None, now), "new");
        assert!(!idle_expired(SCOPE_UNREAD, old, None, now), "badge tokens never expire");
        // WebDAV app passwords: after their own limit, or never with 0.
        let day = 86_400;
        let webdav = |created: i64, used: Option<i64>, limit: i64| idle_expired_after(SCOPE_FILES_WEBDAV, created, used, now, limit);
        assert!(webdav(now - 91 * day, None, 90 * day), "never used");
        assert!(webdav(now - 400 * day, Some(now - 91 * day), 90 * day));
        assert!(!webdav(now - 400 * day, Some(now - 89 * day), 90 * day), "used lately");
        assert!(!webdav(now - 400 * day, Some(now - 89 * day), 0), "0: never");
        assert!(!webdav(now - 400 * day, None, 0));
        assert!(webdav(now - 400 * day, Some(now - 366 * day), 365 * day));
    }
}
