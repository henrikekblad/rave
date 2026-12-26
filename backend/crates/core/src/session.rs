//! The signed-in session as the routes see it: an account's session
//! ([`AccountSession`], the `Extension<SessionState>` every signed-in route
//! takes), how it was signed in, the mail servers it signed in to, and an
//! AI agent's reach into shared mailboxes ([`AgentAccess`]). The store of
//! sessions, their persistence and the sign-in itself are the server's
//! (`auth::session::SessionStore`, `auth::middleware`), which puts the
//! session into the request.

use std::time::{Duration, Instant};

use rave_db::shared_mailboxes::Reached;
use rave_mail::imap::client::ImapCredentials;

pub type SessionId = String;
pub type BrowserId = String;
pub type AccountId = String;

pub type SessionState = AccountSession;

/// How a session was signed in, kept with it (and persisted): the admin
/// routes under RAVE_ADMIN_REQUIRE_2FA want a session that went through
/// two-step verification, not only an account that has it enrolled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    /// The password alone (also every session from before this was recorded).
    #[default]
    Password,
    /// The password and a code from the authenticator app.
    PasswordTotp,
    /// The password and a second-factor passkey.
    PasswordPasskey,
    /// A passwordless (PRF) passkey.
    Passkey,
    /// Sign in with an OIDC provider; the mailbox credential is the linked
    /// identity. Administrator two-step is decided per provider by the
    /// administrator's explicit "trusted for administrator two-step" option;
    /// an untrusted SSO administrator still steps up with a local factor.
    Oidc,
    /// A person outside Rave (`crate::files::external`): an email address
    /// and a password checked by Rave itself, no mailbox. Such a session
    /// reaches only the routes `auth::external_scope` allows.
    External,
    /// The same, signed in on their own listener (`FILES_EXTERNAL_BIND`):
    /// valid only there, as [`AuthMethod::External`] only on the main one.
    ExternalListener,
}

impl AuthMethod {
    /// Whether the session itself went through two-step verification. A
    /// passwordless passkey counts only while passkey-only sign-in is on
    /// (otherwise the password alone opens the same account). OIDC sessions
    /// are checked against the provider's trusted setting separately.
    pub fn is_two_step(self, passkey_only: bool) -> bool {
        match self {
            AuthMethod::Password => false,
            AuthMethod::PasswordTotp | AuthMethod::PasswordPasskey => true,
            AuthMethod::Passkey => passkey_only,
            AuthMethod::Oidc | AuthMethod::External | AuthMethod::ExternalListener => false,
        }
    }
}

/// A mail server address, reused for both the IMAP and SMTP side of an
/// account's connection details.
#[derive(Debug, Clone)]
pub struct ServerEndpoint {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

#[derive(Clone)]
pub struct AccountSession {
    pub account_id: AccountId,
    pub email: String,
    #[allow(dead_code)]
    pub password: String,
    #[allow(dead_code)]
    pub user_hash: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: bool,
    /// When the session was created (Unix milliseconds), kept in the
    /// persisted copy too so it survives restarts and file copies.
    pub created_at: i64,
    pub last_accessed: Instant,
    pub timeout_override: Option<Duration>,
    /// AES-256-GCM key derived from the session token via HMAC-SHA256.
    /// Used to encrypt/decrypt IMAP folder names in API responses and requests.
    pub folder_key: [u8; 32],
    /// How the session was signed in.
    pub auth_method: AuthMethod,
    /// A local password + second-factor step-up performed on an OIDC
    /// session. The session stays `Oidc` so its sealed mailbox marker,
    /// link/provider checks and SSO restrictions remain in force.
    pub local_step_up: Option<AuthMethod>,
    /// An AI agent's session (MCP tool call, [`AccountSession::is_agent`]):
    /// its token and the shared mailboxes it reaches
    /// (`shared_mailbox::agents`). `None` for everyone else, and for an
    /// agent's session it reaches none.
    pub agent: Option<std::sync::Arc<AgentAccess>>,
}

/// The start of the account id of a session an AI agent's tool calls run as
/// (MCP, `crate::mcp`). A `:` never occurs in a signed-in session's id
/// (URL-safe base64).
pub const AGENT_ACCOUNT_PREFIX: &str = "mcp:";

impl std::fmt::Debug for AccountSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountSession")
            .field("account_id", &self.account_id)
            .field("email", &self.email)
            .field("password", &"<redacted>")
            .field("user_hash", &self.user_hash)
            .field("imap_host", &self.imap_host)
            .field("imap_port", &self.imap_port)
            .field("imap_tls", &self.imap_tls)
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .field("smtp_tls", &self.smtp_tls)
            .field("auth_method", &self.auth_method)
            .field("folder_key", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl AccountSession {
    /// Whether the session itself has gone through two-step verification:
    /// as its sign-in method, or — for an SSO session — through a local
    /// factor step-up recorded separately from `auth_method`.
    pub fn went_through_two_step(&self, passkey_only: bool) -> bool {
        self.auth_method.is_two_step(passkey_only)
            || self.local_step_up.is_some_and(|method| method.is_two_step(passkey_only))
    }

    /// Whether this is a session of a person outside Rave (by how it was
    /// signed in, or by its user hash, which no mailbox user can have).
    pub fn is_external(&self) -> bool {
        matches!(self.auth_method, AuthMethod::External | AuthMethod::ExternalListener) || rave_db::pool::is_external_hash(&self.user_hash)
    }

    /// Whether an AI agent acts through this session (an MCP tool call), not
    /// the user: such actions are not taken as the user's habits (#89).
    pub fn is_agent(&self) -> bool {
        self.account_id.starts_with(AGENT_ACCOUNT_PREFIX)
    }

    /// For an agent's session: the shared mailbox `folder` is in, when its
    /// token reaches it (`shared_mailbox::agents`).
    pub fn agent_reaches(&self, folder: &str) -> Option<&Reached> {
        self.agent.as_deref().and_then(|a| a.folder(folder))
    }

    /// The IMAP server this session signed in to.
    pub fn imap_endpoint(&self) -> ServerEndpoint {
        ServerEndpoint { host: self.imap_host.clone(), port: self.imap_port, tls: self.imap_tls }
    }

    /// The SMTP server this session signed in with.
    pub fn smtp_endpoint(&self) -> ServerEndpoint {
        ServerEndpoint { host: self.smtp_host.clone(), port: self.smtp_port, tls: self.smtp_tls }
    }

    /// The session's IMAP login: always the server it signed in to, never
    /// the configured default, so its password goes nowhere else.
    pub fn imap_creds(&self) -> ImapCredentials {
        self.imap_endpoint().imap_login(&self.email, &self.password)
    }
}


/// What an agent's session carries (`AccountSession::agent`): the token and
/// the shared mailboxes it reaches now (the server's `shared_mailbox::agents`
/// loads it at the start of every tool call).
#[derive(Debug, Clone, Default)]
pub struct AgentAccess {
    pub token_id: String,
    pub token_name: String,
    /// The token has `mail.send`.
    pub may_send: bool,
    /// The mailboxes it reaches, with the member's role in each.
    pub shared: Vec<Reached>,
}

impl AgentAccess {
    /// The reached mailbox `folder` is in (only Rave's own spelling of it).
    pub fn folder(&self, folder: &str) -> Option<&Reached> {
        let owner = rave_db::shared_mailbox_names::owner_segment(folder)?;
        self.shared.iter().find(|r| r.owner == owner)
    }

    pub fn mailbox(&self, mailbox_id: i64) -> Option<&Reached> {
        self.shared.iter().find(|r| r.mailbox_id == mailbox_id)
    }

    /// Whether the agent may write (draft) as mailbox `mailbox_id`: it
    /// reaches it and the member may send as it.
    pub fn writes_as(&self, mailbox_id: i64) -> bool {
        self.mailbox(mailbox_id).is_some_and(|r| r.role.may_send())
    }
}

impl ServerEndpoint {
    /// An IMAP login to this server.
    pub fn imap_login(&self, email: &str, password: &str) -> ImapCredentials {
        ImapCredentials { host: self.host.clone(), port: self.port, tls: self.tls, email: email.to_string(), password: password.to_string() }
    }

    /// The server of an IMAP login.
    pub fn of_imap(creds: &ImapCredentials) -> Self {
        ServerEndpoint { host: creds.host.clone(), port: creds.port, tls: creds.tls }
    }
}
