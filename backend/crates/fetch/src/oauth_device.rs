//! Sign in with Microsoft with a code (OAuth 2.0 device authorization grant,
//! RFC 8628), for servers whose admin has not registered an app of their own.
//!
//! - A public client (no secret): Rave's own client id ([`RAVE_CLIENT_ID`])
//!   or the admin's `MICROSOFT_PUBLIC_CLIENT_ID` (`off`: not offered). It is
//!   offered only while the admin's own app (`MICROSOFT_CLIENT_ID`, secret,
//!   redirect URI) is not set up: that one, with its redirect back to this
//!   server, is preferred.
//! - Starting asks Microsoft's devicecode endpoint for a code; the browser
//!   shows the code and the link (`microsoft.com/devicelogin`). Rave polls
//!   the token endpoint itself, in the background, at the interval Microsoft
//!   gave (longer after `slow_down`, and backing off while Microsoft cannot be
//!   reached or answers with a server error), until the user signs in,
//!   declines, or the code expires; the browser only asks Rave how it stands,
//!   and never sees a token.
//! - A pending sign-in belongs to the user and the session that started it
//!   (`(user, session)`), and each start has its own id, which the browser
//!   names when it asks or cancels (a second tab's start, or a late cancel,
//!   never touches another start). What it signs in is saved for that user
//!   only, with the user taken at the start. Another session, or another
//!   user, neither sees nor ends it. Starting again replaces it; a finished
//!   one is kept [`KEEP_FINISHED_SECS`] for the browser to read, then
//!   forgotten.
//! - Once Microsoft has handed over the tokens the sign-in is *finishing*:
//!   saving the account (and its identity, sending, calendar) runs to the end
//!   and is no longer cancelled or replaced, so an account is either set up
//!   whole or not added at all, and the browser is told which.
//! - The account is stored as for the admin's app (`auth` "microsoft", the
//!   refresh token encrypted) plus the client id and tenant it signed in
//!   with (`oauth_client_id`, `oauth_tenant`), since Microsoft renews a
//!   refresh token only for the client it was issued to; renewals send no
//!   secret and go to that tenant.
//! - Calendar (Graph `Calendars.ReadWrite`) works the same way: turning it on
//!   starts a device sign-in that asks for Graph's calendar alone (Microsoft
//!   takes one resource per token request), and the mail's Outlook token is
//!   then had by refreshing with the mail scopes.
//! - Codes and tokens are never logged.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::oauth::{id_token_email, url_encode, Provider, TokenResponse, MICROSOFT_SCOPE};
use super::{codes, now, FetchError, FetchService};
use crate::config::AppConfig;

/// The client id of Rave's own public client at Microsoft (the "Rave" app
/// registration, multitenant and personal accounts, public client flows on,
/// no secret). An admin can use another with `MICROSOFT_PUBLIC_CLIENT_ID`.
pub const RAVE_CLIENT_ID: &str = "ebc8ffe5-7ef2-4615-855b-52c7be684aff";

/// Microsoft's sign-in service (tests point it elsewhere through
/// `FetchService::ms_login_base`).
pub const LOGIN_BASE: &str = "https://login.microsoftonline.com";

/// What turning Calendar on asks for with a code: Graph's calendar alone
/// (one resource per sign-in), a refresh token and the address.
pub const CALENDAR_DEVICE_SCOPE: &str = "https://graph.microsoft.com/Calendars.ReadWrite offline_access openid email";

const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// RFC 8628 §3.2: the interval when the server names none.
const DEFAULT_INTERVAL: u64 = 5;
const MAX_INTERVAL: u64 = 60;
/// A code lives this long at most, whatever Microsoft says (15 minutes there).
const MAX_EXPIRES: u64 = 30 * 60;
/// How long a finished sign-in's outcome is kept for the browser.
pub const KEEP_FINISHED_SECS: i64 = 10 * 60;

/// The public client's id from the configuration, if one is offered.
pub fn public_client_id(config: &AppConfig) -> Option<String> {
    match config.microsoft_public_client_id.as_deref().map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("off") => None,
        Some(v) if !v.is_empty() => Some(v.to_string()),
        _ => Some(RAVE_CLIENT_ID.to_string()).filter(|id| !id.is_empty()),
    }
}

/// A tenant as Microsoft names them: `common`, `organizations`,
/// `consumers`, a tenant id (GUID) or a domain. It goes into the sign-in
/// service's path, so nothing else (no `/`, `?`, `#`, `%`).
pub fn valid_tenant(tenant: &str) -> bool {
    !tenant.is_empty() && tenant.len() <= 64 && tenant.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// MICROSOFT_TENANT, `common` when unset; `None` when it is not a tenant
/// ([`valid_tenant`]): Sign in with Microsoft is then not offered either way.
pub fn tenant(config: &AppConfig) -> Option<String> {
    let t = config.microsoft_tenant.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("common");
    valid_tenant(t).then(|| t.to_string())
}

/// Microsoft's token endpoint for a tenant.
pub fn token_url(base: &str, tenant: &str) -> String {
    format!("{base}/{tenant}/oauth2/v2.0/token")
}

/// The public client and Microsoft's endpoints for it.
#[derive(Clone)]
pub struct DeviceClient {
    /// As the admin's app is described, without secret or redirect URI.
    pub provider: Provider,
    pub devicecode_url: String,
    /// The tenant it signs in at (kept with the account, for renewals).
    pub tenant: String,
}

/// How Sign in with Microsoft is offered here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MicrosoftOffer {
    /// The admin's own app (redirect back to this server).
    AdminApp,
    /// A public client with a code (Rave's, or MICROSOFT_PUBLIC_CLIENT_ID).
    PublicClient,
    /// Neither.
    Off,
}

/// Which way Sign in with Microsoft is offered, the admin's app first.
pub fn microsoft_offer(config: &AppConfig) -> MicrosoftOffer {
    if tenant(config).is_none() {
        return MicrosoftOffer::Off;
    }
    let admin = super::oauth::sign_in_setup(config)
        .iter()
        .any(|s| s.provider == "microsoft" && s.state == super::oauth::SignInState::Offered);
    if admin {
        MicrosoftOffer::AdminApp
    } else if public_client_id(config).is_some() {
        MicrosoftOffer::PublicClient
    } else {
        MicrosoftOffer::Off
    }
}

/// The device sign-in this server offers: only without the admin's app.
pub fn device_client(config: &AppConfig) -> Option<DeviceClient> {
    if microsoft_offer(config) != MicrosoftOffer::PublicClient {
        return None;
    }
    let client_id = public_client_id(config)?;
    let tenant = tenant(config)?;
    Some(DeviceClient {
        provider: Provider {
            id: "microsoft",
            client_id,
            client_secret: String::new(),
            redirect_uri: String::new(),
            auth_url: String::new(),
            token_url: token_url(LOGIN_BASE, &tenant),
            scope: MICROSOFT_SCOPE,
            imap_host: "outlook.office365.com",
            imap_port: 993,
        },
        devicecode_url: format!("{LOGIN_BASE}/{tenant}/oauth2/v2.0/devicecode"),
        tenant,
    })
}

/// How a device sign-in stands, for the browser.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DeviceStatus {
    /// Waiting for the user to enter `user_code` at `verification_uri`.
    Pending { user_code: String, verification_uri: String, expires_at: i64 },
    /// Signed in at Microsoft; the account is being saved (no longer
    /// cancelled).
    Finishing,
    /// Signed in and saved.
    Connected { email: String },
    /// The user declined at Microsoft.
    Declined,
    /// The code expired before the user signed in.
    Expired,
    /// Signed in, but it could not be used: `imap` (IMAP refused the token),
    /// `limit` (as many accounts as allowed), `other_account` (signed in as
    /// another account than the one it was for), `refused` (Microsoft
    /// refused the app itself) or `failed`.
    Failed { reason: &'static str },
}

/// What cancelling a device sign-in did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
    /// It was waiting, and has ended.
    Cancelled,
    /// Microsoft had already signed the user in; the account is being saved
    /// and the sign-in goes on to its end.
    Finishing,
    /// There is no such start for the session (ended, replaced, another id).
    NotFound,
}

/// What a finished device sign-in hands over to be saved.
pub struct DeviceTokens {
    pub email: String,
    pub refresh: String,
    pub access: String,
    pub expires_in: i64,
    pub scope: Option<String>,
    /// The public client it signed in with and its tenant (kept with the account).
    pub client_id: String,
    pub tenant: String,
    pub provider: Provider,
}

/// Saves a finished sign-in for the user who started it (the server's
/// `connect_oauth`); its error's code says what went wrong.
pub type Finish = Box<dyn FnOnce(DeviceTokens) -> Pin<Box<dyn Future<Output = Result<(), FetchError>> + Send>> + Send>;

struct Entry {
    /// Which start it is: the browser names it, and a poll that ends after
    /// being replaced changes nothing.
    start: u64,
    status: DeviceStatus,
    /// When it ended (while pending: when its code expires); it is
    /// forgotten [`KEEP_FINISHED_SECS`] later.
    forget_at: i64,
    /// The poll, while it may still be stopped (never once it is finishing).
    task: Option<tokio::task::JoinHandle<()>>,
}

/// Pending and recently finished device sign-ins by (user, session).
#[derive(Default)]
pub struct DeviceSignIns(Mutex<HashMap<(String, String), Entry>>, std::sync::atomic::AtomicU64);

impl DeviceSignIns {
    fn prune(map: &mut HashMap<(String, String), Entry>) {
        let now = now();
        map.retain(|_, e| {
            let keep = e.forget_at + KEEP_FINISHED_SECS > now || e.status == DeviceStatus::Finishing;
            if !keep && let Some(t) = e.task.take() {
                t.abort();
            }
            keep
        });
    }

    /// Microsoft handed over the tokens: from now on nothing stops this
    /// start (its handle is dropped, so cancel, replace and shutdown cannot
    /// abort the save halfway). `false`: it was cancelled or replaced before,
    /// and nothing is to be saved.
    fn begin_finishing(&self, key: &(String, String), start: u64) -> bool {
        let mut map = self.0.lock().unwrap();
        match map.get_mut(key).filter(|e| e.start == start) {
            Some(e) => {
                e.status = DeviceStatus::Finishing;
                e.task = None;
                true
            }
            None => false,
        }
    }

    fn finish(&self, key: &(String, String), start: u64, status: DeviceStatus) {
        let mut map = self.0.lock().unwrap();
        if let Some(e) = map.get_mut(key).filter(|e| e.start == start) {
            e.status = status;
            e.forget_at = now();
            e.task = None;
        }
    }

    /// Forget a shut-down user's sign-ins (one that is finishing completes).
    pub fn forget_user(&self, user_hash: &str) {
        self.0.lock().unwrap().retain(|(u, _), e| {
            if u == user_hash && let Some(t) = e.task.take() {
                t.abort();
            }
            u != user_hash
        });
    }
}

#[derive(Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    interval: Option<u64>,
}

enum Poll {
    Tokens(TokenResponse),
    Pending,
    SlowDown,
    Declined,
    Expired,
    /// Microsoft could not be reached, or answered with a server error: ask
    /// again later.
    Retry,
}

/// Microsoft's errors that refuse the app itself (its client id disabled or
/// unknown, not allowed in the tenant), as opposed to a request of Rave's
/// that is wrong (`invalid_scope`, `invalid_request`) or this one code.
fn refuses_the_app(error: &str) -> bool {
    matches!(error, "invalid_client" | "unauthorized_client")
}

/// An OAuth error code from an answer (`{"error": "..."}`), when it is a
/// plain word (anything else is not shown or logged).
fn error_code(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
        .filter(|e| e.len() < 64 && e.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={}", url_encode(v))).collect::<Vec<_>>().join("&")
}

impl FetchService {
    /// The device sign-in offered here, if any.
    pub fn microsoft_device(&self) -> Option<&DeviceClient> {
        self.ms_device.as_ref()
    }

    /// Whether Sign in with Microsoft is offered either way.
    pub fn microsoft_offered(&self) -> bool {
        self.provider("microsoft").is_some() || self.ms_device.is_some()
    }

    /// Whether any user has an account signed in with a public client (its
    /// mail and calendar are renewed with that client whatever is offered now).
    pub async fn has_public_client_accounts(&self, data_dir: &str) -> bool {
        for user in crate::db::pool::users_with_db(data_dir) {
            let found = crate::db::pool::with_user_db(&self.db, &user, |c| {
                c.query_row("SELECT EXISTS(SELECT 1 FROM fetch_accounts WHERE oauth_client_id IS NOT NULL)", [], |r| r.get::<_, bool>(0))
                    .map_err(|e| e.to_string())
            })
            .await;
            if found == Ok(true) {
                return true;
            }
        }
        false
    }

    async fn post_form(&self, url: &str, body: String) -> Result<(reqwest::StatusCode, String), reqwest::Error> {
        let resp = self
            .http
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .body(body)
            .send()
            .await?;
        let status = resp.status();
        Ok((status, resp.text().await.unwrap_or_default()))
    }

    /// Start a device sign-in for `user` in `session`: the start's id and the
    /// code to show. Rave polls Microsoft in the background and hands the
    /// tokens to `finish`; [`FetchService::device_status`] says how it stands.
    /// `calendar`: also ask for Graph calendars (Calendar turned on).
    pub async fn device_start(self: &Arc<Self>, user: &str, session: &str, calendar: bool, finish: Finish) -> Result<(u64, DeviceStatus), FetchError> {
        let client = self.ms_device.clone().ok_or_else(|| FetchError::new(codes::INVALID, "This sign-in is not set up").with_detail("provider"))?;
        // One resource per sign-in: Microsoft's token endpoint refuses scopes of
        // two (invalid_scope, "more than one resource"), and the device poll
        // cannot name one. Calendar is turned on for an account whose mail is
        // signed in already, so it asks for Graph's calendar alone; the
        // Outlook token comes from refreshing with the mail scopes
        // (`device_finish`), which the account consented to before.
        let scope = if calendar { CALENDAR_DEVICE_SCOPE.to_string() } else { MICROSOFT_SCOPE.to_string() };
        let body = form(&[("client_id", client.provider.client_id.as_str()), ("scope", scope.as_str())]);
        let (status, text) = self
            .post_form(&client.devicecode_url, body)
            .await
            .map_err(|e| FetchError::new(codes::PROTOCOL, "The sign-in service could not be reached").with_detail(e.without_url().to_string()))?;
        if !status.is_success() {
            return Err(match error_code(&text) {
                // The client id disabled or unknown, public client flows off,
                // a tenant that does not allow the app: the admin's own app is
                // the way out.
                Some(e) if refuses_the_app(&e) => FetchError::new(codes::OAUTH_REFUSED, "Microsoft refused this sign-in").with_detail(e),
                // Anything else (invalid_scope, ...) is Rave's request or Microsoft's trouble.
                Some(e) => FetchError::new(codes::PROTOCOL, "Microsoft did not start the sign-in").with_detail(format!("{status} {e}")),
                None => FetchError::new(codes::PROTOCOL, "Microsoft did not start the sign-in").with_detail(status.to_string()),
            });
        }
        let code: DeviceCodeResponse =
            serde_json::from_str(&text).map_err(|_| FetchError::new(codes::PROTOCOL, "Unexpected answer from the sign-in service"))?;
        // The link is shown to the user: Microsoft's own page over https only.
        if !code.verification_uri.starts_with("https://") || code.user_code.is_empty() || code.user_code.len() > 64 {
            return Err(FetchError::new(codes::PROTOCOL, "Unexpected answer from the sign-in service"));
        }
        let expires_in = code.expires_in.unwrap_or(900).clamp(30, MAX_EXPIRES);
        let expires_at = now() + expires_in as i64;
        let pending = DeviceStatus::Pending { user_code: code.user_code.clone(), verification_uri: code.verification_uri.clone(), expires_at };
        let key = (user.to_string(), session.to_string());
        let me = Arc::clone(self);
        let task_key = key.clone();
        // From 1: the browser's "no start yet" is never a start's id.
        let start = self.device.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let interval = code.interval.unwrap_or(DEFAULT_INTERVAL).clamp(1, MAX_INTERVAL);
        // In the map before its poll starts, so the poll's outcome always finds it.
        {
            let mut map = self.device.0.lock().unwrap();
            DeviceSignIns::prune(&mut map);
            // One that is finishing has no handle and completes on its own.
            let old = map.insert(key.clone(), Entry { start, status: pending.clone(), forget_at: expires_at, task: None });
            if let Some(t) = old.and_then(|e| e.task) {
                t.abort();
            }
        }
        let task = tokio::spawn(async move {
            let poll = PollJob { key: &task_key, start, p: &client.provider, tenant: &client.tenant, device_code: &code.device_code, interval, expires_at, calendar };
            if let Some(status) = me.device_poll(poll, finish).await {
                me.device.finish(&task_key, start, status);
            }
        });
        let mut map = self.device.0.lock().unwrap();
        match map.get_mut(&key) {
            Some(e) if e.start == start => {
                // (Not when it is finishing or finished already.)
                if matches!(e.status, DeviceStatus::Pending { .. }) {
                    e.task = Some(task);
                }
            }
            // Replaced or cancelled meanwhile.
            _ => task.abort(),
        }
        Ok((start, pending))
    }

    /// How the session's device sign-in `start` stands; `None`: there is no
    /// such start (never started, ended, forgotten, replaced by a newer one,
    /// or started by another session or user).
    pub fn device_status(&self, user: &str, session: &str, start: u64) -> Option<DeviceStatus> {
        let mut map = self.device.0.lock().unwrap();
        DeviceSignIns::prune(&mut map);
        map.get(&(user.to_string(), session.to_string())).filter(|e| e.start == start).map(|e| e.status.clone())
    }

    /// End the session's device sign-in `start` (Cancel, the form closed).
    /// One that is finishing goes on: the account is being saved.
    pub fn device_cancel(&self, user: &str, session: &str, start: u64) -> CancelOutcome {
        let key = (user.to_string(), session.to_string());
        let mut map = self.device.0.lock().unwrap();
        match map.get(&key) {
            Some(e) if e.start == start && e.status == DeviceStatus::Finishing => CancelOutcome::Finishing,
            Some(e) if e.start == start => {
                if let Some(t) = map.remove(&key).and_then(|mut e| e.task.take()) {
                    t.abort();
                }
                CancelOutcome::Cancelled
            }
            _ => CancelOutcome::NotFound,
        }
    }

    /// RFC 8628 §3.4: one poll of the token endpoint.
    async fn device_token(&self, p: &Provider, device_code: &str) -> Result<Poll, FetchError> {
        let body = form(&[("grant_type", DEVICE_GRANT), ("client_id", p.client_id.as_str()), ("device_code", device_code)]);
        let Ok((status, text)) = self.post_form(&p.token_url, body).await else {
            // Not reached, or the answer cut off (a timeout, a dropped
            // connection): the code is still good, ask again.
            return Ok(Poll::Retry);
        };
        if status.is_success() {
            return serde_json::from_str(&text)
                .map(Poll::Tokens)
                .map_err(|_| FetchError::new(codes::PROTOCOL, "Unexpected answer from the sign-in service"));
        }
        match error_code(&text).as_deref() {
            Some("authorization_pending") => Ok(Poll::Pending),
            Some("slow_down") => Ok(Poll::SlowDown),
            // Microsoft says authorization_declined; RFC 8628 access_denied.
            Some("authorization_declined" | "access_denied") => Ok(Poll::Declined),
            Some("expired_token") => Ok(Poll::Expired),
            // RFC 6749 §4.1.2.1: the service is having trouble for now.
            Some("server_error" | "temporarily_unavailable") => Ok(Poll::Retry),
            // Refusals of the app itself, not of this user's sign-in: Microsoft
            // disabled the client id, or the tenant does not allow it.
            Some(e) if refuses_the_app(e) => Err(FetchError::new(codes::OAUTH_REFUSED, "Microsoft refused this sign-in").with_detail(e.to_string())),
            // A 5xx (or 429) without an error of its own: its gateway or load.
            None if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS => Ok(Poll::Retry),
            // invalid_grant, bad_verification_code, ...: this code is no good.
            Some(e) => Err(FetchError::new(codes::PROTOCOL, "The sign-in was not accepted").with_detail(format!("{status} {e}"))),
            None => Err(FetchError::new(codes::PROTOCOL, "The sign-in was not accepted").with_detail(status.to_string())),
        }
    }

    /// Poll until the user signs in (then save it with `finish`), declines,
    /// or the code expires. `None`: cancelled or replaced just as the tokens
    /// came, so nothing was saved and nobody is waiting for the outcome.
    async fn device_poll(&self, poll: PollJob<'_>, finish: Finish) -> Option<DeviceStatus> {
        let PollJob { key, start, p, tenant, device_code, mut interval, expires_at, calendar } = poll;
        // Seconds to the next poll: the interval, doubled for every failed
        // attempt in a row to reach Microsoft (at most a minute).
        let mut wait = interval;
        let t = loop {
            tokio::time::sleep(self.device_poll_unit * wait as u32).await;
            if now() >= expires_at {
                return Some(DeviceStatus::Expired);
            }
            match self.device_token(p, device_code).await {
                Ok(Poll::Tokens(t)) => break t,
                Ok(Poll::Pending) => wait = interval,
                // RFC 8628 §3.5: five seconds more from now on.
                Ok(Poll::SlowDown) => {
                    interval = (interval + 5).min(MAX_INTERVAL);
                    wait = interval;
                }
                Ok(Poll::Retry) => wait = (wait * 2).clamp(interval, MAX_INTERVAL),
                Ok(Poll::Declined) => return Some(DeviceStatus::Declined),
                Ok(Poll::Expired) => return Some(DeviceStatus::Expired),
                Err(e) => {
                    tracing::warn!(error = %e, "Other accounts: Microsoft device sign-in failed");
                    return Some(DeviceStatus::Failed { reason: if e.code == codes::OAUTH_REFUSED { "refused" } else { "failed" } });
                }
            }
        };
        if !self.device.begin_finishing(key, start) {
            return None;
        }
        Some(match self.device_finish(p, tenant, t, calendar, finish).await {
            Ok(email) => DeviceStatus::Connected { email },
            Err(e) => {
                tracing::warn!(error = %e, "Other accounts: saving a Microsoft device sign-in failed");
                DeviceStatus::Failed {
                    reason: match e.code {
                        codes::AUTH_FAILED => "imap",
                        codes::TOO_MANY => "limit",
                        codes::OAUTH_OTHER_ACCOUNT => "other_account",
                        _ => "failed",
                    },
                }
            }
        })
    }

    async fn device_finish(&self, p: &Provider, tenant: &str, t: TokenResponse, calendar: bool, finish: Finish) -> Result<String, FetchError> {
        let email = t
            .id_token
            .as_deref()
            .and_then(id_token_email)
            .ok_or_else(|| FetchError::new(codes::PROTOCOL, "The sign-in did not say which address it is for"))?;
        let mut refresh = t
            .refresh_token
            .ok_or_else(|| FetchError::new(codes::PROTOCOL, "The sign-in gave no lasting access (no refresh token)"))?;
        let (mut access, mut expires_in, scope) = (t.access_token, t.expires_in, t.scope);
        if calendar {
            // The calendar's sign-in asked for Graph alone (one resource per
            // token request): the mail's Outlook token comes from the same
            // refresh token, asked for with the mail scopes, which the
            // account granted when its mail was signed in.
            let mail = self.token_request(p, &[("grant_type", "refresh_token"), ("refresh_token", refresh.as_str()), ("scope", MICROSOFT_SCOPE)]).await?;
            access = mail.access_token;
            expires_in = mail.expires_in;
            if let Some(r) = mail.refresh_token {
                refresh = r;
            }
        }
        let tokens = DeviceTokens {
            email: email.clone(),
            refresh,
            access,
            expires_in,
            scope,
            client_id: p.client_id.clone(),
            tenant: tenant.to_string(),
            provider: p.clone(),
        };
        finish(tokens).await?;
        Ok(email)
    }
}

/// What one start's poll works with.
struct PollJob<'a> {
    key: &'a (String, String),
    start: u64,
    p: &'a Provider,
    tenant: &'a str,
    device_code: &'a str,
    interval: u64,
    expires_at: i64,
    calendar: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(vars: &[(&str, &str)]) -> AppConfig {
        let mut c = AppConfig::test_defaults();
        for (k, v) in vars {
            let v = Some(v.to_string());
            match *k {
                "mid" => c.microsoft_client_id = v,
                "msec" => c.microsoft_client_secret = v,
                "muri" => c.microsoft_redirect_uri = v,
                "pub" => c.microsoft_public_client_id = v,
                "tenant" => c.microsoft_tenant = v,
                _ => unreachable!(),
            }
        }
        c
    }

    #[test]
    fn the_admins_app_first_then_the_public_client() {
        // Nothing set, and Rave's own client id still empty: as before.
        assert_eq!(RAVE_CLIENT_ID.is_empty(), public_client_id(&config(&[])).is_none());
        if RAVE_CLIENT_ID.is_empty() {
            assert_eq!(microsoft_offer(&config(&[])), MicrosoftOffer::Off);
            assert!(device_client(&config(&[])).is_none());
        } else {
            assert_eq!(microsoft_offer(&config(&[])), MicrosoftOffer::PublicClient);
            assert_eq!(device_client(&config(&[])).unwrap().provider.client_id, RAVE_CLIENT_ID);
        }
        let c = config(&[("pub", "public-id")]);
        assert_eq!(microsoft_offer(&c), MicrosoftOffer::PublicClient);
        let d = device_client(&c).unwrap();
        assert_eq!((d.provider.id, d.provider.client_id.as_str(), d.provider.client_secret.as_str()), ("microsoft", "public-id", ""));
        assert_eq!(d.devicecode_url, "https://login.microsoftonline.com/common/oauth2/v2.0/devicecode");
        assert_eq!(d.provider.token_url, "https://login.microsoftonline.com/common/oauth2/v2.0/token");
        let c = config(&[("pub", "public-id"), ("tenant", "consumers")]);
        assert_eq!(device_client(&c).unwrap().devicecode_url, "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode");
        // The admin's own app is preferred.
        let c = config(&[("pub", "public-id"), ("mid", "m"), ("msec", "s"), ("muri", "https://rave.example/cb")]);
        assert_eq!(microsoft_offer(&c), MicrosoftOffer::AdminApp);
        assert!(device_client(&c).is_none());
        // A half set up app of the admin's is not offered: the public client is.
        let c = config(&[("pub", "public-id"), ("mid", "m")]);
        assert_eq!(microsoft_offer(&c), MicrosoftOffer::PublicClient);
        // Turned off.
        let c = config(&[("pub", " OFF ")]);
        assert_eq!(microsoft_offer(&c), MicrosoftOffer::Off);
        assert!(public_client_id(&c).is_none());
    }

    #[test]
    fn only_tenants_go_into_the_path() {
        for ok in ["common", "organizations", "consumers", "contoso.example", "72f988bf-86f1-41af-91ab-2d7cd011db47"] {
            assert!(valid_tenant(ok), "{ok}");
        }
        for bad in ["", "a/b", "common?x=1", "x#y", "%2e%2e", "a b", "x".repeat(65).as_str()] {
            assert!(!valid_tenant(bad), "{bad}");
        }
        assert_eq!(tenant(&config(&[])).as_deref(), Some("common"));
        let c = config(&[("pub", "public-id"), ("tenant", "evil/../x"), ("mid", "m"), ("msec", "s"), ("muri", "https://rave.example/cb")]);
        assert_eq!(tenant(&c), None);
        assert_eq!(microsoft_offer(&c), MicrosoftOffer::Off, "neither way with a broken tenant");
        assert!(device_client(&c).is_none());
        assert!(crate::oauth::providers(&c).iter().all(|p| p.id != "microsoft"));
    }

    #[test]
    fn only_plain_error_codes_are_read() {
        assert_eq!(error_code(r#"{"error":"authorization_pending","error_description":"AADSTS70016: ..."}"#).as_deref(), Some("authorization_pending"));
        assert_eq!(error_code(r#"{"error":"has spaces"}"#), None);
        assert_eq!(error_code("not json"), None);
    }
}
