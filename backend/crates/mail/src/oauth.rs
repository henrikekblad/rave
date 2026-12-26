//! SSO mailbox sign-in (XOAUTH2) for the IMAP and SMTP clients here: the
//! password of an SSO login is a marker the server turns into an access
//! token for the configured mail server. Minting it needs the server's
//! identity providers and links, so the server installs a [`MailOAuth`] at
//! start (`auth::oidc::init`); without one every password is a password.

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;

/// Whether a mailbox token request is a definitive authentication refusal or
/// a retryable connectivity/configuration failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailOAuthError {
    AuthRefused(String),
    Unavailable(String),
}

impl std::fmt::Display for MailOAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MailOAuthError::AuthRefused(m) | MailOAuthError::Unavailable(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for MailOAuthError {}

/// Where an SSO mailbox credential is about to connect. The token is only
/// minted for the configured bundled mail server.
#[derive(Debug, Clone, Copy)]
pub enum MailEndpoint<'a> {
    Imap { host: &'a str, port: u16, tls: bool },
    Smtp { host: &'a str, port: u16, tls: bool },
    Sieve { host: &'a str, port: u16 },
}

/// What the server does for an SSO mailbox login (`auth::oidc::mail_oauth_token`).
#[async_trait]
pub trait MailOAuth: Send + Sync {
    /// The access token for `secret` when it is an SSO marker, `None` when it
    /// is a plain password.
    async fn token(&self, secret: &str, requesting_login: &str, endpoint: MailEndpoint<'_>) -> Result<Option<String>, MailOAuthError>;
}

static HOOK: OnceLock<Arc<dyn MailOAuth>> = OnceLock::new();

/// Install the server's [`MailOAuth`] (once; later calls are ignored).
pub fn install(hook: Arc<dyn MailOAuth>) {
    let _ = HOOK.set(hook);
}

/// The XOAUTH2 token for a login's password, `None` for a plain password.
pub async fn mail_oauth_token(secret: &str, requesting_login: &str, endpoint: MailEndpoint<'_>) -> Result<Option<String>, MailOAuthError> {
    match HOOK.get() {
        Some(hook) => hook.token(secret, requesting_login, endpoint).await,
        None => Ok(None),
    }
}
