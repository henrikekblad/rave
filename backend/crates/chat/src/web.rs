//! The chat routes' handlers (`routes`) are here; the server registers them
//! (its `routes::chat*`, with the session check, CSRF and the demo's rules)
//! and answers their errors, through the [`WebHost`] it installs with its
//! router ([`install`]). [`ChatUser`] takes the signed-in user from the
//! request the server's session check let through; a [`ChatError`] answers
//! as the server's `AppError` of the same shape.

use std::sync::{Arc, OnceLock};

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};

use crate::ChatError;

/// What the chat routes need of the server's HTTP side.
pub trait WebHost: Send + Sync {
    /// The signed-in user of a request the server's session check let
    /// through.
    fn session(&self, extensions: &http::Extensions) -> Option<ChatSession>;
    /// The answer when a request lacks what the server's layers add (never,
    /// behind them).
    fn missing(&self) -> Response;
    /// What the chat routes read of the server's configuration (from the
    /// request's, as the server's routes do).
    fn config(&self, extensions: &http::Extensions) -> Option<ChatConfig>;
    /// Whether this request's cookies get `Secure`.
    fn secure_cookies(&self, parts: &Parts) -> bool;
    /// A chat route's error, answered as the server answers its own.
    fn error_response(&self, e: ChatError) -> Response;
}

static WEB: OnceLock<Arc<dyn WebHost>> = OnceLock::new();

/// Set the server's HTTP side (`hosts::install_all`). A second call is ignored.
pub fn install(h: Arc<dyn WebHost>) {
    let _ = WEB.set(h);
}

/// Whether the server's HTTP side was installed (the server refuses to
/// start without it, `hosts::missing`).
pub fn installed() -> bool {
    WEB.get().is_some()
}

fn web() -> &'static dyn WebHost {
    match WEB.get() {
        Some(h) => h.as_ref(),
        None => &NoWeb,
    }
}

/// No server: no session, the error's status and message.
struct NoWeb;

impl WebHost for NoWeb {
    fn session(&self, _: &http::Extensions) -> Option<ChatSession> {
        None
    }
    fn missing(&self) -> Response {
        http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }
    fn config(&self, _: &http::Extensions) -> Option<ChatConfig> {
        None
    }
    fn secure_cookies(&self, _: &Parts) -> bool {
        true
    }
    fn error_response(&self, e: ChatError) -> Response {
        (e.status_code(), e.message().to_string()).into_response()
    }
}

/// The signed-in user of a chat request.
#[derive(Debug, Clone)]
pub struct ChatSession {
    /// Their data directory's name.
    pub user_hash: String,
    /// Their login.
    pub email: String,
}

/// The extractor of [`ChatSession`]: the server's session (its session
/// check runs in front of every chat route).
pub struct ChatUser(pub ChatSession);

impl<S: Send + Sync> FromRequestParts<S> for ChatUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        web().session(&parts.extensions).map(ChatUser).ok_or_else(|| web().missing())
    }
}

/// What the chat routes read of the server's configuration.
#[derive(Debug, Clone, Default)]
pub struct ChatConfig {
    /// `BASE_PATH`: where Rave is served under its origin.
    pub base_path: Option<String>,
    /// `WEBAUTHN_RP_ORIGIN`.
    pub webauthn_rp_origin: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for ChatConfig {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        web().config(&parts.extensions).ok_or_else(|| web().missing())
    }
}

/// Whether the cookies set in answer to this request get `Secure` (the
/// server's `COOKIE_SECURE` and trusted proxies).
pub struct SecureCookies(pub bool);

impl<S: Send + Sync> FromRequestParts<S> for SecureCookies {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(SecureCookies(web().secure_cookies(parts)))
    }
}

/// A cookie's value from the request's headers.
pub fn cookie_value(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|kv| kv.trim().strip_prefix(&format!("{name}=")).map(str::to_string))
}

impl IntoResponse for ChatError {
    fn into_response(self) -> Response {
        web().error_response(self)
    }
}
