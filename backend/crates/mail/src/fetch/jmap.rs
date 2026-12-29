//! Other accounts on JMAP servers (RFC 8620 core, RFC 8621 mail; #259):
//! Fastmail, Stalwart, Cyrus. A thin client of Rave's own over the guarded
//! HTTP client (no third-party JMAP crate: those bring an HTTP stack of their
//! own, past the SSRF guard, the byte limits and `TLS_CA_CERT_PATH`).
//!
//! - The session resource is found through `/.well-known/jmap` on the
//!   server typed (RFC 8620 2.2), or is the URL typed when it has a path.
//! - Sign-in with a password (Basic) or an API token (Bearer).
//! - Every URL the server names (the API, downloads, push) is checked like
//!   the one typed: https only (plain http with `FETCH_ALLOW_PLAIN_IMAP`, for
//!   test servers), port 443 or one in `FETCH_ALLOWED_PORTS`, no address on
//!   a private network unless `FETCH_ALLOW_PRIVATE_HOSTS` (names are checked
//!   as they resolve, inside the connection itself), never a cloud metadata
//!   address. Redirects are followed at most 5 times, each target checked.
//! - Answers are read up to a limit: [`MAX_JSON`] for JSON, the message limit
//!   for a message's download.
//! - The fetch code works with IMAP's folders and UIDs: [`super::jmap_session`]
//!   is a [`RemoteSession`](super::remote::RemoteSession) over this client,
//!   with synthetic UIDs kept in the account's database ([`UidStore`]).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::remote::{NetPolicy, RemoteLogin};
use super::{codes, FetchError};
use crate::error::ConnectError;

pub const CORE: &str = "urn:ietf:params:jmap:core";
pub const MAIL: &str = "urn:ietf:params:jmap:mail";
/// Sending (RFC 8621 7): Identity and EmailSubmission.
pub const SUBMISSION: &str = "urn:ietf:params:jmap:submission";

/// Most bytes of a JSON answer (the session resource, a request's answer):
/// an Email/query page of 10 000 ids or an Email/get of 500 headers is far less.
pub const MAX_JSON: usize = 16 << 20;
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Longest wait for the next bytes of an answer.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest a request may take, a message's download included (IMAP's body
/// FETCH has the same).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Longest URL accepted from the user or the server.
const MAX_URL_LEN: usize = 4096;

/// How a JMAP account signs in, besides [`RemoteLogin`]'s username and
/// password (the token, with `bearer`).
#[derive(Clone)]
pub struct JmapLogin {
    /// The session resource's URL.
    pub url: String,
    /// An API token sent as `Authorization: Bearer`; else Basic with the
    /// username and password.
    pub bearer: bool,
    /// Where the account's synthetic UIDs are kept.
    pub store: UidStore,
}

impl std::fmt::Debug for JmapLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JmapLogin").field("url", &self.url).field("bearer", &self.bearer).finish_non_exhaustive()
    }
}

/// The account's synthetic UIDs in its user's database (`rave_db::jmap_uids`).
#[derive(Clone)]
pub struct UidStore {
    pub db: Arc<rave_db::pool::DbPoolManager>,
    pub user_hash: String,
    pub account_id: i64,
}

fn db_failed(e: rave_db::DbError) -> FetchError {
    FetchError::new(codes::PROTOCOL, "The account's state could not be read or saved here").with_detail(e.to_string())
}

pub use rave_db::jmap_uids::{MailboxMap, MapChange};

impl UidStore {
    pub async fn mailbox(&self, mailbox: &str) -> Result<Option<MailboxMap>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::mailbox(c, a, &m)).await.map_err(db_failed)
    }

    pub async fn apply(&self, mailbox: &str, change: MapChange) -> Result<MailboxMap, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::apply(c, a, &m, &change)).await.map_err(db_failed)
    }

    pub async fn uids_after(&self, mailbox: &str, after: u32, limit: usize) -> Result<Vec<u32>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::uids_after(c, a, &m, after, limit))
            .await
            .map_err(db_failed)
    }

    pub async fn uids_between(&self, mailbox: &str, lo: u32, hi: u32) -> Result<Vec<u32>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::uids_between(c, a, &m, lo, hi))
            .await
            .map_err(db_failed)
    }

    pub async fn latest(&self, mailbox: &str, n: usize) -> Result<Vec<u32>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::latest(c, a, &m, n)).await.map_err(db_failed)
    }

    pub async fn at_positions(&self, mailbox: &str, seqs: Vec<u32>) -> Result<Vec<u32>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::at_positions(c, a, &m, &seqs))
            .await
            .map_err(db_failed)
    }

    pub async fn ids_of(&self, mailbox: &str, uids: Vec<u32>) -> Result<Vec<(u32, String)>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::ids_of(c, a, &m, &uids)).await.map_err(db_failed)
    }

    pub async fn uids_of(&self, mailbox: &str, ids: Vec<String>) -> Result<Vec<(String, u32)>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::uids_of(c, a, &m, &ids)).await.map_err(db_failed)
    }

    pub async fn all_ids(&self, mailbox: &str) -> Result<Vec<String>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::all_ids(c, a, &m)).await.map_err(db_failed)
    }

    pub async fn note_message_ids(&self, mailbox: &str, ids: Vec<(u32, String)>) -> Result<(), FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::note_message_ids(c, a, &m, &ids))
            .await
            .map_err(db_failed)
    }

    pub async fn emails_with_message_id(&self, message_id: &str) -> Result<Vec<String>, FetchError> {
        let (a, m) = (self.account_id, message_id.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::emails_with_message_id(c, a, &m))
            .await
            .map_err(db_failed)
    }

    pub async fn changed_since(&self, mailbox: &str, modseq: u64) -> Result<Vec<(u32, u64)>, FetchError> {
        let (a, m) = (self.account_id, mailbox.to_string());
        rave_db::pool::with_user_db(&self.db, &self.user_hash, move |c| rave_db::jmap_uids::changed_since(c, a, &m, modseq))
            .await
            .map_err(db_failed)
    }
}

/// What the client asks of the server, behind a trait so tests can use an
/// in-memory server.
#[async_trait]
pub trait Transport: Send + Sync {
    /// GET the session resource.
    async fn session(&self) -> Result<(String, Value), FetchError>;
    /// POST a request to the API URL.
    async fn api(&self, url: &str, request: &Value) -> Result<Value, FetchError>;
    /// GET a blob; `None` when it is longer than `max` bytes (no more than
    /// `max + 1` are read).
    async fn download(&self, url: &str, max: u64) -> Result<Option<Vec<u8>>, FetchError>;
    /// POST a blob (a message to send) to the upload URL: the server's
    /// answer, with its `blobId` (RFC 8620 6.1).
    async fn upload(&self, _url: &str, _content_type: &str, _bytes: &[u8]) -> Result<Value, FetchError> {
        Err(FetchError::new(codes::PROTOCOL, "No uploads here"))
    }
    /// Wait for the server to push an Email state of `account` other than
    /// `known` (EventSource at `url`, a template, RFC 8620 7.3) until `wait`
    /// passes or `wake` rings: the state pushed, or `None`. Without push,
    /// just waits.
    async fn wait_for_change(&self, _url: Option<&str>, _account: &str, _known: Option<&str>, wait: Duration, wake: &tokio::sync::Notify) -> Option<String> {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = wake.notified() => {}
        }
        None
    }
}

/// Seconds between the pings asked of an EventSource: well inside the
/// client's read timeout, so a quiet connection is not taken for a dead one.
const PING_SECS: u64 = 30;
/// Most bytes one pushed event may have (a state change is a few hundred).
const MAX_EVENT: usize = 64 << 10;

/// Reads a `text/event-stream` (the EventSource's) into the `data` of its
/// `state` events.
#[derive(Default)]
pub struct EventStream {
    buf: Vec<u8>,
    event: String,
    data: String,
}

impl EventStream {
    /// Take in bytes; the `data` of each `state` event they complete. `None`
    /// when a line runs past [`MAX_EVENT`].
    pub fn push(&mut self, bytes: &[u8]) -> Option<Vec<String>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(i) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=i).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                // The end of an event (an unnamed event is a "message").
                if self.event == "state" && !self.data.is_empty() {
                    out.push(std::mem::take(&mut self.data));
                }
                self.event.clear();
                self.data.clear();
            } else if let Some(v) = line.strip_prefix("event:") {
                self.event = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(v.strip_prefix(' ').unwrap_or(v));
            }
            if self.data.len() > MAX_EVENT {
                return None;
            }
        }
        if self.buf.len() > MAX_EVENT {
            return None;
        }
        Some(out)
    }
}

/// The Email state of `account` in a pushed StateChange, if it says one.
pub fn pushed_email_state(data: &str, account: &str) -> Option<String> {
    let v: Value = serde_json::from_str(data).ok()?;
    if v.get("@type").and_then(Value::as_str) != Some("StateChange") {
        return None;
    }
    v.get("changed")?.get(account)?.get("Email")?.as_str().map(str::to_string)
}

/// What the session resource says that the client needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub api_url: String,
    pub download_url: String,
    pub event_source_url: Option<String>,
    /// Where blobs (a message to send) are uploaded, a template.
    pub upload_url: Option<String>,
    /// The account with the mail (`primaryAccounts`).
    pub account_id: String,
    /// The account that sends (`primaryAccounts` for submission), when the
    /// server offers sending.
    pub submission_account: Option<String>,
    /// Objects one `/get` may ask for (`maxObjectsInGet`, at most 500 here).
    pub max_objects_in_get: usize,
    /// Method calls in one request (`maxCallsInRequest`, at most 16 here).
    pub max_calls: usize,
}

/// Read the session resource (fetched from `base`, against which relative
/// URLs in it are resolved).
pub fn parse_session(base: &str, v: &Value) -> Result<Session, FetchError> {
    let bad = |what: &str| FetchError::new(codes::PROTOCOL, "This is not a JMAP server for mail").with_detail(what.to_string());
    let caps = v.get("capabilities").and_then(Value::as_object).ok_or_else(|| bad("capabilities"))?;
    if !caps.contains_key(CORE) {
        return Err(bad("core"));
    }
    if !caps.contains_key(MAIL) {
        return Err(bad("mail"));
    }
    let primary = |cap: &str| {
        v.pointer(&format!("/primaryAccounts/{}", cap.replace('~', "~0").replace('/', "~1")))
            .and_then(Value::as_str)
            .filter(|a| !a.is_empty() && a.len() <= 255)
            .map(str::to_string)
    };
    let account_id = primary(MAIL).ok_or_else(|| bad("primaryAccounts"))?;
    // A server that offers sending names the account for it; one that names
    // none sends from the mail account. The mail account itself, when it may
    // send too (its accountCapabilities): the message to send is imported
    // there, and a submission names an Email of its own account.
    let mail_sends = v.pointer(&format!("/accounts/{}/accountCapabilities", account_id.replace('~', "~0").replace('/', "~1")))
        .and_then(Value::as_object)
        .is_some_and(|c| c.contains_key(SUBMISSION));
    let submission_account = caps
        .contains_key(SUBMISSION)
        .then(|| if mail_sends { account_id.clone() } else { primary(SUBMISSION).unwrap_or_else(|| account_id.clone()) });
    let base = reqwest::Url::parse(base).map_err(|_| bad("url"))?;
    let url = |key: &str| -> Option<String> {
        let raw = v.get(key)?.as_str()?;
        // A template's braces survive the join untouched.
        base.join(raw).ok().map(|u| u.to_string().replace("%7B", "{").replace("%7D", "}"))
    };
    let core = &caps[CORE];
    let limit = |key: &str, max: u64| core.get(key).and_then(Value::as_u64).unwrap_or(max).clamp(1, max) as usize;
    Ok(Session {
        api_url: url("apiUrl").ok_or_else(|| bad("apiUrl"))?,
        download_url: url("downloadUrl").ok_or_else(|| bad("downloadUrl"))?,
        event_source_url: url("eventSourceUrl"),
        upload_url: url("uploadUrl"),
        account_id,
        submission_account,
        max_objects_in_get: limit("maxObjectsInGet", 500),
        max_calls: limit("maxCallsInRequest", 16),
    })
}

/// A method call's error answer (RFC 8620 3.6.2).
#[derive(Debug, Clone, PartialEq)]
pub struct MethodError {
    pub kind: String,
    pub description: Option<String>,
}

impl MethodError {
    pub fn into_fetch(self) -> FetchError {
        let detail = match &self.description {
            Some(d) => format!("{}: {}", self.kind, d.chars().take(200).collect::<String>()),
            None => self.kind.clone(),
        };
        match self.kind.as_str() {
            "accountNotFound" | "forbidden" => FetchError::new(codes::REFUSED, "The other server refused this").with_detail(detail),
            // `is_throttled` waits these out instead of counting them as refusals.
            "serverUnavailable" | "rateLimit" => FetchError::new(codes::PROTOCOL, "The other server is busy; try again later").with_detail(detail),
            _ => FetchError::new(codes::PROTOCOL, "The other server answered with an error").with_detail(detail),
        }
    }
}

/// One request of several method calls; each answer's arguments, or its
/// error, in the order of the calls.
pub async fn call_all(t: &dyn Transport, api_url: &str, calls: &[(&str, Value)]) -> Result<Vec<Result<Value, MethodError>>, FetchError> {
    call_all_using(t, api_url, &[CORE, MAIL], calls).await
}

/// [`call_all`] with the capabilities named (sending needs [`SUBMISSION`],
/// which a server without it would refuse in every request).
pub async fn call_all_using(t: &dyn Transport, api_url: &str, using: &[&str], calls: &[(&str, Value)]) -> Result<Vec<Result<Value, MethodError>>, FetchError> {
    let method_calls: Vec<Value> = calls.iter().enumerate().map(|(i, (name, args))| json!([name, args, format!("c{i}")])).collect();
    let request = json!({ "using": using, "methodCalls": method_calls });
    let answer = t.api(api_url, &request).await?;
    let responses = answer
        .get("methodResponses")
        .and_then(Value::as_array)
        .ok_or_else(|| FetchError::new(codes::PROTOCOL, "The other server's answer has no methodResponses"))?;
    let mut out: Vec<Option<Result<Value, MethodError>>> = vec![None; calls.len()];
    for r in responses {
        let (Some(name), Some(args), Some(id)) = (r.get(0).and_then(Value::as_str), r.get(1), r.get(2).and_then(Value::as_str)) else {
            continue;
        };
        let Some(i) = id.strip_prefix('c').and_then(|n| n.parse::<usize>().ok()).filter(|i| *i < calls.len()) else { continue };
        // A call may get several answers (one with implicit calls); the one
        // named as the call, or its error, counts.
        if name == "error" {
            out[i] = Some(Err(MethodError {
                kind: args.get("type").and_then(Value::as_str).unwrap_or("serverFail").to_string(),
                description: args.get("description").and_then(Value::as_str).map(str::to_string),
            }));
        } else if name == calls[i].0 && out[i].is_none() {
            out[i] = Some(Ok(args.clone()));
        }
    }
    out.into_iter()
        .enumerate()
        .map(|(i, r)| r.ok_or_else(|| FetchError::new(codes::PROTOCOL, "The other server left a call unanswered").with_detail(calls[i].0.to_string())))
        .collect()
}

/// One method call.
pub async fn call(t: &dyn Transport, api_url: &str, name: &str, args: Value) -> Result<Value, FetchError> {
    call_all(t, api_url, &[(name, args)]).await?.pop().expect("one call").map_err(MethodError::into_fetch)
}

/// Expand an RFC 6570 level 1 template (the download and push URLs) with
/// these values, each percent-encoded.
pub fn expand(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), &pct(v));
    }
    out
}

fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The real thing: HTTP
// ---------------------------------------------------------------------------

/// Check a URL typed or named by the server before it is used (see the
/// module comment). Names are checked when they resolve ([`Resolver`]).
pub fn check_url(policy: &NetPolicy, raw: &str) -> Result<reqwest::Url, FetchError> {
    let bad = || FetchError::new(codes::INVALID, "Check this field").with_detail("jmap_url");
    if raw.len() > MAX_URL_LEN || raw.chars().any(char::is_control) {
        return Err(bad());
    }
    let url = reqwest::Url::parse(raw).map_err(|_| bad())?;
    match url.scheme() {
        "https" => {}
        "http" if policy.allow_plain => {}
        "http" => return Err(FetchError::new(codes::PLAIN_NOT_ALLOWED, "Unencrypted connections are not allowed")),
        _ => return Err(bad()),
    }
    // Credentials in the URL would go along to every redirect target.
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad());
    }
    let port = url.port_or_known_default().ok_or_else(bad)?;
    if port != 443 && !policy.allowed_ports.contains(&port) {
        return Err(FetchError::new(codes::PORT_NOT_ALLOWED, "This port is not allowed for other accounts").with_detail(port.to_string()));
    }
    let host = url.host_str().filter(|h| !h.is_empty()).ok_or_else(bad)?;
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>() {
        ip_allowed(policy.allow_private, ip).map_err(|_| host_not_allowed())?;
    }
    Ok(url)
}

fn host_not_allowed() -> FetchError {
    FetchError::new(codes::HOST_NOT_ALLOWED, "This address is on a private network")
}

/// Marks the resolver's refusals in reqwest's error chain.
const REFUSED_MARK: &str = "jmap host not allowed";

fn ip_allowed(allow_private: bool, ip: std::net::IpAddr) -> Result<(), ()> {
    // Cloud metadata endpoints never, also with private hosts allowed.
    if crate::net_guard::is_metadata_ip(ip) || (!allow_private && crate::net_guard::is_non_public_ip(ip)) {
        return Err(());
    }
    Ok(())
}

/// Resolves names inside reqwest's own connect and refuses addresses the
/// policy does not allow (no second lookup that could answer differently).
struct Resolver {
    allow_private: bool,
}

impl reqwest::dns::Resolve for Resolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let allow_private = self.allow_private;
        Box::pin(async move {
            let addrs = tokio::net::lookup_host(format!("{host}:0")).await?;
            let mut out = Vec::new();
            for addr in addrs {
                if ip_allowed(allow_private, addr.ip()).is_err() {
                    return Err(format!("{REFUSED_MARK}: {host}").into());
                }
                out.push(addr);
            }
            if out.is_empty() {
                return Err("the name does not resolve".into());
            }
            let addrs: reqwest::dns::Addrs = Box::new(out.into_iter());
            Ok(addrs)
        })
    }
}

/// What a failed request means for the user (never with the URL: its path
/// or query may be a secret).
fn http_failed(e: &reqwest::Error) -> FetchError {
    let mut chain = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        chain.push_str(": ");
        chain.push_str(&s.to_string());
        source = s.source();
    }
    let lower = chain.to_ascii_lowercase();
    if lower.contains(REFUSED_MARK) || lower.contains("jmap redirect refused") {
        return host_not_allowed();
    }
    let c = if e.is_timeout() {
        ConnectError::Timeout
    } else if lower.contains("certificate") || lower.contains("tls") || lower.contains("handshake") {
        ConnectError::TlsHandshake
    } else if lower.contains("connection refused") {
        ConnectError::ConnectionRefused
    } else {
        ConnectError::Unreachable
    };
    FetchError::new(c.code(), &c.to_string())
}

/// A refused login after a redirect to another host: the login did not go
/// along (reqwest drops the Authorization header when a redirect leaves the
/// host, so a server the request is sent on to never gets it), and the
/// refusal is not the user's password. This happens when a provider's
/// `/.well-known/jmap` on its web host sends on to its API host
/// (mail.example.com to api.example.com). Rave does not send the login on to
/// the other host by itself, which would hand it to wherever a redirect
/// points; the user enters the session's address at that host instead.
fn login_left_behind(asked: &reqwest::Url, at: &reqwest::Url, status: reqwest::StatusCode) -> Option<FetchError> {
    let moved = asked.host_str() != at.host_str() || asked.port_or_known_default() != at.port_or_known_default();
    let host = at.host_str()?;
    (moved && matches!(status.as_u16(), 401 | 403)).then(|| {
        FetchError::new(codes::JMAP_OTHER_HOST, "The server sends Rave on to another host, which does not get the login: enter the session's address there")
            .with_detail(host.to_string())
    })
}

/// A status other than success.
fn status_failed(status: reqwest::StatusCode) -> FetchError {
    match status.as_u16() {
        401 | 403 => FetchError::new(codes::AUTH_FAILED, "The other server rejected the login"),
        // `is_throttled` matches these words: waited out, not a refusal.
        429 | 503 => FetchError::new(codes::PROTOCOL, "The other server limits this account for now (rate limit); try again later")
            .with_detail(status.as_u16().to_string()),
        404 => FetchError::new(codes::PROTOCOL, "No JMAP server answers at this address").with_detail("404"),
        s => FetchError::new(codes::PROTOCOL, "The other server answered with an error").with_detail(format!("HTTP {s}")),
    }
}

/// JMAP over HTTPS.
pub struct HttpTransport {
    client: reqwest::Client,
    policy: NetPolicy,
    session_url: String,
    authorization: String,
}

impl HttpTransport {
    /// A client for `url`, signing in as `login` says (`bearer`: its
    /// password is an API token).
    pub fn new(policy: &NetPolicy, url: &str, username: &str, password: &str, bearer: bool) -> Result<Self, FetchError> {
        check_url(policy, url)?;
        let redirect_policy = policy.clone();
        let mut builder = crate::net_guard::guarded_client()
            .dns_resolver(Arc::new(Resolver { allow_private: policy.allow_private }))
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                if attempt.previous().len() >= MAX_REDIRECTS {
                    return attempt.error("too many redirects");
                }
                let from_https = attempt.previous().last().is_some_and(|u| u.scheme() == "https");
                match check_url(&redirect_policy, attempt.url().as_str()) {
                    Ok(u) if from_https && u.scheme() != "https" => attempt.error("jmap redirect refused: https to http"),
                    Ok(_) => attempt.follow(),
                    Err(_) => attempt.error("jmap redirect refused"),
                }
            }))
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent("Rave");
        if let Some(ca) = &policy.extra_ca {
            for cert in ca.reqwest_certs() {
                builder = builder.add_root_certificate(cert);
            }
        }
        let client = builder.build().map_err(|_| FetchError::new(codes::PROTOCOL, "The HTTP client could not be set up"))?;
        let authorization = if bearer {
            format!("Bearer {password}")
        } else {
            use base64::Engine;
            format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}")))
        };
        Ok(HttpTransport { client, policy: policy.clone(), session_url: url.to_string(), authorization })
    }

    async fn read(resp: reqwest::Response, max: usize) -> Result<Option<Vec<u8>>, FetchError> {
        if resp.content_length().is_some_and(|n| n > max as u64) {
            return Ok(None);
        }
        let mut resp = resp;
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| http_failed(&e))? {
            if bytes.len() + chunk.len() > max {
                return Ok(None);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Some(bytes))
    }

    async fn json(resp: reqwest::Response) -> Result<Value, FetchError> {
        let status = resp.status();
        if !status.is_success() {
            return Err(status_failed(status));
        }
        let body = Self::read(resp, MAX_JSON)
            .await?
            .ok_or_else(|| FetchError::new(codes::PROTOCOL, "The other server's answer is too large"))?;
        serde_json::from_slice(&body).map_err(|_| FetchError::new(codes::PROTOCOL, "The other server's answer is not JSON"))
    }
}

#[async_trait]
impl Transport for HttpTransport {
    async fn session(&self) -> Result<(String, Value), FetchError> {
        let url = check_url(&self.policy, &self.session_url)?;
        let resp = self
            .client
            .get(url.clone())
            .header(reqwest::header::AUTHORIZATION, &self.authorization)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| http_failed(&e))?;
        if let Some(e) = login_left_behind(&url, resp.url(), resp.status()) {
            return Err(e);
        }
        // Where the redirects (from /.well-known/jmap) ended: the session resource.
        let at = resp.url().to_string();
        Ok((at, Self::json(resp).await?))
    }

    async fn api(&self, url: &str, request: &Value) -> Result<Value, FetchError> {
        let url = check_url(&self.policy, url)?;
        let resp = self
            .client
            .post(url)
            .header(reqwest::header::AUTHORIZATION, &self.authorization)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "application/json")
            .body(request.to_string())
            .send()
            .await
            .map_err(|e| http_failed(&e))?;
        Self::json(resp).await
    }

    async fn wait_for_change(&self, url: Option<&str>, account: &str, known: Option<&str>, wait: Duration, wake: &tokio::sync::Notify) -> Option<String> {
        let push = async {
            let template = url?;
            let ping = PING_SECS.to_string();
            let url = check_url(&self.policy, &expand(template, &[("types", "Email"), ("closeafter", "no"), ("ping", &ping)])).ok()?;
            let mut resp = self
                .client
                .get(url)
                .header(reqwest::header::AUTHORIZATION, &self.authorization)
                .header(reqwest::header::ACCEPT, "text/event-stream")
                // Open as long as the wait (the client's own limit is a request's).
                .timeout(wait + Duration::from_secs(PING_SECS))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                tracing::debug!(status = resp.status().as_u16(), "Other accounts: the JMAP server's EventSource refused; checking on a timer");
                return None;
            }
            let mut events = EventStream::default();
            loop {
                let chunk = resp.chunk().await.ok()??;
                for data in events.push(&chunk)? {
                    // A server may push the state it has when the stream
                    // opens: news only when it is not the one looked at.
                    if let Some(state) = pushed_email_state(&data, account).filter(|s| Some(s.as_str()) != known) {
                        return Some(state);
                    }
                }
            }
        };
        // Push that fails (a server without it, a dropped stream) leaves the
        // rest of the wait to the timer: the next check still comes.
        let pushed = tokio::select! {
            p = push => p,
            _ = tokio::time::sleep(wait) => return None,
            _ = wake.notified() => return None,
        };
        if pushed.is_none() {
            tokio::select! {
                _ = tokio::time::sleep(wait.min(super::remote::DEFAULT_POLL)) => {}
                _ = wake.notified() => {}
            }
        }
        pushed
    }

    async fn upload(&self, url: &str, content_type: &str, bytes: &[u8]) -> Result<Value, FetchError> {
        let url = check_url(&self.policy, url)?;
        let resp = self
            .client
            .post(url)
            .header(reqwest::header::AUTHORIZATION, &self.authorization)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .header(reqwest::header::ACCEPT, "application/json")
            .body(bytes.to_vec())
            .send()
            .await
            .map_err(|e| http_failed(&e))?;
        Self::json(resp).await
    }

    async fn download(&self, url: &str, max: u64) -> Result<Option<Vec<u8>>, FetchError> {
        let url = check_url(&self.policy, url)?;
        let resp = self
            .client
            .get(url)
            .header(reqwest::header::AUTHORIZATION, &self.authorization)
            .send()
            .await
            .map_err(|e| http_failed(&e))?;
        if !resp.status().is_success() {
            return Err(status_failed(resp.status()));
        }
        Self::read(resp, usize::try_from(max).unwrap_or(usize::MAX)).await
    }
}

/// The session resource for what the user typed: the URL as it is when it
/// has a path, else `/.well-known/jmap` on that server (a server name alone
/// is taken as https). Returns where the session resource is (after the
/// server's redirects) and what it says. A refused login is
/// [`codes::AUTH_FAILED`].
pub async fn discover(policy: &NetPolicy, typed: &str, login: &RemoteLogin, bearer: bool) -> Result<(String, Session), FetchError> {
    let url = session_url_for(typed).ok_or_else(|| FetchError::new(codes::INVALID, "Check this field").with_detail("jmap_url"))?;
    let t = HttpTransport::new(policy, &url, &login.username, &login.password, bearer)?;
    let (at, v) = t.session().await?;
    let session = parse_session(&at, &v)?;
    check_url(policy, &session.api_url)?;
    Ok((at, session))
}

/// The URL to ask for the session resource (see [`discover`]); `None` when
/// what was typed is no URL.
pub fn session_url_for(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.len() > MAX_URL_LEN {
        return None;
    }
    let with_scheme = if typed.contains("://") { typed.to_string() } else { format!("https://{typed}") };
    let mut url = reqwest::Url::parse(&with_scheme).ok()?;
    url.host_str()?;
    if url.path().trim_matches('/').is_empty() {
        url.set_path("/.well-known/jmap");
    }
    url.set_fragment(None);
    Some(url.to_string())
}

/// The host and port of a session URL (stored with the account, as an IMAP
/// account's server is).
pub fn host_port(url: &str) -> Option<(String, u16)> {
    let u = reqwest::Url::parse(url).ok()?;
    Some((u.host_str()?.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase(), u.port_or_known_default()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> NetPolicy {
        NetPolicy { allowed_ports: vec![993, 143], allow_private: false, allow_plain: false, extra_ca: None }
    }

    #[test]
    fn a_login_refused_after_a_redirect_to_another_host_says_so() {
        let u = |s: &str| reqwest::Url::parse(s).unwrap();
        let asked = u("https://mail.example.com/.well-known/jmap");
        let e = login_left_behind(&asked, &u("https://api.example.com/jmap/session"), reqwest::StatusCode::UNAUTHORIZED).unwrap();
        assert_eq!((e.code, e.detail.as_deref()), (codes::JMAP_OTHER_HOST, Some("api.example.com")));
        assert!(login_left_behind(&asked, &u("https://mail.example.com:8443/jmap"), reqwest::StatusCode::FORBIDDEN).is_some(), "another port");
        // On the same host the login went along: a wrong password.
        assert!(login_left_behind(&asked, &u("https://mail.example.com/jmap/session"), reqwest::StatusCode::UNAUTHORIZED).is_none());
        assert!(login_left_behind(&asked, &u("https://api.example.com/jmap/session"), reqwest::StatusCode::OK).is_none());
    }

    #[test]
    fn the_session_url_is_found_from_what_was_typed() {
        assert_eq!(session_url_for("mail.example.com").as_deref(), Some("https://mail.example.com/.well-known/jmap"));
        assert_eq!(session_url_for(" https://mail.example.com/ ").as_deref(), Some("https://mail.example.com/.well-known/jmap"));
        assert_eq!(session_url_for("https://api.example.com/jmap/session").as_deref(), Some("https://api.example.com/jmap/session"));
        assert_eq!(session_url_for("https://mail.example.com:8443").as_deref(), Some("https://mail.example.com:8443/.well-known/jmap"));
        assert_eq!(session_url_for(""), None);
        assert_eq!(host_port("https://Mail.Example.com/jmap/session"), Some(("mail.example.com".into(), 443)));
    }

    #[test]
    fn urls_are_checked_against_the_policy() {
        let p = policy();
        assert!(check_url(&p, "https://mail.example.com/jmap").is_ok());
        assert_eq!(check_url(&p, "http://mail.example.com/jmap").unwrap_err().code, codes::PLAIN_NOT_ALLOWED);
        assert_eq!(check_url(&p, "https://mail.example.com:8080/").unwrap_err().code, codes::PORT_NOT_ALLOWED);
        assert!(check_url(&p, "https://mail.example.com:993/").is_ok(), "a port the admin allows");
        assert_eq!(check_url(&p, "https://10.0.0.5/jmap").unwrap_err().code, codes::HOST_NOT_ALLOWED);
        assert_eq!(check_url(&p, "https://[::1]/jmap").unwrap_err().code, codes::HOST_NOT_ALLOWED);
        assert_eq!(check_url(&p, "https://alice:pw@mail.example.com/").unwrap_err().code, codes::INVALID);
        assert_eq!(check_url(&p, "ftp://mail.example.com/").unwrap_err().code, codes::INVALID);
        let open = NetPolicy { allow_private: true, allow_plain: true, allowed_ports: vec![8080], ..p };
        assert!(check_url(&open, "http://10.0.0.5:8080/jmap").is_ok());
        // Cloud metadata never, private hosts allowed or not.
        assert_eq!(check_url(&open, "http://169.254.169.254:8080/").unwrap_err().code, codes::HOST_NOT_ALLOWED);
    }

    #[test]
    fn the_session_resource_is_read() {
        let v = json!({
            "capabilities": { CORE: { "maxObjectsInGet": 1000, "maxCallsInRequest": 8 }, MAIL: {} },
            "primaryAccounts": { MAIL: "a1" },
            "apiUrl": "/jmap/api",
            "downloadUrl": "https://mail.example.com/jmap/download/{accountId}/{blobId}/{name}?accept={type}",
            "eventSourceUrl": "https://mail.example.com/jmap/eventsource?types={types}&closeafter={closeafter}&ping={ping}",
        });
        let s = parse_session("https://mail.example.com/jmap/session", &v).unwrap();
        assert_eq!(s.api_url, "https://mail.example.com/jmap/api");
        assert_eq!((s.upload_url.as_deref(), s.submission_account.as_deref()), (None, None), "no sending offered");
        assert_eq!(s.account_id, "a1");
        assert_eq!((s.max_objects_in_get, s.max_calls), (500, 8));
        assert_eq!(
            expand(&s.download_url, &[("accountId", "a1"), ("blobId", "b/2"), ("name", "message.eml"), ("type", "message/rfc822")]),
            "https://mail.example.com/jmap/download/a1/b%2F2/message.eml?accept=message%2Frfc822"
        );
        // Sending: the mail account when it may send itself, else the one named for it.
        let mut sends = json!({
            "capabilities": { CORE: {}, MAIL: {}, SUBMISSION: {} },
            "accounts": { "a1": { "accountCapabilities": { MAIL: {}, SUBMISSION: {} } }, "a2": { "accountCapabilities": { SUBMISSION: {} } } },
            "primaryAccounts": { MAIL: "a1", SUBMISSION: "a2" },
            "apiUrl": "/a", "downloadUrl": "/d",
        });
        assert_eq!(parse_session("https://mail.example.com/", &sends).unwrap().submission_account.as_deref(), Some("a1"));
        sends["accounts"]["a1"]["accountCapabilities"] = json!({ MAIL: {} });
        assert_eq!(parse_session("https://mail.example.com/", &sends).unwrap().submission_account.as_deref(), Some("a2"));
        let no_mail = json!({ "capabilities": { CORE: {} }, "primaryAccounts": {}, "apiUrl": "/a", "downloadUrl": "/d" });
        assert_eq!(parse_session("https://mail.example.com/", &no_mail).unwrap_err().detail.as_deref(), Some("mail"));
    }

    #[test]
    fn pushed_state_changes_are_read() {
        let mut s = EventStream::default();
        assert_eq!(s.push(b"event: ping\ndata: {\"interval\":30}\n\n").unwrap(), Vec::<String>::new());
        let change = r#"{"@type":"StateChange","changed":{"a1":{"Email":"s9","Mailbox":"m2"}}}"#;
        let (first, rest) = change.split_at(20);
        assert!(s.push(format!("event: state\r\ndata: {first}").as_bytes()).unwrap().is_empty(), "not complete yet");
        let got = s.push(format!("{rest}\r\n\r\n").as_bytes()).unwrap();
        assert_eq!(got, vec![change.to_string()]);
        assert_eq!(pushed_email_state(&got[0], "a1").as_deref(), Some("s9"));
        assert_eq!(pushed_email_state(&got[0], "other"), None);
        assert_eq!(pushed_email_state(r#"{"@type":"StateChange","changed":{"a1":{"Mailbox":"m3"}}}"#, "a1"), None);
        assert!(s.push(&vec![b'x'; MAX_EVENT + 1]).is_none(), "a line without end is refused");
    }

    #[test]
    fn method_errors_say_what_failed() {
        let e = MethodError { kind: "serverUnavailable".into(), description: None }.into_fetch();
        assert!(super::super::is_throttled(&e), "waited out");
        assert_eq!(MethodError { kind: "forbidden".into(), description: None }.into_fetch().code, codes::REFUSED);
        assert!(super::super::is_throttled(&status_failed(reqwest::StatusCode::TOO_MANY_REQUESTS)));
        assert_eq!(status_failed(reqwest::StatusCode::UNAUTHORIZED).code, codes::AUTH_FAILED);
    }
}
