//! The protocol side of fetching mail from the user's other accounts (the
//! server's `fetch`): connecting to another IMAP server under the admin's
//! policy ([`remote`]) with a byte budget ([`guard`]), Gmail's labels and
//! categories ([`gmail`]), delivery over LMTP ([`lmtp`]), which folders an
//! import reads into which ([`import_plan`]) and a provider's servers found
//! from its address ([`autoconfig`]). The fetch runs, the ledger, the
//! workers and the routes stay in the server, which re-exports these at
//! `crate::fetch::*`.

pub mod autoconfig;
pub mod gmail;
pub mod guard;
pub mod import_plan;
pub mod jmap;
pub mod jmap_session;
pub mod jmap_submit;
pub mod lmtp;
pub mod remote;

pub mod codes {
    /// The feature is turned off on this server.
    pub const DISABLED: &str = "FETCH_DISABLED";
    /// The other server rejected the username or password.
    pub const AUTH_FAILED: &str = "FETCH_AUTH_FAILED";
    /// The port is not one the admin allows; `detail` has it.
    pub const PORT_NOT_ALLOWED: &str = "FETCH_PORT_NOT_ALLOWED";
    /// The host is on a private network and the admin does not allow that.
    pub const HOST_NOT_ALLOWED: &str = "FETCH_HOST_NOT_ALLOWED";
    /// Unencrypted IMAP is only for test servers.
    pub const PLAIN_NOT_ALLOWED: &str = "FETCH_PLAIN_NOT_ALLOWED";
    /// STARTTLS was asked for but the server would not start TLS.
    pub const STARTTLS_FAILED: &str = "FETCH_STARTTLS_FAILED";
    /// The other server answered something unexpected; `detail` has it.
    pub const PROTOCOL: &str = "FETCH_PROTOCOL";
    /// The other server refused a change (`UID STORE` or `UID EXPUNGE`
    /// answered `NO` or `BAD`: a read-only folder, an ACL, a full quota);
    /// `detail` has its answer. The connection is still usable.
    pub const REFUSED: &str = "FETCH_REFUSED";
    /// The remote folder is missing.
    pub const FOLDER_MISSING: &str = "FETCH_FOLDER_MISSING";
    /// Delivering here failed (LMTP or APPEND); `detail` has why.
    pub const DELIVERY_FAILED: &str = "FETCH_DELIVERY_FAILED";
    /// The LMTP server refused the recipient or sender (`detail` has its
    /// reply): LMTP_RECIPIENT or the server's userdb is wrong.
    pub const RECIPIENT_REFUSED: &str = "FETCH_RECIPIENT_REFUSED";
    /// Without LMTP, fetched mail is appended with the user's login, which
    /// the server only has while they are signed in (or watched in the background).
    pub const NEEDS_LOGIN: &str = "FETCH_NEEDS_LOGIN";
    /// The user has as many accounts as FETCH_MAX_ACCOUNTS allows; `detail` has the limit.
    pub const TOO_MANY: &str = "FETCH_TOO_MANY_ACCOUNTS";
    /// The server or login of a saved account changed: its stored password
    /// is not sent anywhere else, it must be typed again.
    pub const PASSWORD_REQUIRED: &str = "FETCH_PASSWORD_REQUIRED";
    /// A required field is empty or out of range; `detail` names it.
    pub const INVALID: &str = "FETCH_INVALID";
    /// Importing the whole account is offered for Gmail only (X-GM-EXT-1).
    pub const IMPORT_NOT_GMAIL: &str = "FETCH_IMPORT_NOT_GMAIL";
    /// Gmail does not show All Mail over IMAP (Gmail's settings, Labels).
    pub const IMPORT_NO_ALL_MAIL: &str = "FETCH_IMPORT_NO_ALL_MAIL";
    /// Another account of the user is being imported (one at a time).
    pub const IMPORT_BUSY: &str = "FETCH_IMPORT_BUSY";
    /// The account is the login's own mailbox (MAIL_PROXY_USER): nothing is
    /// fetched, cleaned up or imported from it, as that would act on the very
    /// mail shown here.
    pub const OWN_MAILBOX: &str = "FETCH_OWN_MAILBOX";
    /// Imported mail of the account is being removed at the source already.
    pub const SOURCE_CLEANUP_BUSY: &str = "FETCH_SOURCE_CLEANUP_BUSY";
    /// Nothing in the folders chosen can be removed at the source.
    pub const SOURCE_CLEANUP_NOTHING: &str = "FETCH_SOURCE_CLEANUP_NOTHING";
    /// The imported mail changed since the preview (`detail`: how many now).
    pub const SOURCE_CLEANUP_CHANGED: &str = "FETCH_SOURCE_CLEANUP_CHANGED";
    /// The account has no trash folder: nothing is moved there (mail is never
    /// expunged outright at the source).
    pub const NO_TRASH: &str = "FETCH_NO_TRASH";
    /// The folder picked as the account's trash is gone at the source:
    /// nothing is moved until another is picked (or the server marks one).
    pub const TRASH_MISSING: &str = "FETCH_TRASH_MISSING";
    /// The folder given cannot be the account's trash (not listed, INBOX, or
    /// a folder of another special use), or the server marks one already.
    pub const TRASH_NOT_PICKABLE: &str = "FETCH_TRASH_NOT_PICKABLE";
    /// The other server offers neither MOVE nor UIDPLUS: moving there would
    /// need a plain EXPUNGE, which removes other messages too. Nothing is moved.
    pub const MOVE_UNSUPPORTED: &str = "FETCH_MOVE_UNSUPPORTED";
    /// A JMAP account's server offers no sending (no
    /// `urn:ietf:params:jmap:submission` in its session).
    pub const NO_SUBMISSION: &str = "FETCH_JMAP_NO_SUBMISSION";
    /// A JMAP submission was sent but its answer did not come back: the
    /// server may have sent the message, so it is not sent again.
    pub const SEND_UNCONFIRMED: &str = "FETCH_JMAP_SEND_UNCONFIRMED";
    /// The JMAP server redirected the session request to another host, which
    /// refused it without the login (`detail`: that host): the session's
    /// address there is to be entered instead.
    pub const JMAP_OTHER_HOST: &str = "FETCH_JMAP_OTHER_HOST";
    /// Calendar was turned on for one Microsoft account, and the sign-in
    /// that followed was another's.
    pub const OAUTH_OTHER_ACCOUNT: &str = "FETCH_OAUTH_OTHER_ACCOUNT";
    /// The provider refused to start a sign-in (Microsoft's devicecode
    /// endpoint: the app disabled, not allowed in the tenant, ...); `detail`
    /// has its OAuth error code.
    pub const OAUTH_REFUSED: &str = "FETCH_OAUTH_REFUSED";
}

/// A failure with a code for the frontend and an English message.
#[derive(Debug, Clone, PartialEq)]
pub struct FetchError {
    pub code: &'static str,
    pub message: String,
    pub detail: Option<String>,
}

impl FetchError {
    pub fn new(code: &'static str, message: &str) -> Self {
        FetchError { code, message: message.to_string(), detail: None }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn is_auth(&self) -> bool {
        self.code == codes::AUTH_FAILED
    }
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Some(d) => write!(f, "{} ({d})", self.message),
            None => write!(f, "{}", self.message),
        }
    }
}

/// Whether an answer of the source means Gmail limits the account for now.
pub fn is_lockout(e: &FetchError) -> bool {
    let text = format!("{} {}", e.message, e.detail.as_deref().unwrap_or("")).to_ascii_uppercase();
    ["[ALERT]", "[THROTTLED]", "[UNAVAILABLE]", "OVERQUOTA", "BANDWIDTH", "TOO MANY SIMULTANEOUS"]
        .iter()
        .any(|k| text.contains(k))
}

/// Whether an answer of another server means it limits us for now: too many
/// connections (Dovecot's `mail_max_userip_connections`, Yahoo, iCloud),
/// throttling (Outlook, Microsoft 365), `[LIMIT]` / `[INUSE]` (RFC 5530).
pub fn is_throttled(e: &FetchError) -> bool {
    let text = format!("{} {}", e.message, e.detail.as_deref().unwrap_or("")).to_ascii_uppercase();
    [
        "[LIMIT]", "[INUSE]", "[UNAVAILABLE]", "THROTTL", "TOO MANY", "MAXIMUM NUMBER OF CONNECTIONS", "CONNECTION LIMIT",
        "MAX_USERIP_CONNECTIONS", "SERVER UNAVAILABLE", "TRY AGAIN LATER", "RATE LIMIT", "LIMITS THIS ACCOUNT",
    ]
    .iter()
    .any(|k| text.contains(k))
}

