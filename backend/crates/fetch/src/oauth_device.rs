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
//!   gave (longer after `slow_down`), until the user signs in, declines, or
//!   the code expires; the browser only asks Rave how it stands, and never
//!   sees a token.
//! - A pending sign-in belongs to the user and the session that started it
//!   (`(user, session)`); what it signs in is saved for that user only, with
//!   the user taken at the start. Another session, or another user, neither
//!   sees nor ends it. Starting again replaces it; a finished one is kept
//!   [`KEEP_FINISHED_SECS`] for the browser to read, then forgotten.
//! - The account is stored as for the admin's app (`auth` "microsoft", the
//!   refresh token encrypted) plus the client id it signed in with
//!   (`oauth_client_id`), since Microsoft renews a refresh token only for the
//!   client it was issued to; renewals send no secret.
//! - Calendar (Graph `Calendars.ReadWrite`) works the same way: turning it on
//!   starts a device sign-in that asks for the Graph scope too.
//! - Codes and tokens are never logged.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::oauth::{id_token_email, url_encode, Provider, TokenResponse, GRAPH_CALENDAR_SCOPE, MICROSOFT_SCOPE};
use super::{codes, now, FetchError, FetchService};
use crate::config::AppConfig;

/// The client id of Rave's own public client at Microsoft. Empty: not
/// registered yet, so Rave offers no device sign-in of its own (an admin can
/// still set `MICROSOFT_PUBLIC_CLIENT_ID`).
pub const RAVE_CLIENT_ID: &str = "";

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

/// MICROSOFT_TENANT, `common` when unset.
pub fn tenant(config: &AppConfig) -> String {
    config.microsoft_tenant.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("common").to_string()
}

/// Microsoft's token endpoint for the tenant (renewals of public-client
/// accounts go there too).
pub fn token_url(tenant: &str) -> String {
    format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token")
}

/// The public client and Microsoft's endpoints for it.
#[derive(Clone)]
pub struct DeviceClient {
    /// As the admin's app is described, without secret or redirect URI.
    pub provider: Provider,
    pub devicecode_url: String,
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
    let tenant = tenant(config);
    Some(DeviceClient {
        provider: Provider {
            id: "microsoft",
            client_id,
            client_secret: String::new(),
            redirect_uri: String::new(),
            auth_url: String::new(),
            token_url: token_url(&tenant),
            scope: MICROSOFT_SCOPE,
            imap_host: "outlook.office365.com",
            imap_port: 993,
        },
        devicecode_url: format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/devicecode"),
    })
}

/// How a device sign-in stands, for the browser.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DeviceStatus {
    /// Waiting for the user to enter `user_code` at `verification_uri`.
    Pending { user_code: String, verification_uri: String, expires_at: i64 },
    /// Signed in and saved.
    Connected { email: String },
    /// The user declined at Microsoft.
    Declined,
    /// The code expired before the user signed in.
    Expired,
    /// Signed in, but it could not be used: `imap` (IMAP refused the token),
    /// `limit` (as many accounts as allowed), `other_account` (Calendar
    /// turned on for one account, signed in as another), `refused`
    /// (Microsoft refused the app itself) or `failed`.
    Failed { reason: &'static str },
}

/// What a finished device sign-in hands over to be saved.
pub struct DeviceTokens {
    pub email: String,
    pub refresh: String,
    pub access: String,
    pub expires_in: i64,
    pub scope: Option<String>,
    /// The public client it signed in with (kept with the account).
    pub client_id: String,
    pub provider: Provider,
}

/// Saves a finished sign-in for the user who started it (the server's
/// `connect_oauth`); its error's code says what went wrong.
pub type Finish = Box<dyn FnOnce(DeviceTokens) -> Pin<Box<dyn Future<Output = Result<(), FetchError>> + Send>> + Send>;

struct Entry {
    /// Which start it is (a poll that ends after being replaced changes nothing).
    start: u64,
    status: DeviceStatus,
    /// When it ended (while pending: when its code expires); it is
    /// forgotten [`KEEP_FINISHED_SECS`] later.
    forget_at: i64,
    task: Option<tokio::task::JoinHandle<()>>,
}

/// Pending and recently finished device sign-ins by (user, session).
#[derive(Default)]
pub struct DeviceSignIns(Mutex<HashMap<(String, String), Entry>>, std::sync::atomic::AtomicU64);

impl DeviceSignIns {
    fn prune(map: &mut HashMap<(String, String), Entry>) {
        let now = now();
        map.retain(|_, e| {
            let keep = e.forget_at + KEEP_FINISHED_SECS > now;
            if !keep && let Some(t) = e.task.take() {
                t.abort();
            }
            keep
        });
    }

    fn finish(&self, key: &(String, String), start: u64, status: DeviceStatus) {
        let mut map = self.0.lock().unwrap();
        if let Some(e) = map.get_mut(key).filter(|e| e.start == start) {
            e.status = status;
            e.forget_at = now();
            e.task = None;
        }
    }

    /// Forget a shut-down user's sign-ins.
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

    async fn post_form(&self, url: &str, body: String) -> Result<(reqwest::StatusCode, String), FetchError> {
        let resp = self
            .http
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| FetchError::new(codes::PROTOCOL, "The sign-in service could not be reached").with_detail(e.without_url().to_string()))?;
        let status = resp.status();
        Ok((status, resp.text().await.unwrap_or_default()))
    }

    /// Start a device sign-in for `user` in `session`: the code to show.
    /// Rave polls Microsoft in the background and hands the tokens to
    /// `finish`; [`FetchService::device_status`] says how it stands.
    /// `calendar`: also ask for Graph calendars (Calendar turned on).
    pub async fn device_start(self: &Arc<Self>, user: &str, session: &str, calendar: bool, finish: Finish) -> Result<DeviceStatus, FetchError> {
        let client = self.ms_device.clone().ok_or_else(|| FetchError::new(codes::INVALID, "This sign-in is not set up").with_detail("provider"))?;
        let scope = if calendar { format!("{MICROSOFT_SCOPE} {GRAPH_CALENDAR_SCOPE}") } else { MICROSOFT_SCOPE.to_string() };
        let body = form(&[("client_id", client.provider.client_id.as_str()), ("scope", scope.as_str())]);
        let (status, text) = self.post_form(&client.devicecode_url, body).await?;
        if !status.is_success() {
            // The client id disabled or unknown (invalid_client,
            // unauthorized_client), public client flows off, a tenant that
            // does not allow the app: the admin's own app is the way out.
            let detail = error_code(&text).unwrap_or_else(|| status.as_u16().to_string());
            return Err(FetchError::new(codes::OAUTH_REFUSED, "Microsoft refused this sign-in").with_detail(detail));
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
        let start = self.device.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let interval = code.interval.unwrap_or(DEFAULT_INTERVAL).clamp(1, MAX_INTERVAL);
        // In the map before its poll starts, so the poll's outcome always finds it.
        {
            let mut map = self.device.0.lock().unwrap();
            DeviceSignIns::prune(&mut map);
            let old = map.insert(key.clone(), Entry { start, status: pending.clone(), forget_at: expires_at, task: None });
            if let Some(t) = old.and_then(|e| e.task) {
                t.abort();
            }
        }
        let task = tokio::spawn(async move {
            let status = me.device_poll(&client.provider, &code.device_code, interval, expires_at, calendar, finish).await;
            me.device.finish(&task_key, start, status);
        });
        let mut map = self.device.0.lock().unwrap();
        match map.get_mut(&key) {
            Some(e) if e.start == start => {
                // (Not when it finished already.)
                if matches!(e.status, DeviceStatus::Pending { .. }) {
                    e.task = Some(task);
                }
            }
            // Replaced or cancelled meanwhile.
            _ => task.abort(),
        }
        Ok(pending)
    }

    /// How the session's device sign-in stands; `None`: there is none (never
    /// started, ended, forgotten, or started by another session or user).
    pub fn device_status(&self, user: &str, session: &str) -> Option<DeviceStatus> {
        let mut map = self.device.0.lock().unwrap();
        DeviceSignIns::prune(&mut map);
        map.get(&(user.to_string(), session.to_string())).map(|e| e.status.clone())
    }

    /// End the session's device sign-in (Cancel, Start over). Whether there was one.
    pub fn device_cancel(&self, user: &str, session: &str) -> bool {
        let entry = self.device.0.lock().unwrap().remove(&(user.to_string(), session.to_string()));
        match entry {
            Some(mut e) => {
                if let Some(t) = e.task.take() {
                    t.abort();
                }
                true
            }
            None => false,
        }
    }

    /// RFC 8628 §3.4: one poll of the token endpoint.
    async fn device_token(&self, p: &Provider, device_code: &str) -> Result<Poll, FetchError> {
        let body = form(&[("grant_type", DEVICE_GRANT), ("client_id", p.client_id.as_str()), ("device_code", device_code)]);
        let (status, text) = self.post_form(&p.token_url, body).await?;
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
            // Refusals of the app itself, not of this user's sign-in: Microsoft
            // disabled the client id, or the tenant does not allow it.
            Some(e @ ("invalid_client" | "unauthorized_client" | "invalid_scope")) => {
                Err(FetchError::new(codes::OAUTH_REFUSED, "Microsoft refused this sign-in").with_detail(e.to_string()))
            }
            Some(e) => Err(FetchError::new(codes::PROTOCOL, "The sign-in was not accepted").with_detail(format!("{status} {e}"))),
            None => Err(FetchError::new(codes::PROTOCOL, "The sign-in was not accepted").with_detail(status.to_string())),
        }
    }

    /// Poll until the user signs in (then save it with `finish`), declines,
    /// or the code expires.
    async fn device_poll(&self, p: &Provider, device_code: &str, mut interval: u64, expires_at: i64, calendar: bool, finish: Finish) -> DeviceStatus {
        let t = loop {
            tokio::time::sleep(self.device_poll_unit * interval as u32).await;
            if now() >= expires_at {
                return DeviceStatus::Expired;
            }
            match self.device_token(p, device_code).await {
                Ok(Poll::Tokens(t)) => break t,
                Ok(Poll::Pending) => {}
                // RFC 8628 §3.5: five seconds more from now on.
                Ok(Poll::SlowDown) => interval = (interval + 5).min(MAX_INTERVAL),
                Ok(Poll::Declined) => return DeviceStatus::Declined,
                Ok(Poll::Expired) => return DeviceStatus::Expired,
                Err(e) => {
                    tracing::warn!(error = %e, "Other accounts: Microsoft device sign-in failed");
                    return DeviceStatus::Failed { reason: if e.code == codes::OAUTH_REFUSED { "refused" } else { "failed" } };
                }
            }
        };
        match self.device_finish(p, t, calendar, finish).await {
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
        }
    }

    async fn device_finish(&self, p: &Provider, t: TokenResponse, calendar: bool, finish: Finish) -> Result<String, FetchError> {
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
            // A token is for one resource, and this sign-in named two
            // (Outlook's mail and Graph's calendar) without a way to say
            // which the poll's token is for: ask for Outlook's explicitly,
            // as the redirect sign-in names it when redeeming its code.
            let mail = self.token_request(p, &[("grant_type", "refresh_token"), ("refresh_token", refresh.as_str()), ("scope", MICROSOFT_SCOPE)]).await?;
            access = mail.access_token;
            expires_in = mail.expires_in;
            if let Some(r) = mail.refresh_token {
                refresh = r;
            }
        }
        let tokens = DeviceTokens { email: email.clone(), refresh, access, expires_in, scope, client_id: p.client_id.clone(), provider: p.clone() };
        finish(tokens).await?;
        Ok(email)
    }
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
    fn only_plain_error_codes_are_read() {
        assert_eq!(error_code(r#"{"error":"authorization_pending","error_description":"AADSTS70016: ..."}"#).as_deref(), Some("authorization_pending"));
        assert_eq!(error_code(r#"{"error":"has spaces"}"#), None);
        assert_eq!(error_code("not json"), None);
    }
}
