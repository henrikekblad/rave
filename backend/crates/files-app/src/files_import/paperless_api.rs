//! The Paperless-ngx REST API as the import reads it
//! ([`super::paperless`]): read-only, with the user's API token
//! (`Authorization: Token …`).
//!
//! - **Targets**: public hosts over https; private ones (Paperless usually
//!   runs on the LAN) only when the administrator lists them in
//!   `FILES_IMPORT_ALLOWED_PRIVATE_HOSTS` (the format and rules of
//!   `CALENDAR_ALLOWED_PRIVATE_HOSTS`, `calendar::http`; plain http only to
//!   listed hosts). Names are checked again on every connect; redirects are
//!   not followed.
//! - **The token** is sealed with a key of the server's own (key file
//!   `files-import.key`) while the job needs it, and never logged, shown or
//!   put in an error: errors say only why (`connect`, `timeout`, `status
//!   502`), never the address or the token.
//! - **API versions**: the server's highest version (its `X-Api-Version`
//!   answer) up to [`MAX_VERSION`] is asked for; the shapes that changed
//!   between versions are read either way (tag `colour`/`color`, select
//!   options as text or `{id, label}`, `created` as a date or a time).

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::body::Bytes;
use futures::Stream;
use serde_json::Value;

use super::{Fail, FailKind};
use crate::calendar::http::{PolicyResolver, PrivateHosts, codes as fetch_codes};
use crate::secret_box::SecretBox;

/// The newest API version whose shapes the import knows.
pub const MAX_VERSION: u32 = 9;
/// Documents per listed page.
pub const PAGE_SIZE: u32 = 100;
/// Largest JSON answer read (a page of documents, a document with its text).
pub const MAX_JSON_BYTES: usize = 32 * 1024 * 1024;
/// Longest address accepted.
pub const MAX_URL_LEN: usize = 2048;
/// Longest token accepted (Paperless' are 40 hex digits).
pub const MAX_TOKEN_LEN: usize = 512;
/// Most items of a list read (tags, correspondents, ...).
const MAX_LIST: usize = 20_000;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// A download: no next bytes for this long fails.
const READ_TIMEOUT: Duration = Duration::from_secs(120);
/// A download (one document's original or archive copy) taking longer in all fails.
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// How long starting an import waits for the server to take the token.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(15);

/// Error codes of a Paperless import (`last_error_code`, the start route).
pub mod codes {
    /// The address is not one Rave may reach (private and not listed, plain http, not a URL).
    pub const URL_REFUSED: &str = "FILES_IMPORT_URL_REFUSED";
    /// Paperless does not take the token (401).
    pub const BAD_TOKEN: &str = "FILES_IMPORT_BAD_TOKEN";
    /// The token may not read documents (403).
    pub const FORBIDDEN: &str = "FILES_IMPORT_FORBIDDEN";
    /// The server could not be reached, or answered with an error or a redirect.
    pub const UNREACHABLE: &str = "FILES_IMPORT_UNREACHABLE";
    /// The answer is not Paperless-ngx's.
    pub const NOT_PAPERLESS: &str = "FILES_IMPORT_NOT_PAPERLESS";
    /// Resume needs the token again (the job no longer has it): start the import again.
    pub const TOKEN_NEEDED: &str = "FILES_IMPORT_TOKEN_NEEDED";
    /// Paperless import is not offered here (Files off, the demo).
    pub const UNAVAILABLE: &str = "FILES_IMPORT_UNAVAILABLE";
    /// Too many imports started (each asks the server) in a short time.
    pub const TOO_MANY: &str = "FILES_IMPORT_TOO_MANY";
}

/// Why a request failed. Never the address or the token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// `bad_url`, `refused`, `http_not_allowed` (`calendar::http::codes`).
    Url(&'static str),
    BadToken,
    Forbidden,
    NotFound,
    RateLimited(Option<i64>),
    /// `connect`, `timeout`, `tls`, `redirect`, `status <n>`.
    Unreachable(String),
    NotPaperless,
}

impl ApiError {
    /// The job's failure: what stops it, what waits.
    pub fn fail(&self) -> Fail {
        match self {
            ApiError::Url(code) => Fail::fatal(codes::URL_REFUSED, format!("The address is not allowed ({code})")),
            ApiError::BadToken => Fail::fatal(codes::BAD_TOKEN, "Paperless-ngx did not accept the token"),
            ApiError::Forbidden => Fail::fatal(codes::FORBIDDEN, "The token may not read the documents"),
            ApiError::NotFound => Fail::fatal(codes::NOT_PAPERLESS, "Not found: is this the address of Paperless-ngx?"),
            ApiError::RateLimited(after) => Fail { code: super::codes::RATE_LIMITED, message: "Paperless-ngx asked to wait".into(), kind: FailKind::RateLimited { retry_after: *after, daily: false } },
            // `(redirect)`, as every reason: the browser says it in its words.
            ApiError::Unreachable(why) if why == "redirect" => Fail::fatal(codes::UNREACHABLE, "Paperless-ngx could not be reached (redirect)"),
            ApiError::Unreachable(why) => Fail { code: codes::UNREACHABLE, message: format!("Paperless-ngx could not be reached ({why})"), kind: FailKind::Transient },
            ApiError::NotPaperless => Fail::fatal(codes::NOT_PAPERLESS, "The answer is not Paperless-ngx's"),
        }
    }

    /// The start route's error code.
    pub fn code(&self) -> &'static str {
        match self {
            ApiError::Url(_) => codes::URL_REFUSED,
            ApiError::BadToken => codes::BAD_TOKEN,
            ApiError::Forbidden => codes::FORBIDDEN,
            ApiError::NotFound | ApiError::NotPaperless => codes::NOT_PAPERLESS,
            ApiError::RateLimited(_) | ApiError::Unreachable(_) => codes::UNREACHABLE,
        }
    }
}

/// A connection: the server's address (without `/api`), the token and
/// the API version asked for.
#[derive(Clone)]
pub struct Conn {
    pub base: url::Url,
    pub token: String,
    pub version: Option<u32>,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn").field("host", &crate::webhooks::url_display(&self.base)).finish_non_exhaustive()
    }
}

/// The client: a guarded HTTP client, the private-hosts policy and the key
/// that seals tokens.
pub struct Paperless {
    client: reqwest::Client,
    stream_client: reqwest::Client,
    policy: Arc<PrivateHosts>,
    secrets: SecretBox,
}

static GLOBAL: OnceLock<Arc<Paperless>> = OnceLock::new();

/// The client, when Files is on and not in the demo.
pub fn global() -> Option<&'static Arc<Paperless>> {
    GLOBAL.get()
}

/// Set up the client (with FILES_ENABLED, not in DEMO_MODE).
pub fn init(config: &crate::config::AppConfig) -> Result<(), String> {
    if config.demo.mode || !config.files_enabled {
        return Ok(());
    }
    let policy = PrivateHosts::parse_for(&config.files_import_allowed_private_hosts, "FILES_IMPORT_ALLOWED_PRIVATE_HOSTS")?;
    if !policy.is_empty() {
        tracing::info!("Files imports may reach the private hosts in FILES_IMPORT_ALLOWED_PRIVATE_HOSTS");
    }
    let key = crate::link_proxy::load_or_create_key_file(&config.data_dir, "files-import.key")?;
    let _ = GLOBAL.set(Arc::new(Paperless::new(policy, &key)?));
    Ok(())
}

/// The client for tests: private hosts on 127.0.0.1 allowed.
#[cfg(any(test, feature = "test-support"))]
pub fn install_for_tests() -> &'static Arc<Paperless> {
    GLOBAL.get_or_init(|| Arc::new(Paperless::new(PrivateHosts::parse_for("127.0.0.1/32", "FILES_IMPORT_ALLOWED_PRIVATE_HOSTS").unwrap(), &[6u8; 32]).unwrap()))
}

fn aad(user: &str, job: &str) -> String {
    format!("paperless|{user}|{job}")
}

/// What the user typed as the server's address, made the base Rave adds
/// `/api/...` to: spaces, trailing slashes and a trailing `/api` gone.
pub fn base_of(raw: &str) -> String {
    let mut s = raw.trim().trim_end_matches('/').to_string();
    if s.to_ascii_lowercase().ends_with("/api") {
        s.truncate(s.len() - 4);
    }
    s.trim_end_matches('/').to_string()
}

/// The job's source key of an address: `paperless:` and the address as
/// checked, host in lower case.
pub fn source_of(url: &url::Url) -> String {
    format!("paperless:{}", url.as_str().trim_end_matches('/'))
}

impl Paperless {
    pub fn new(policy: PrivateHosts, file_key: &[u8]) -> Result<Self, String> {
        let policy = Arc::new(policy);
        let build = |timeout: Option<Duration>| {
            let mut b = crate::net_guard::guarded_client()
                .dns_resolver(Arc::new(PolicyResolver::new(Arc::clone(&policy))))
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(CONNECT_TIMEOUT)
                .min_tls_version(reqwest::tls::Version::TLS_1_2)
                .user_agent(format!("Rave/{}", rave_core::version::server()));
            b = match timeout {
                Some(t) => b.timeout(t),
                None => b.read_timeout(READ_TIMEOUT),
            };
            b.build().map_err(|e| format!("Paperless HTTP client: {e}"))
        };
        Ok(Paperless { client: build(Some(REQUEST_TIMEOUT))?, stream_client: build(None)?, policy, secrets: SecretBox::derive(file_key, "files-import-secret", false) })
    }

    /// Whether the administrator listed private hosts.
    pub fn allows_private(&self) -> bool {
        !self.policy.is_empty()
    }

    /// Check an address: https to a public host, or a host in
    /// FILES_IMPORT_ALLOWED_PRIVATE_HOSTS (http allowed there); no
    /// credentials, query or fragment.
    pub fn check_url(&self, raw: &str) -> Result<url::Url, ApiError> {
        check_url(&self.policy, raw)
    }

    /// Seal a token for job `job` of `user` (by the job's source key, so a
    /// token cannot be moved to another job's row).
    pub fn seal(&self, user: &str, source: &str, token: &str) -> Vec<u8> {
        self.secrets.seal(&aad(user, source), token.as_bytes())
    }

    pub fn open(&self, user: &str, source: &str, sealed: &[u8]) -> Option<String> {
        self.secrets.open(&aad(user, source), sealed).and_then(|(p, _)| String::from_utf8(p).ok())
    }

    fn api(conn: &Conn, path: &str) -> Result<url::Url, ApiError> {
        let mut base = conn.base.as_str().trim_end_matches('/').to_string();
        base.push_str("/api");
        base.push_str(path);
        url::Url::parse(&base).map_err(|_| ApiError::Url(fetch_codes::BAD_URL))
    }

    fn accept(conn: &Conn) -> String {
        match conn.version {
            Some(v) => format!("application/json; version={v}"),
            None => "application/json".to_string(),
        }
    }

    async fn send(&self, conn: &Conn, req: reqwest::RequestBuilder) -> Result<reqwest::Response, ApiError> {
        self.check_url(conn.base.as_str())?;
        let resp = req.header(reqwest::header::AUTHORIZATION, format!("Token {}", conn.token)).send().await.map_err(|e| classify(&e))?;
        status_fail(&resp)?;
        Ok(resp)
    }

    async fn get_json(&self, conn: &Conn, path: &str) -> Result<Value, ApiError> {
        let url = Self::api(conn, path)?;
        let resp = self.send(conn, self.client.get(url).header(reqwest::header::ACCEPT, Self::accept(conn))).await?;
        read_json(resp).await
    }

    /// Check the token (a page of one document) and learn the API version
    /// to ask for. Returns the connection to use and how many documents
    /// the token sees.
    pub async fn connect(&self, base: url::Url, token: &str) -> Result<(Conn, u64), ApiError> {
        let mut conn = Conn { base, token: token.to_string(), version: None };
        let url = Self::api(&conn, "/documents/?page_size=1&fields=id")?;
        let resp = self.send(&conn, self.client.get(url).header(reqwest::header::ACCEPT, "application/json")).await?;
        let version = resp
            .headers()
            .get("x-api-version")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|v| v.min(MAX_VERSION));
        let v = read_json(resp).await?;
        let count = v["count"].as_u64().ok_or(ApiError::NotPaperless)?;
        conn.version = version;
        Ok((conn, count))
    }

    /// Every item of a paged list (`/tags/`, `/correspondents/`, ...). A
    /// list the token may not read is `Forbidden`.
    pub async fn list_all(&self, conn: &Conn, path: &str) -> Result<Vec<Value>, ApiError> {
        let mut out = Vec::new();
        let mut page = 1u32;
        loop {
            let sep = if path.contains('?') { '&' } else { '?' };
            let v = self.get_json(conn, &format!("{path}{sep}page={page}&page_size={PAGE_SIZE}")).await?;
            let results = v["results"].as_array().ok_or(ApiError::NotPaperless)?;
            let n = results.len();
            out.extend(results.iter().cloned());
            if v["next"].is_null() || n == 0 || out.len() >= MAX_LIST {
                break;
            }
            page += 1;
        }
        Ok(out)
    }

    /// One page of documents (ids, titles, whether there is an archive copy),
    /// oldest first: the documents and whether there is another page.
    pub async fn documents_page(&self, conn: &Conn, page: u32) -> Result<(Vec<Value>, bool, u64), ApiError> {
        let path = format!(
            "/documents/?page={page}&page_size={PAGE_SIZE}&ordering=id&truncate_content=true&fields=id,title,original_file_name,archived_file_name,archive_serial_number,document_type,correspondent,created,notes"
        );
        let v = self.get_json(conn, &path).await?;
        let results = v["results"].as_array().ok_or(ApiError::NotPaperless)?.clone();
        Ok((results, !v["next"].is_null(), v["count"].as_u64().unwrap_or(0)))
    }

    /// A document with everything: its text, fields and notes.
    pub async fn document(&self, conn: &Conn, id: i64) -> Result<Value, ApiError> {
        self.get_json(conn, &format!("/documents/{id}/")).await
    }

    /// A document's notes (older servers do not list them with the document).
    pub async fn notes(&self, conn: &Conn, id: i64) -> Result<Vec<Value>, ApiError> {
        let v = self.get_json(conn, &format!("/documents/{id}/notes/")).await?;
        Ok(match v {
            Value::Array(a) => a,
            v => v["results"].as_array().cloned().unwrap_or_default(),
        })
    }

    /// A document's file details: sizes, checksums, whether it has an archive copy.
    pub async fn metadata(&self, conn: &Conn, id: i64) -> Result<Value, ApiError> {
        self.get_json(conn, &format!("/documents/{id}/metadata/")).await
    }

    /// The original (`original`) or the archive copy of a document, as it streams.
    pub async fn download(&self, conn: &Conn, id: i64, original: bool) -> Result<reqwest::Response, ApiError> {
        let path = if original { format!("/documents/{id}/download/?original=true") } else { format!("/documents/{id}/download/") };
        let url = Self::api(conn, &path)?;
        self.send(conn, self.stream_client.get(url)).await
    }
}

/// [`Paperless::check_url`] with a policy of the caller's.
pub fn check_url(policy: &PrivateHosts, raw: &str) -> Result<url::Url, ApiError> {
    let base = base_of(raw);
    if base.len() > MAX_URL_LEN {
        return Err(ApiError::Url(fetch_codes::BAD_URL));
    }
    let lower = base.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(ApiError::Url(fetch_codes::BAD_URL));
    }
    let url = crate::calendar::http::check_url(policy, &base).map_err(|f| ApiError::Url(f.code))?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ApiError::Url(fetch_codes::BAD_URL));
    }
    Ok(url)
}

fn status_fail(resp: &reqwest::Response) -> Result<(), ApiError> {
    let s = resp.status();
    if s.is_success() {
        return Ok(());
    }
    Err(match s.as_u16() {
        401 => ApiError::BadToken,
        403 => ApiError::Forbidden,
        404 => ApiError::NotFound,
        429 => ApiError::RateLimited(resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok())),
        300..=399 => ApiError::Unreachable("redirect".into()),
        n => ApiError::Unreachable(format!("status {n}")),
    })
}

fn classify(e: &reqwest::Error) -> ApiError {
    let mut chain = String::new();
    let mut cur: Option<&dyn std::error::Error> = std::error::Error::source(e);
    while let Some(x) = cur {
        chain.push_str(&x.to_string());
        chain.push(' ');
        cur = x.source();
    }
    if chain.contains(crate::calendar::http::REFUSED_MARK) {
        return ApiError::Url(fetch_codes::REFUSED);
    }
    if e.is_timeout() {
        return ApiError::Unreachable("timeout".into());
    }
    let lower = chain.to_ascii_lowercase();
    if lower.contains("certificate") || lower.contains("tls") {
        return ApiError::Unreachable("tls".into());
    }
    ApiError::Unreachable("connect".into())
}

async fn read_json(mut resp: reqwest::Response) -> Result<Value, ApiError> {
    let mut out = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(c)) => {
                if out.len() + c.len() > MAX_JSON_BYTES {
                    return Err(ApiError::NotPaperless);
                }
                out.extend_from_slice(&c);
            }
            Ok(None) => break,
            Err(e) => return Err(classify(&e)),
        }
    }
    serde_json::from_slice(&out).map_err(|_| ApiError::NotPaperless)
}

/// A download's body as it streams, for at most `limit` in all (besides
/// the client's wait for each next bytes); a failure says only why.
pub fn body_stream(resp: reqwest::Response, limit: Duration) -> impl Stream<Item = Result<Bytes, std::io::Error>> + Send + Unpin + 'static {
    let deadline = tokio::time::Instant::now() + limit;
    Box::pin(futures::stream::unfold(Some(resp), move |r| async move {
        let mut r = r?;
        match tokio::time::timeout_at(deadline, r.chunk()).await {
            Ok(Ok(Some(c))) => Some((Ok(c), Some(r))),
            Ok(Ok(None)) => None,
            Ok(Err(e)) => {
                let why = if e.is_timeout() { "timeout" } else { "connect" };
                Some((Err(std::io::Error::other(format!("the download broke off ({why})"))), None))
            }
            Err(_) => Some((Err(std::io::Error::other("the download took too long (timeout)")), None)),
        }
    }))
}

/// The type a download says it is (without parameters).
pub fn content_type(resp: &reqwest::Response) -> Option<String> {
    let ct = resp.headers().get(reqwest::header::CONTENT_TYPE)?.to_str().ok()?;
    let ct = ct.split(';').next()?.trim().to_ascii_lowercase();
    (!ct.is_empty() && ct.len() < 128).then_some(ct)
}
