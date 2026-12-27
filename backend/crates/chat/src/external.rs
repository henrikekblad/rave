//! External Matrix accounts (docs/design/matrix-chat.md §4): a user's own
//! account on another homeserver (matrix.org, a company's server), connected
//! next to the internal-mode account; a user may have both.
//!
//! - **Discovery:** a Matrix ID (`@anna:example.org`), server name or URL →
//!   `.well-known/matrix/client` → homeserver; then what it offers: OAuth 2.0
//!   (next-gen auth, Matrix 1.15), password login, simplified sliding sync.
//!   Servers without sliding sync are not supported (§14a).
//! - **OAuth, browser:** the Rave server is the OAuth client: dynamic client
//!   registration per sign-in (public client, PKCE), redirect to
//!   `<origin>/api/chat/connect/oauth/callback`. The pending sign-in (its SDK
//!   client and store) waits here for at most [`PENDING_TTL`], tied to the
//!   browser by a nonce cookie (the session cookie is SameSite=Strict and does
//!   not come back with the homeserver's redirect).
//! - **OAuth, device code (RFC 8628):** for installs without a public https
//!   origin: Rave shows a code and a link, the user approves on any device,
//!   Rave polls the token endpoint. matrix-sdk 0.20 keeps its device-code
//!   calls private (they serve QR login), so the two requests are made here.
//! - **Password:** legacy login; the password is used once and not kept.
//! - Tokens stay on the server, sealed like the internal session (`session.bin`
//!   in `matrix-ext/`), and are sealed again on every refresh.
//! - **Network guard:** every request for an external account (the SDK's
//!   too) goes through [`Net`]: names resolve only to public addresses unless
//!   listed in `MATRIX_ALLOWED_PRIVATE_HOSTS` (same syntax as
//!   `CALENDAR_ALLOWED_PRIVATE_HOSTS`); plain http only to listed hosts;
//!   redirects are checked the same way.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use matrix_sdk::authentication::oauth::registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType};
use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};
use matrix_sdk::utils::UrlOrQuery;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::reqwest;
use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{DeviceId, OwnedDeviceId, OwnedUserId};
use matrix_sdk::{AuthSession, Client, SessionMeta, SessionTokens};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::host::AddressGuard;
use crate::{Account, MatrixManager};

/// Where the homeserver sends the browser back to, after the origin.
pub const CALLBACK_PATH: &str = "/api/chat/connect/oauth/callback";
/// The nonce cookie of a browser sign-in.
pub const NONCE_COOKIE: &str = "rave_chat_oauth";
/// How long a sign-in (browser or device code) may take.
pub const PENDING_TTL: Duration = Duration::from_secs(600);
/// Pending browser sign-ins kept at most (one per user).
const MAX_PENDING: usize = 256;
const MAX_INPUT: usize = 512;
const MAX_REDIRECTS: usize = 5;
/// Longest wait between device-code polls the server may ask for.
const MAX_INTERVAL: u64 = 60;
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// Scopes of a Matrix OAuth login (Matrix 1.15): the whole client API and
/// the device the tokens are bound to.
const SCOPE_API: &str = "urn:matrix:client:api:*";
const SCOPE_DEVICE: &str = "urn:matrix:client:device:";
/// Shown in the user's session list (password login; OAuth servers use the
/// registered client name).
pub const DEVICE_NAME: &str = "Rave";
/// Where Rave says it is from when registering a device-code client (it has
/// no public origin of its own then).
const PROJECT_URI: &str = "https://github.com/henrikekblad/rave";

pub const NO_SLIDING_SYNC: &str = "This homeserver does not support simplified sliding sync (MSC4186) yet, which Rave needs";
pub const NO_OAUTH: &str = "This homeserver does not offer sign-in in the browser; use your password";
pub const NO_PASSWORD: &str = "This homeserver does not take passwords from apps; sign in in the browser instead";

/// The network guard for external homeservers.
pub struct Net {
    hosts: Arc<dyn AddressGuard>,
}

impl Net {
    /// With the server's list of private hosts external accounts may reach
    /// (`MATRIX_ALLOWED_PRIVATE_HOSTS`: a homeserver on the LAN).
    pub fn new(hosts: Arc<dyn AddressGuard>) -> Self {
        Self { hosts }
    }

    /// The HTTP client for one external account (also handed to the SDK).
    pub fn http(&self) -> Result<reqwest::Client, String> {
        let hosts = self.hosts.clone();
        reqwest::Client::builder()
            .user_agent(format!("Rave/{}", rave_core::version::server()))
            .min_tls_version(reqwest::tls::Version::TLS_1_2)
            .connect_timeout(Duration::from_secs(15))
            .no_proxy()
            .dns_resolver(Resolver { hosts: self.hosts.clone() })
            .redirect(reqwest::redirect::Policy::custom(move |a| {
                if a.previous().len() >= MAX_REDIRECTS {
                    return a.error("too many redirects");
                }
                let downgrade = a.previous().last().is_some_and(|p| p.scheme() == "https") && a.url().scheme() != "https";
                if downgrade {
                    return a.error("redirect from https to http");
                }
                match check_url(hosts.as_ref(), a.url()) {
                    Ok(()) => a.follow(),
                    Err(e) => a.error(e),
                }
            }))
            .build()
            .map_err(|e| format!("http client: {e}"))
    }

    pub fn check(&self, url: &Url) -> Result<(), String> {
        check_url(self.hosts.as_ref(), url)
    }
}

/// Whether Rave may send a request to `url`: http(s), no credentials in it,
/// an IP literal only when allowed, plain http only to listed private hosts.
/// Names are checked again when they resolve ([`Resolver`]).
fn check_url(hosts: &dyn AddressGuard, url: &Url) -> Result<(), String> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err("credentials in the address".into());
    }
    let listed = match url.host() {
        Some(url::Host::Domain(d)) => hosts.name_listed(d),
        Some(url::Host::Ipv4(ip)) => ip_ok(hosts, IpAddr::V4(ip))?,
        Some(url::Host::Ipv6(ip)) => ip_ok(hosts, IpAddr::V6(ip))?,
        None => return Err("no host in the address".into()),
    };
    match url.scheme() {
        "https" => Ok(()),
        "http" if listed => Ok(()),
        "http" => Err("plain http only to hosts listed in MATRIX_ALLOWED_PRIVATE_HOSTS".into()),
        _ => Err("not an http(s) address".into()),
    }
}

/// An IP literal: refused unless allowed; `true` when it is a private one
/// that is allowed (listed), so plain http is fine.
fn ip_ok(hosts: &dyn AddressGuard, ip: IpAddr) -> Result<bool, String> {
    if !hosts.ip_allowed(ip, false) {
        return Err("this address is not allowed (MATRIX_ALLOWED_PRIVATE_HOSTS)".into());
    }
    Ok(hosts.is_non_public(ip))
}

struct Resolver {
    hosts: Arc<dyn AddressGuard>,
}

impl reqwest::dns::Resolve for Resolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let hosts = self.hosts.clone();
        Box::pin(async move {
            let listed = hosts.name_listed(&host);
            let addrs = tokio::net::lookup_host(format!("{host}:0")).await?;
            let mut out = Vec::new();
            for addr in addrs {
                if !hosts.ip_allowed(addr.ip(), listed) {
                    return Err(format!("{host} resolves to an address that is not allowed").into());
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

/// What the user typed → what discovery starts from: the server of a Matrix
/// ID, else the server name or URL as it is.
pub fn server_of(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() || s.len() > MAX_INPUT || s.chars().any(char::is_whitespace) {
        return Err("Enter a Matrix ID (@name:server) or a server".into());
    }
    if let Some(rest) = s.strip_prefix('@') {
        let (_, server) = rest.split_once(':').filter(|(l, s)| !l.is_empty() && !s.is_empty()).ok_or("Not a Matrix ID (@name:server)")?;
        return Ok(server.to_string());
    }
    Ok(s.trim_end_matches('/').to_string())
}

/// What a homeserver offers.
#[derive(Debug, Clone, Serialize)]
pub struct Discovery {
    /// The client-server API base.
    pub homeserver: String,
    /// The server name (what Matrix IDs end in), when discovery found it.
    pub server_name: Option<String>,
    /// OAuth 2.0 sign-in (null when not offered).
    pub oauth: Option<OAuthInfo>,
    pub password: bool,
    pub sliding_sync: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct OAuthInfo {
    pub issuer: String,
    /// The device-code grant (sign in on another device).
    pub device_code: bool,
    /// Dynamic client registration (Rave cannot sign in without it).
    pub registration: bool,
}

/// Find the homeserver behind `input` and what it offers. Returns the
/// (store-less) client it used.
pub async fn discover(net: &Net, input: &str) -> Result<(Client, Discovery), String> {
    let server = server_of(input)?;
    // The homeserver's address: typed, or from the server's well-known,
    // checked before the SDK sends anything there (an IP literal does not
    // go through the guarded resolver).
    let (base, named) = if server.contains("://") {
        let url = Url::parse(&server).map_err(|_| "Not a valid address".to_string())?;
        net.check(&url)?;
        (url, None)
    } else {
        (well_known_base(net, &server).await?, Some(server.clone()))
    };
    let client = Client::builder()
        .homeserver_url(base.as_str())
        .http_client(net.http()?)
        .request_config(RequestConfig::new().timeout(Duration::from_secs(30)).disable_retry())
        .build()
        .await
        .map_err(|e| {
            tracing::info!(error = %e, "Matrix: discovery failed");
            "No Matrix server found there".to_string()
        })?;
    let homeserver = client.homeserver();
    net.check(&homeserver)?;
    let metadata = client.oauth().server_metadata().await.map(|m| match check_metadata(net, &m) {
        Ok(()) => Some(m),
        Err(e) => {
            tracing::info!(error = %e, "Matrix: OAuth metadata names an address Rave may not reach");
            None
        }
    });
    let oauth = match metadata {
        Ok(None) => None,
        Ok(Some(m)) => Some(OAuthInfo {
            issuer: m.issuer.to_string(),
            device_code: m.device_authorization_endpoint.is_some(),
            registration: m.registration_endpoint.is_some(),
        }),
        Err(e) => {
            if !e.is_not_supported() {
                tracing::info!(error = %e, "Matrix: OAuth metadata");
            }
            None
        }
    };
    let password = match client.matrix_auth().get_login_types().await {
        Ok(r) => r.flows.iter().any(|f| matches!(f, LoginType::Password(_))),
        Err(_) => false,
    };
    let sliding_sync = client
        .available_sliding_sync_versions()
        .await
        .iter()
        .any(|v| !matches!(v, matrix_sdk::sliding_sync::Version::None));
    let server_name = named.or_else(|| client.server().and_then(|u| u.host_str().map(str::to_string))).or_else(|| {
        // A Matrix ID names its server even when the homeserver URL differs.
        input.trim().strip_prefix('@').and_then(|r| r.split_once(':')).map(|(_, s)| s.to_string())
    });
    Ok((client, Discovery { homeserver: homeserver.to_string(), server_name, oauth, password, sliding_sync }))
}

/// Longest well-known document read.
const MAX_WELL_KNOWN: usize = 64 * 1024;

/// The client-server API base of `server` (a server name, maybe with a
/// port): its `/.well-known/matrix/client` `m.homeserver.base_url`, else
/// `https://server`; checked by the network guard either way.
async fn well_known_base(net: &Net, server: &str) -> Result<Url, String> {
    let fallback = Url::parse(&format!("https://{server}")).map_err(|_| "Not a valid server name".to_string())?;
    net.check(&fallback)?;
    let mut url = fallback.clone();
    url.set_path("/.well-known/matrix/client");
    let found = async {
        let resp = net.http().ok()?.get(url).timeout(Duration::from_secs(15)).send().await.ok()?;
        if !resp.status().is_success() || resp.content_length().is_some_and(|n| n as usize > MAX_WELL_KNOWN) {
            return None;
        }
        let body = resp.bytes().await.ok()?;
        if body.len() > MAX_WELL_KNOWN {
            return None;
        }
        base_url_of(&body)
    }
    .await;
    match found {
        Some(base) => {
            net.check(&base)?;
            Ok(base)
        }
        None => Ok(fallback),
    }
}

/// `m.homeserver.base_url` of a well-known document.
fn base_url_of(body: &[u8]) -> Option<Url> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    Url::parse(v["m.homeserver"]["base_url"].as_str()?.trim()).ok()
}

/// Every address of an OAuth server's metadata that Rave itself sends
/// requests to (or sends the browser to) must pass the network guard.
fn check_metadata(net: &Net, m: &matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::AuthorizationServerMetadata) -> Result<(), String> {
    let urls = [Some(&m.issuer), Some(&m.authorization_endpoint), Some(&m.token_endpoint), Some(&m.revocation_endpoint), m.registration_endpoint.as_ref(), m.device_authorization_endpoint.as_ref()];
    urls.into_iter().flatten().try_for_each(|u| net.check(u))
}

/// The client metadata Rave registers with an OAuth server.
fn client_metadata(app: ApplicationType, grants: Vec<OAuthGrantType>, client_uri: Url) -> Raw<ClientMetadata> {
    let mut m = ClientMetadata::new(app, grants, Localized::new(client_uri, []));
    m.client_name = Some(Localized::new("Rave".to_string(), []));
    Raw::new(&m).expect("client metadata serializes")
}

fn nonce_hash(nonce: &str) -> [u8; 32] {
    Sha256::digest(nonce.as_bytes()).into()
}

fn random_token() -> String {
    use base64::Engine;
    let bytes: [u8; 32] = rand::random();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// A browser sign-in waiting for the homeserver's redirect.
struct PendingOAuth {
    user: String,
    nonce: [u8; 32],
    client: Client,
    homeserver: String,
    created: Instant,
}

/// A device-code sign-in, as the web app sees it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DeviceLogin {
    Pending {
        user_code: String,
        verification_uri: String,
        verification_uri_complete: Option<String>,
        /// When the code expires (ms).
        expires_at: u64,
    },
    Connected {
        user_id: String,
    },
    Denied,
    Expired,
    Failed {
        error: String,
    },
}

struct DeviceEntry {
    login: DeviceLogin,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for DeviceEntry {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

/// External-account state of the manager.
pub struct External {
    pub net: Net,
    /// Users may connect their own Matrix account: `MATRIX_EXTERNAL=on`.
    /// Off when unset, so upgraded servers do not start offering it; the
    /// templates for new installs set it on.
    pub enabled: bool,
    /// The address users open Rave on, with the base path
    /// (`MATRIX_PUBLIC_URL`); without it the routes use `WEBAUTHN_RP_ORIGIN`
    /// or the browser's origin.
    pub public_url: Option<String>,
    pending: Mutex<HashMap<String, PendingOAuth>>,
    device: Mutex<HashMap<String, DeviceEntry>>,
}

/// `MATRIX_EXTERNAL`: on only when set to on, true, yes or 1.
pub fn external_enabled(v: Option<&str>) -> bool {
    v.is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "on" | "true" | "yes" | "1"))
}

impl External {
    /// `MATRIX_EXTERNAL` and `MATRIX_PUBLIC_URL`, with the server's guard.
    pub fn from_env(guard: Arc<dyn AddressGuard>) -> Result<Self, String> {
        let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let enabled = external_enabled(env("MATRIX_EXTERNAL").as_deref());
        Ok(Self::new(Net::new(guard), enabled, env("MATRIX_PUBLIC_URL")))
    }

    pub fn new(net: Net, enabled: bool, public_url: Option<String>) -> Self {
        Self { net, enabled, public_url, pending: Mutex::new(HashMap::new()), device: Mutex::new(HashMap::new()) }
    }

    pub(crate) fn take_pending(&self, user: &str) {
        self.pending.lock().unwrap().retain(|_, p| p.user != user);
    }

    /// The device-code sign-in of a user, if any.
    pub fn device_login(&self, user: &str) -> Option<DeviceLogin> {
        self.device.lock().unwrap().get(user).map(|e| e.login.clone())
    }

    fn set_device(&self, user: &str, login: DeviceLogin) {
        if let Some(e) = self.device.lock().unwrap().get_mut(user) {
            e.login = login;
        }
    }

    pub fn cancel_device_login(&self, user: &str) {
        self.device.lock().unwrap().remove(user);
    }
}

/// How a browser sign-in ended, for the page Rave sends the browser back to
/// (`?chat_connect=<outcome>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthOutcome {
    Connected,
    Cancelled,
    /// No such sign-in here (expired, already used, another browser).
    Expired,
    Failed,
}

impl OAuthOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            OAuthOutcome::Connected => "connected",
            OAuthOutcome::Cancelled => "cancelled",
            OAuthOutcome::Expired => "expired",
            OAuthOutcome::Failed => "failed",
        }
    }
}

#[derive(Deserialize)]
struct DeviceAuthResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    expires_in: u64,
    #[serde(default)]
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct TokenError {
    error: String,
}

enum Poll {
    Tokens(SessionTokens),
    Pending,
    SlowDown,
    Denied,
    Expired,
}

fn form(pairs: &[(&str, &str)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

async fn post_form(http: &reqwest::Client, url: &Url, body: String) -> Result<(u16, Vec<u8>), String> {
    let resp = http
        .post(url.clone())
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .body(body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("request failed: {}", e.without_url()))?;
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.map_err(|e| format!("response: {}", e.without_url()))?;
    if bytes.len() > 64 * 1024 {
        return Err("response too large".into());
    }
    Ok((status, bytes.to_vec()))
}

/// RFC 8628 §3.1: ask for a device code and a user code.
async fn device_authorization(http: &reqwest::Client, endpoint: &Url, client_id: &str, device_id: &DeviceId) -> Result<DeviceAuthResponse, String> {
    let scope = format!("{SCOPE_API} {SCOPE_DEVICE}{device_id}");
    let (status, body) = post_form(http, endpoint, form(&[("client_id", client_id), ("scope", &scope)])).await?;
    if status != 200 {
        return Err(format!("the homeserver refused the device sign-in ({status})"));
    }
    serde_json::from_slice(&body).map_err(|_| "the homeserver's answer was not understood".to_string())
}

/// RFC 8628 §3.4: one poll of the token endpoint.
async fn device_token(http: &reqwest::Client, endpoint: &Url, client_id: &str, device_code: &str) -> Result<Poll, String> {
    let body = form(&[("grant_type", DEVICE_GRANT), ("device_code", device_code), ("client_id", client_id)]);
    let (status, body) = post_form(http, endpoint, body).await?;
    if status == 200 {
        let t: TokenResponse = serde_json::from_slice(&body).map_err(|_| "the token answer was not understood".to_string())?;
        return Ok(Poll::Tokens(SessionTokens { access_token: t.access_token, refresh_token: t.refresh_token }));
    }
    let e: TokenError = serde_json::from_slice(&body).map_err(|_| format!("token request failed ({status})"))?;
    match e.error.as_str() {
        "authorization_pending" => Ok(Poll::Pending),
        "slow_down" => Ok(Poll::SlowDown),
        "access_denied" => Ok(Poll::Denied),
        "expired_token" => Ok(Poll::Expired),
        other => Err(format!("token request failed: {other}")),
    }
}

/// `GET /account/whoami` with a fresh access token.
async fn whoami(http: &reqwest::Client, homeserver: &Url, access_token: &str) -> Result<(OwnedUserId, Option<OwnedDeviceId>), String> {
    #[derive(Deserialize)]
    struct Who {
        user_id: OwnedUserId,
        #[serde(default)]
        device_id: Option<OwnedDeviceId>,
    }
    let url = homeserver.join("_matrix/client/v3/account/whoami").map_err(|e| e.to_string())?;
    let resp = http
        .get(url)
        .bearer_auth(access_token)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("whoami: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(format!("whoami: {}", resp.status()));
    }
    let w: Who = serde_json::from_slice(&resp.bytes().await.map_err(|e| e.without_url().to_string())?).map_err(|e| format!("whoami: {e}"))?;
    Ok((w.user_id, w.device_id))
}

fn now_ms() -> u64 {
    crate::now_ms()
}

impl MatrixManager {
    /// May this user connect an external account now?
    async fn can_connect_external(&self, user: &str) -> Result<(), String> {
        if !self.ext.enabled {
            return Err("Connecting Matrix accounts is turned off on this server".into());
        }
        if self.get_account(user, Account::External).await.is_some() {
            return Err("A Matrix account is already connected".into());
        }
        if self.running().await >= self.max_clients {
            return Err("This server has as many Matrix connections as it allows".into());
        }
        Ok(())
    }

    /// A fresh store for a new external device: never resume an older crypto
    /// store against it.
    fn fresh_external_dir(&self, user: &str) -> Result<(), String> {
        let dir = self.account_dir(user, Account::External);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Store the session of a finished sign-in and start the client.
    async fn finish_external(&self, user: &str, client: Client, homeserver: &str) -> Result<String, String> {
        let session = client.session().ok_or("no session after sign-in")?;
        let user_id = session.meta().user_id.to_string();
        self.save_session(user, Account::External, &session, homeserver)?;
        drop(client);
        // A new device on a fresh store: what the chat index holds of an
        // account connected before goes too.
        crate::index::forget(user, Account::External, self.get(user).await.is_some()).await;
        self.start_account(user, Account::External).await?;
        tracing::info!(user = %crate::short(user), "Matrix: external account connected");
        Ok(user_id)
    }

    /// Password login on an external homeserver; the password is used once.
    /// Returns the Matrix user id.
    pub async fn connect_external_password(&self, user: &str, server: &str, login: &str, password: &str) -> Result<String, String> {
        self.can_connect_external(user).await?;
        let (_, d) = discover(&self.ext.net, server).await?;
        if !d.sliding_sync {
            return Err(NO_SLIDING_SYNC.into());
        }
        if !d.password {
            return Err(NO_PASSWORD.into());
        }
        self.ext.take_pending(user);
        self.ext.cancel_device_login(user);
        self.fresh_external_dir(user)?;
        let client = self.builder(user, Account::External, &d.homeserver).await?;
        client
            .matrix_auth()
            .login_username(login.trim(), password)
            .initial_device_display_name(DEVICE_NAME)
            .send()
            .await
            .map_err(|e| match e.client_api_error_kind() {
                Some(ErrorKind::Forbidden) => "Wrong user name or password".to_string(),
                Some(ErrorKind::LimitExceeded { .. }) => "Too many attempts; try again later".to_string(),
                _ => format!("login: {e}"),
            })?;
        self.finish_external(user, client, &d.homeserver).await
    }

    /// Start a browser sign-in: register Rave with the homeserver's OAuth
    /// server and return the page to open, and the nonce for the cookie.
    /// `public_url`: the address the user opened Rave on, with the base path.
    pub async fn oauth_start(&self, user: &str, server: &str, public_url: &str) -> Result<(String, String), String> {
        self.can_connect_external(user).await?;
        let (_, d) = discover(&self.ext.net, server).await?;
        if !d.sliding_sync {
            return Err(NO_SLIDING_SYNC.into());
        }
        if !d.oauth.as_ref().is_some_and(|o| o.registration) {
            return Err(NO_OAUTH.into());
        }
        let base = Url::parse(public_url.trim_end_matches('/')).map_err(|_| "This server's own address is not known".to_string())?;
        let redirect = Url::parse(&format!("{}{CALLBACK_PATH}", public_url.trim_end_matches('/'))).map_err(|e| e.to_string())?;
        let mut client_uri = base.clone();
        client_uri.set_path("/");
        client_uri.set_query(None);
        client_uri.set_fragment(None);
        // One sign-in per user at a time; its store is the account's.
        self.ext.take_pending(user);
        self.ext.cancel_device_login(user);
        self.fresh_external_dir(user)?;
        let client = self.builder(user, Account::External, &d.homeserver).await?;
        // The metadata the sign-in uses, checked again (it is fetched anew).
        let meta = client.oauth().server_metadata().await.map_err(|e| format!("OAuth: {e}"))?;
        check_metadata(&self.ext.net, &meta)?;
        let reg = client_metadata(ApplicationType::Web, vec![OAuthGrantType::AuthorizationCode { redirect_uris: vec![redirect.clone()] }], client_uri);
        let data = client
            .oauth()
            .login(redirect, Some(DeviceId::new()), Some(reg.into()), None)
            .build()
            .await
            .map_err(|e| {
                tracing::info!(error = %e, "Matrix: OAuth start failed");
                "The homeserver refused to register Rave for sign-in".to_string()
            })?;
        let nonce = random_token();
        let mut pending = self.ext.pending.lock().unwrap();
        pending.retain(|_, p| p.created.elapsed() < PENDING_TTL);
        if pending.len() >= MAX_PENDING {
            return Err("Too many sign-ins in progress; try again in a few minutes".into());
        }
        pending.insert(
            data.state.secret().clone(),
            PendingOAuth { user: user.to_string(), nonce: nonce_hash(&nonce), client, homeserver: d.homeserver, created: Instant::now() },
        );
        Ok((data.url.to_string(), nonce))
    }

    /// The homeserver sent the browser back: finish the sign-in whose
    /// `state` this is, if the nonce cookie is the one it started with.
    pub async fn oauth_finish(&self, state: &str, nonce: Option<&str>, query: &str, denied: bool) -> (Option<String>, OAuthOutcome) {
        let pending = {
            let mut map = self.ext.pending.lock().unwrap();
            let ok = map.get(state).is_some_and(|p| p.created.elapsed() < PENDING_TTL && nonce.is_some_and(|n| nonce_hash(n) == p.nonce));
            if !ok {
                return (None, OAuthOutcome::Expired);
            }
            map.remove(state)
        };
        let Some(p) = pending else { return (None, OAuthOutcome::Expired) };
        if denied {
            return (Some(p.user), OAuthOutcome::Cancelled);
        }
        if let Err(e) = p.client.oauth().finish_login(UrlOrQuery::Query(query.to_string())).await {
            tracing::warn!(user = %crate::short(&p.user), error = %e, "Matrix: OAuth sign-in failed");
            return (Some(p.user), OAuthOutcome::Failed);
        }
        match self.finish_external(&p.user, p.client, &p.homeserver).await {
            Ok(_) => (Some(p.user), OAuthOutcome::Connected),
            Err(e) => {
                tracing::warn!(user = %crate::short(&p.user), error = %e, "Matrix: could not start after OAuth sign-in");
                (Some(p.user), OAuthOutcome::Failed)
            }
        }
    }

    /// Start a device-code sign-in: returns the code to show; Rave polls in
    /// the background ([`External::device_login`]).
    pub async fn device_code_start(self: &Arc<Self>, user: &str, server: &str) -> Result<DeviceLogin, String> {
        self.can_connect_external(user).await?;
        let (probe, d) = discover(&self.ext.net, server).await?;
        if !d.sliding_sync {
            return Err(NO_SLIDING_SYNC.into());
        }
        if !d.oauth.as_ref().is_some_and(|o| o.registration && o.device_code) {
            return Err("This homeserver does not offer sign-in with a code".into());
        }
        let meta = probe.oauth().server_metadata().await.map_err(|e| format!("OAuth: {e}"))?;
        check_metadata(&self.ext.net, &meta)?;
        let endpoint = meta.device_authorization_endpoint.clone().ok_or("no device authorization endpoint")?;
        let token_endpoint = meta.token_endpoint.clone();
        let client_uri = Url::parse(PROJECT_URI).expect("project URI parses");
        let reg = client_metadata(ApplicationType::Native, vec![OAuthGrantType::DeviceCode], client_uri);
        let client_id = probe
            .oauth()
            .register_client(&reg)
            .await
            .map_err(|e| {
                tracing::info!(error = %e, "Matrix: client registration failed");
                "The homeserver refused to register Rave for sign-in".to_string()
            })?
            .client_id;
        drop(probe);
        let http = self.ext.net.http()?;
        let device_id = DeviceId::new();
        let auth = device_authorization(&http, &endpoint, client_id.as_str(), &device_id).await?;
        // The link goes to the user's browser: only http(s).
        let link_ok = |u: &str| Url::parse(u).is_ok_and(|u| matches!(u.scheme(), "https" | "http"));
        if !link_ok(&auth.verification_uri) {
            return Err("the homeserver gave an unusable sign-in link".into());
        }
        let expires_in = auth.expires_in.clamp(30, PENDING_TTL.as_secs());
        let login = DeviceLogin::Pending {
            user_code: auth.user_code.clone(),
            verification_uri: auth.verification_uri.clone(),
            verification_uri_complete: auth.verification_uri_complete.clone().filter(|u| link_ok(u)),
            expires_at: now_ms() + expires_in * 1000,
        };
        self.ext.take_pending(user);
        let me = self.clone();
        let (user_owned, homeserver) = (user.to_string(), d.homeserver.clone());
        let task = tokio::spawn(async move {
            let ctx = DevicePoll {
                http,
                token_endpoint,
                client_id,
                device_id,
                device_code: auth.device_code,
                interval: auth.interval.unwrap_or(5).clamp(1, MAX_INTERVAL),
                deadline: Instant::now() + Duration::from_secs(expires_in),
                homeserver,
            };
            let result = me.device_code_poll(&user_owned, ctx).await;
            me.ext.set_device(&user_owned, result);
        });
        self.ext.device.lock().unwrap().insert(user.to_string(), DeviceEntry { login: login.clone(), task: Some(task) });
        Ok(login)
    }

    async fn device_code_poll(&self, user: &str, mut p: DevicePoll) -> DeviceLogin {
        let tokens = loop {
            tokio::time::sleep(Duration::from_secs(p.interval)).await;
            if Instant::now() >= p.deadline {
                return DeviceLogin::Expired;
            }
            match device_token(&p.http, &p.token_endpoint, p.client_id.as_str(), &p.device_code).await {
                Ok(Poll::Tokens(t)) => break t,
                Ok(Poll::Pending) => {}
                Ok(Poll::SlowDown) => p.interval = (p.interval + 5).min(MAX_INTERVAL),
                Ok(Poll::Denied) => return DeviceLogin::Denied,
                Ok(Poll::Expired) => return DeviceLogin::Expired,
                Err(e) => return DeviceLogin::Failed { error: e },
            }
        };
        match self.device_code_connect(user, &p, tokens).await {
            Ok(user_id) => DeviceLogin::Connected { user_id },
            Err(e) => {
                tracing::warn!(user = %crate::short(user), error = %e, "Matrix: device-code sign-in failed");
                DeviceLogin::Failed { error: e }
            }
        }
    }

    /// The user approved: a fresh client on the account's store takes the
    /// tokens as an OAuth session.
    async fn device_code_connect(&self, user: &str, p: &DevicePoll, tokens: SessionTokens) -> Result<String, String> {
        let homeserver = Url::parse(&p.homeserver).map_err(|e| e.to_string())?;
        let (user_id, device_id) = whoami(&p.http, &homeserver, &tokens.access_token).await?;
        if device_id.as_ref().is_some_and(|d| *d != p.device_id) {
            return Err("the homeserver bound the sign-in to another device".into());
        }
        self.can_connect_external(user).await?;
        self.fresh_external_dir(user)?;
        let client = self.builder(user, Account::External, &p.homeserver).await?;
        let session = OAuthSession {
            client_id: p.client_id.clone(),
            user: UserSession { meta: SessionMeta { user_id, device_id: p.device_id.clone() }, tokens },
        };
        client.restore_session(session).await.map_err(|e| format!("restore: {e}"))?;
        self.finish_external(user, client, &p.homeserver).await
    }

    /// Disconnect the external account: sign the device out at the
    /// homeserver and forget it here.
    pub async fn disconnect_external(&self, user: &str) -> Result<(), String> {
        self.ext.take_pending(user);
        self.ext.cancel_device_login(user);
        let client = self.get_account(user, Account::External).await.map(|c| c.client.clone());
        self.stop_account(user, Account::External).await;
        if let Some(client) = client
            && let Err(e) = client.logout().await
        {
            tracing::warn!(user = %crate::short(user), error = %e, "Matrix: logout failed");
        }
        let main = self.get(user).await.is_some();
        crate::index::forget(user, Account::External, main).await;
        self.fresh_external_dir(user)
    }
}

struct DevicePoll {
    http: reqwest::Client,
    token_endpoint: Url,
    client_id: ClientId,
    device_id: OwnedDeviceId,
    device_code: String,
    interval: u64,
    deadline: Instant,
    homeserver: String,
}

/// Session as stored: password (native Matrix) or OAuth.
pub fn auth_kind(s: &AuthSession) -> &'static str {
    match s {
        AuthSession::Matrix(_) => "password",
        AuthSession::OAuth(_) => "oauth",
        #[allow(unreachable_patterns)]
        _ => "other",
    }
}

#[cfg(test)]
mod tests;
