//! Other accounts: fetch mail from the user's other IMAP accounts (Gmail, a
//! work account, ...) into their mailbox here, like Gmail's "Check mail from
//! other accounts", and optionally clean old mail up at the source.
//!
//! - Each user manages their own accounts (Settings → Mail → Other accounts);
//!   the server admin can turn the feature off (`FETCH_ACCOUNTS_ENABLED`).
//!   Passwords (app passwords) and OAuth refresh tokens are stored AES-256-GCM
//!   encrypted with a key derived from `data_dir/fetch_account.key`, bound to
//!   the user and the account (`crate::secret_box`); OAuth states use another
//!   key derived from the same file. They are never sent back to the browser.
//! - Fetching runs in the server, also while no Rave window is open: one task
//!   per fetched remote folder (INBOX, optionally Spam) IDLEs there and checks
//!   at least every 5 minutes, reconnecting with backoff (see `worker`).
//! - What was fetched is kept in a ledger (account, remote folder and UID,
//!   Message-ID, size, time, delivery). A message whose Message-ID (or, without
//!   one, hash of Date+From+Subject+size) is in the ledger is not fetched
//!   again, which also covers a changed UIDVALIDITY (see `cycle`).
//! - A new account fetches only mail that arrives from then on, unless the
//!   user asks for the last N days too; those are skipped when the mailbox
//!   here already has them (by Message-ID).
//! - Delivery (see `deliver`): over LMTP when the server has `LMTP_HOST`
//!   (Dovecot then runs the user's Sieve script, quota and duplicate checks
//!   as for any incoming mail), else IMAP APPEND into INBOX / Junk with the
//!   original arrival time and flags, with the user's own login (the
//!   background login, or the open session's).
//! - Optionally, mail fetched from an inbox is scanned with Rspamd first
//!   (`RSPAMD_SCAN`, see `spam_scan`): headers only, a rule does the rest.
//! - Cleanup at the source (see `cleanup`) moves mail older than N days to
//!   the other account's trash, but only mail that is known to have reached
//!   this server (and never mail an import brought).
//! - Delete at the source too (see `mirror`, off by default): a fetched
//!   message deleted for good here (optionally: moved to the Trash) goes to
//!   the source's trash after the next fetch run, whatever its age.
//! - Send read, starred and answered back (see `flags`, off by default):
//!   what changed here on fetched mail goes to the source after each fetch
//!   run. One way only: changes made at the source are not brought here.
//! - "Import the whole account" (see `import`, Gmail only) reads All Mail
//!   once, in the background, and APPENDs every message with its labels as
//!   tags, within a daily download budget.
//! - Its originals can then be removed at the source, a confirmed batch of
//!   folders at a time (see `source_cleanup`).
//! - Mail can also be imported from a file (see `mail_import`): a Google
//!   Takeout archive or any mbox, or an Outlook .pst file, stored the same
//!   way (`import_store`).
//!
//! The crate (#241) also keeps the Activity log ([`activity_log`]: its
//! entries, kinds and recording, which the server's calendar, Files and
//! sign-ins write with too). The server re-exports it at its old paths
//! (`crate::fetch`, `crate::activity_log`) and installs what fetching needs
//! of it ([`host::FetchHost`]: the background watch's login, waking the
//! user's sync after a delivery). The IMAP and LMTP protocols, the fetch
//! errors and autoconfig are rave-mail's; the routes, the background watch
//! and the identities' outgoing servers stay in the server.
//!
//! The moved code is as it was: the modules below name the crates at the
//! server's paths.

/// The per-user database (rave-db), as `crate::db` like in the server, with
/// the tag jobs' table as the mail import reads it.
pub(crate) mod db {
    pub use rave_db::*;

    /// The tag jobs' table (rave-db) for the mail import's jobs, whose kind
    /// has no undo (as the server's `db::tag_jobs` reads them).
    pub mod tag_jobs {
        pub use rave_db::tag_jobs::*;

        use rave_db::DbResult;
        use rusqlite::Connection;

        /// A job with its plan.
        pub fn get_job(conn: &Connection, id: &str) -> DbResult<Option<JobRow>> {
            rave_db::tag_jobs::get_job(conn, id, no_undo)
        }

        /// The jobs of `kind` (at most 50), newest first.
        pub fn list_of_kind(conn: &Connection, kind: &str) -> DbResult<Vec<JobRow>> {
            rave_db::tag_jobs::list_of_kind(conn, kind, no_undo)
        }
    }
}
/// The configuration, the API's errors and stored secrets (rave-core), as in the server.
pub(crate) use rave_core::{config, error, secret_box};
/// The user's mailbox over IMAP and `TLS_CA_CERT_PATH` (rave-mail), as in the server.
pub(crate) use rave_mail::{extra_ca, imap};
/// IMAP modified UTF-7 and tag keywords (rave-sieve), as in the server.
pub(crate) use rave_sieve::{imap_utf7, tag_keywords};
/// The usage counters (rave-db), as `crate::internal_stats` like in the server.
pub(crate) use rave_db::internal_stats;
/// This crate as `crate::fetch`, like in the server.
pub(crate) use crate as fetch;

/// The users' databases (rave-db), as `crate::auth::user_data` like in the server.
#[cfg(test)]
pub(crate) mod auth {
    pub use rave_db::user_data;
}

/// What a Google grant holds (rave-db), as `crate::calendar::google` like in the server.
pub(crate) mod calendar {
    pub mod google {
        pub use rave_db::google::*;
    }
}

/// The split inbox's header facts (rave-mail), as `crate::inbox_tabs::signals` like in the server.
pub(crate) mod inbox_tabs {
    pub use rave_mail::signals;
}

/// Files' store, names and kinds (rave-files), as `crate::files` like in the server.
pub(crate) mod files {
    pub use rave_files::{kinds, names, store};
}

/// The zip archives' limits (rave-files), as `crate::files_import::takeout` like in the server.
pub(crate) mod files_import {
    pub mod takeout {
        pub use rave_files::archive::*;
    }
}

/// Free disk space (rave-core), as `crate::body_cache::free_bytes` like in the server.
pub(crate) mod body_cache {
    pub use rave_core::disk::free_bytes;
}

/// The key files (rave-core), as `crate::link_proxy` like in the server.
pub(crate) mod link_proxy {
    pub use rave_core::key_file::load_or_create_key_file;
}

/// Trash or Junk expired here (rave-db), as `crate::auto_empty` like in the server.
#[cfg(test)]
pub(crate) mod auto_empty {
    pub use rave_db::auto_empty::{forget, Kind};
}

/// The transport to the user's mail server (rave-mail), as `crate::mail_transport` like in the server.
#[cfg(test)]
pub(crate) mod mail_transport {
    pub use rave_mail::mail_transport::MailTransport;
}

pub mod activity_log;
pub use rave_mail::fetch::autoconfig;
pub mod cleanup;
pub mod cycle;
pub mod deliver;
#[cfg(test)]
mod flags_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod fake;
#[cfg(any(test, feature = "test-support"))]
pub mod fake_jmap;
#[cfg(test)]
mod jmap_tests;
#[cfg(test)]
mod jmap_e2e;
pub use rave_mail::fetch::gmail;
pub mod import;
pub mod import_imap;
pub mod import_store;
#[cfg(test)]
mod import_imap_e2e;
#[cfg(test)]
mod import_imap_tests;
pub use rave_mail::fetch::import_plan;
#[cfg(test)]
mod import_tests;
pub use rave_mail::fetch::lmtp;
pub mod mail_import;
pub mod matching;
pub mod mirror;
pub mod flags;
pub mod flags_in;
#[cfg(test)]
mod flags_in_tests;
pub mod host;
pub mod oauth;
pub mod oauth_device;
pub use rave_mail::fetch::remote;
/// JMAP servers as other accounts (rave-mail).
pub use rave_mail::fetch::jmap as remote_jmap;
pub mod source;
pub mod source_cleanup;
#[cfg(test)]
mod source_cleanup_tests;
pub mod spam;
pub mod spam_scan;
#[cfg(test)]
mod flow_tests;
pub mod worker;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::secret_box::SecretBox;

use crate::config::AppConfig;
use crate::db::fetch_accounts::FetchAccount;
use crate::imap::client::{ImapClient, ImapCredentials};
use remote::{RemoteConnector, RemoteLogin, Security};

/// Error codes of this feature (translated in the frontend, `errors.server`).
pub use rave_mail::fetch::{FetchError, codes};

// `From<FetchError> for AppError` is rave-core's (`rave_core::error`).

/// What the admin allows other accounts to connect to (`FETCH_ALLOWED_PORTS`,
/// `FETCH_ALLOW_PRIVATE_HOSTS`, `FETCH_ALLOW_PLAIN_IMAP`, `TLS_CA_CERT_PATH`).
pub fn net_policy(config: &AppConfig) -> remote::NetPolicy {
    remote::NetPolicy {
        allowed_ports: crate::config::parse_ports(&config.fetch_allowed_ports),
        allow_private: config.fetch_allow_private_hosts,
        allow_plain: config.fetch_allow_plain_imap,
        extra_ca: crate::extra_ca::global(),
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Where fetched mail is delivered.
#[derive(Debug, Clone)]
pub struct LmtpTarget {
    pub host: String,
    pub port: u16,
    /// `{login}` / `{local}` template for the recipient.
    pub recipient: String,
}

impl LmtpTarget {
    pub fn from_config(config: &AppConfig) -> Option<Self> {
        let host = config.lmtp_host.clone().filter(|h| !h.trim().is_empty())?;
        Some(LmtpTarget { host, port: config.lmtp_port, recipient: config.lmtp_recipient.clone() })
    }

    /// The LMTP recipient for a user whose login here is `login`.
    pub fn recipient_for(&self, login: &str) -> String {
        let local = login.split('@').next().unwrap_or(login);
        self.recipient.replace("{login}", login).replace("{local}", local)
    }
}

type AccountLock = Arc<tokio::sync::Mutex<()>>;

/// The other-accounts feature of this server.
pub struct FetchService {
    /// Stored passwords and refresh tokens.
    secrets: SecretBox,
    /// OAuth sign-in states (they travel through the browser).
    pub(crate) states: SecretBox,
    /// Key of the import ids (`X-Rave-Import-Id:`, see `import_id`).
    import_key: Vec<u8>,
    pub db: Arc<db::pool::DbPoolManager>,
    pub connector: Arc<dyn RemoteConnector>,
    /// The local mail server (APPEND, Message-ID lookups).
    pub local_imap: Arc<dyn ImapClient>,
    pub lmtp: Option<LmtpTarget>,
    /// MAIL_PROXY_LOGIN (lower case): the mail server hands this login on to
    /// another IMAP server, so LMTP would deliver to a mailbox nobody reads
    /// any more; its fetched mail is stored with IMAP APPEND (through the
    /// proxy) instead.
    pub lmtp_skip: Option<String>,
    /// MAIL_PROXY_USER (lower case): with `lmtp_skip`, the other account that
    /// is the proxied login's own mailbox (see `is_own_mailbox`).
    pub proxy_user: Option<String>,
    pub allow_plain: bool,
    /// Larger messages are not fetched (FETCH_MAX_MESSAGE_MB).
    pub max_message_bytes: u32,
    /// FETCH_MAX_ACCOUNTS.
    pub max_accounts: u32,
    /// Message bodies downloaded at once, server-wide
    /// (FETCH_MAX_PARALLEL_DOWNLOADS): bounds the memory they take.
    pub downloads: Arc<tokio::sync::Semaphore>,
    /// Logins of open sessions, for APPEND when no background login is kept.
    session_logins: Mutex<HashMap<String, ImapCredentials>>,
    /// OAuth providers the admin set up (Google, Microsoft).
    pub oauth: Vec<oauth::Provider>,
    /// Sign in with Microsoft with a code (Rave's public client), offered
    /// when the admin set up no app of their own.
    pub ms_device: Option<oauth_device::DeviceClient>,
    /// Microsoft's sign-in service: accounts signed in with a public client
    /// are renewed there, at the tenant and with the client id they keep
    /// (tests point it at a fake).
    pub ms_login_base: String,
    /// Device sign-ins pending or just finished.
    pub device: oauth_device::DeviceSignIns,
    /// One second of a device sign-in's poll interval (shorter in tests).
    pub device_poll_unit: std::time::Duration,
    pub tokens: oauth::TokenCache,
    pub(crate) http: reqwest::Client,
    /// One fetch or cleanup per account at a time (the import takes it per message).
    account_locks: Mutex<HashMap<(String, i64), AccountLock>>,
    /// Bytes an import may download from one account in 24 hours
    /// (FETCH_IMPORT_DAILY_MB; Gmail allows about 2.5 GB a day).
    pub import_daily_bytes: u64,
    /// The interval of the checks that do not wait for IDLE
    /// (FETCH_POLL_MINUTES); `None`: none while IDLE works.
    pub poll: Option<std::time::Duration>,
    pub(crate) workers: worker::Workers,
    /// Scans fetched inbox mail for spam before delivery (`RSPAMD_SCAN`);
    /// `None`: off.
    pub spam_scan: Option<Arc<spam_scan::Scanner>>,
}

static GLOBAL: OnceLock<Arc<FetchService>> = OnceLock::new();

/// The running service, when the feature is on.
pub fn global() -> Option<&'static Arc<FetchService>> {
    GLOBAL.get()
}

/// Set up the feature (unless `FETCH_ACCOUNTS_ENABLED=false`) and start the
/// background workers of users with accounts.
pub async fn init(
    config: &AppConfig,
    db: Arc<db::pool::DbPoolManager>,
    local_imap: Arc<dyn ImapClient>,
) -> Result<Option<Arc<FetchService>>, String> {
    if !config.fetch_accounts_enabled {
        tracing::info!("Other accounts off (FETCH_ACCOUNTS_ENABLED=false)");
        return Ok(None);
    }
    let key = crate::link_proxy::load_or_create_key_file(&config.data_dir, "fetch_account.key")?;
    let max_message_bytes = config.fetch_max_message_mb.clamp(1, 1024).saturating_mul(1024 * 1024);
    let connector = Arc::new(remote::RealConnector {
        policy: net_policy(config),
        max_literal: max_message_bytes as u64 + (1 << 20),
    });
    let mut svc = FetchService::new(&key, db, connector, local_imap, LmtpTarget::from_config(config), config.fetch_allow_plain_imap);
    svc.oauth = oauth::providers(config);
    svc.ms_device = oauth_device::device_client(config);
    if oauth_device::tenant(config).is_none() {
        tracing::warn!("MICROSOFT_TENANT is not a tenant (common, organizations, consumers, a tenant id or domain): Sign in with Microsoft is not offered");
    }
    svc.lmtp_skip = Some(config.mail_proxy_login.trim().to_lowercase()).filter(|l| !l.is_empty());
    svc.proxy_user = Some(config.mail_proxy_user.trim().to_lowercase()).filter(|u| !u.is_empty());
    svc.max_message_bytes = max_message_bytes;
    svc.downloads = Arc::new(tokio::sync::Semaphore::new(config.fetch_max_parallel_downloads.max(1) as usize));
    svc.max_accounts = config.fetch_max_accounts;
    svc.import_daily_bytes = u64::from(config.fetch_import_daily_mb.max(1)) * 1024 * 1024;
    svc.poll = config.fetch_poll();
    svc.spam_scan = spam_scan::Scanner::from_config(config).map(Arc::new);
    if svc.spam_scan.is_some() {
        tracing::info!(timeout_secs = config.rspamd_scan_timeout().as_secs(), "Other accounts: fetched inbox mail is scanned by Rspamd (RSPAMD_SCAN)");
    }
    if config.fetch_poll_minutes > crate::config::FETCH_POLL_MAX_MINUTES {
        tracing::warn!(minutes = config.fetch_poll_minutes, max = crate::config::FETCH_POLL_MAX_MINUTES, "FETCH_POLL_MINUTES is above its maximum; using the maximum");
    }
    match svc.poll {
        Some(p) if p != remote::DEFAULT_POLL => tracing::info!(minutes = p.as_secs() / 60, "Other accounts: checked every FETCH_POLL_MINUTES besides IDLE"),
        Some(_) => {}
        None => tracing::info!("Other accounts: no periodic check while IDLE works (FETCH_POLL_MINUTES=0)"),
    }
    let svc = Arc::new(svc);
    if !svc.oauth.is_empty() {
        let ids: Vec<&str> = svc.oauth.iter().map(|p| p.id).collect();
        tracing::info!(providers = ?ids, "Other accounts: OAuth sign-in offered");
    }
    if svc.ms_device.is_some() {
        tracing::info!("Other accounts: Sign in with Microsoft offered with a code (public client)");
    }
    if config.fetch_allow_plain_imap {
        tracing::warn!("FETCH_ALLOW_PLAIN_IMAP is on: other accounts may use unencrypted IMAP (for testing only)");
    }
    match &svc.lmtp {
        Some(l) => tracing::info!(host = %l.host, port = l.port, "Other accounts: delivering over LMTP"),
        None => tracing::info!("Other accounts: delivering with IMAP APPEND (no LMTP_HOST)"),
    }
    if let (Some(login), Some(_)) = (&svc.lmtp_skip, &svc.lmtp) {
        tracing::info!(login = %login, "Other accounts: MAIL_PROXY_LOGIN's mail is stored with IMAP APPEND (its mailbox is behind a proxy)");
    }
    svc.switch_off_own_mailbox(config).await;
    // Secrets from before purpose keys: store them anew, then stop reading the old form.
    let (migrated, unreadable, failed) = svc.migrate_secrets(&config.data_dir).await;
    if failed == 0 {
        svc.secrets.retire_legacy();
    }
    tracing::info!(migrated, unreadable, failed, legacy_off = failed == 0, "Other accounts: stored secrets checked");
    // Jobs the Activity log still shows as running were cut off by the restart.
    for user in db::pool::users_with_db(&config.data_dir) {
        crate::activity_log::mark_interrupted(&svc.db, &user).await;
    }
    let _ = GLOBAL.set(Arc::clone(&svc));
    mail_import::init(mail_import::Env {
        svc: Arc::clone(&svc),
        data_dir: std::path::PathBuf::from(&config.data_dir),
        files_dir: config.files_dir().map(str::to_string),
    });
    worker::start(Arc::clone(&svc), &config.data_dir).await;
    Ok(Some(svc))
}

impl FetchService {
    pub fn new(
        key: &[u8],
        db: Arc<db::pool::DbPoolManager>,
        connector: Arc<dyn RemoteConnector>,
        local_imap: Arc<dyn ImapClient>,
        lmtp: Option<LmtpTarget>,
        allow_plain: bool,
    ) -> Self {
        FetchService {
            secrets: SecretBox::derive(key, "fetch-account-secret", true),
            states: SecretBox::derive(key, "fetch-oauth-state", false),
            import_key: import_imap::import_key(key),
            db,
            connector,
            local_imap,
            lmtp,
            lmtp_skip: None,
            proxy_user: None,
            allow_plain,
            max_message_bytes: 50 * 1024 * 1024,
            max_accounts: 10,
            downloads: Arc::new(tokio::sync::Semaphore::new(4)),
            session_logins: Mutex::new(HashMap::new()),
            oauth: Vec::new(),
            ms_device: None,
            ms_login_base: oauth_device::LOGIN_BASE.to_string(),
            device: oauth_device::DeviceSignIns::default(),
            device_poll_unit: std::time::Duration::from_secs(1),
            tokens: oauth::TokenCache::default(),
            http: oauth::http_client(),
            account_locks: Mutex::new(HashMap::new()),
            import_daily_bytes: import::DEFAULT_DAILY_BYTES,
            poll: Some(remote::DEFAULT_POLL),
            workers: worker::Workers::default(),
            spam_scan: None,
        }
    }

    fn aad(user_hash: &str, account_id: i64) -> String {
        format!("fetch-account|{user_hash}|{account_id}")
    }

    /// Seal an account's password or refresh token, bound to the user and account.
    pub fn seal_secret(&self, user_hash: &str, account_id: i64, plain: &[u8]) -> Vec<u8> {
        self.secrets.seal(&Self::aad(user_hash, account_id), plain)
    }

    /// A sealer for a user's accounts that can be moved into a database
    /// closure (for a new account, whose id is known only after the insert).
    pub fn sealer(&self, user_hash: &str) -> impl Fn(i64, &[u8]) -> Vec<u8> + Send + Sync + 'static {
        let (secrets, user) = (self.secrets.clone(), user_hash.to_string());
        move |id, plain| secrets.seal(&Self::aad(&user, id), plain)
    }

    /// The `X-Rave-Import-Id:` of a ledger key of a user's account (see
    /// `import_imap::import_id`).
    pub fn import_id(&self, user_hash: &str, account_id: i64, key: &str) -> String {
        import_imap::import_id(&self.import_key, user_hash, account_id, key)
    }

    /// Open an account's stored secret: the text, and whether it was stored in
    /// the old form (it is then stored again in the new one).
    pub fn open_secret(&self, user_hash: &str, account: &FetchAccount) -> Result<(String, bool), FetchError> {
        self.secrets
            .open(&Self::aad(user_hash, account.id), &account.password_enc)
            .and_then(|(p, legacy)| String::from_utf8(p).ok().map(|p| (p, legacy)))
            .ok_or_else(|| FetchError::new(codes::AUTH_FAILED, "The stored password cannot be read; enter it again"))
    }

    /// Store an account's secret anew, unless it was changed meanwhile
    /// (compare-and-set against the ciphertext it replaces).
    pub async fn store_secret(&self, user_hash: &str, account_id: i64, old: Vec<u8>, plain: &str) -> bool {
        let new = self.seal_secret(user_hash, account_id, plain.as_bytes());
        db::pool::with_user_db(&self.db, user_hash, move |c| db::fetch_accounts::replace_secret(c, account_id, &old, &new))
            .await
            .unwrap_or(false)
    }

    /// The login of a stored account (its password; OAuth: see `login_for`).
    async fn password_login(&self, user_hash: &str, account: &FetchAccount) -> Result<RemoteLogin, FetchError> {
        let (password, legacy) = self.open_secret(user_hash, account)?;
        if legacy {
            self.store_secret(user_hash, account.id, account.password_enc.clone(), &password).await;
        }
        Ok(RemoteLogin {
            host: account.host.clone(),
            port: account.port,
            security: Security::parse(&account.security).unwrap_or(Security::Tls),
            username: account.username.clone(),
            password,
            xoauth2: false,
            jmap: self.jmap_login(user_hash, account),
        })
    }

    /// How a JMAP account (`protocol` "jmap") reaches its server; `None` for IMAP.
    pub fn jmap_login(&self, user_hash: &str, account: &FetchAccount) -> Option<remote_jmap::JmapLogin> {
        if account.protocol != "jmap" {
            return None;
        }
        Some(remote_jmap::JmapLogin {
            url: account.jmap_url.clone().unwrap_or_default(),
            bearer: account.auth == "token",
            store: remote_jmap::UidStore { db: Arc::clone(&self.db), user_hash: user_hash.to_string(), account_id: account.id },
        })
    }

    /// The login to use now (OAuth accounts get a fresh access token).
    pub async fn login_for(&self, user_hash: &str, account: &FetchAccount) -> Result<RemoteLogin, FetchError> {
        if !account.is_oauth() {
            return self.password_login(user_hash, account).await;
        }
        let token = self.access_token(user_hash, account).await?;
        Ok(RemoteLogin {
            host: account.host.clone(),
            port: account.port,
            security: Security::parse(&account.security).unwrap_or(Security::Tls),
            username: account.username.clone(),
            password: token,
            xoauth2: true,
            jmap: None,
        })
    }

    /// Keep the login of an open session for APPEND (in memory only).
    pub fn note_session(&self, user_hash: &str, creds: ImapCredentials) {
        self.session_logins.lock().unwrap().insert(user_hash.to_string(), creds);
    }

    /// The user's own login for APPEND and lookups: the background login, else
    /// that of a session seen since the server started.
    pub fn local_login(&self, user_hash: &str) -> Option<ImapCredentials> {
        host::host()
            .background_login(user_hash)
            .or_else(|| self.session_logins.lock().unwrap().get(user_hash).cloned())
    }

    /// LMTP for the user whose login here is `login`, unless that login is
    /// MAIL_PROXY_LOGIN (stored with APPEND then).
    pub fn lmtp_for(&self, login: &str) -> Option<&LmtpTarget> {
        let skipped = self.lmtp_skip.as_deref().is_some_and(|s| s == login.trim().to_lowercase());
        self.lmtp.as_ref().filter(|_| !skipped)
    }

    /// Whether the other account `username` of the user `local_login` is that
    /// user's own mailbox: MAIL_PROXY_LOGIN handed on to MAIL_PROXY_USER.
    /// Fetching it would copy every message into itself (APPEND goes through
    /// the proxy into the same mailbox); it can only send.
    pub fn is_own_mailbox(&self, local_login: &str, username: &str) -> bool {
        match (&self.lmtp_skip, &self.proxy_user) {
            (Some(login), Some(user)) => *login == local_login.trim().to_lowercase() && *user == username.trim().to_lowercase(),
            _ => false,
        }
    }

    /// At start: receiving off for MAIL_PROXY_LOGIN's other account that is
    /// its own mailbox (an account fetched into the local mailbox before the
    /// login was handed on). Sending and its addresses stay.
    async fn switch_off_own_mailbox(&self, config: &AppConfig) {
        let (Some(login), Some(user)) = (self.lmtp_skip.clone(), self.proxy_user.clone()) else {
            return;
        };
        let user_hash = config.user_hash(&login);
        if !std::path::Path::new(&config.data_dir).join(&user_hash).join("db.sqlite").exists() {
            return;
        }
        let now = now();
        let result = db::pool::with_user_db(&self.db, &user_hash, move |c| {
            c.execute(
                "UPDATE fetch_accounts SET enabled = 0, updated_at = ?3
                 WHERE enabled = 1 AND lower(trim(username)) = ?1 AND lower(trim(local_login)) = ?2",
                rusqlite::params![user, login, now],
            )
            .map_err(|e| e.to_string())
        })
        .await;
        match result {
            Ok(0) => {}
            Ok(n) => tracing::info!(accounts = n, "Other accounts: receiving switched off for the proxied login's own mailbox (MAIL_PROXY_USER)"),
            Err(e) => tracing::warn!(error = %e, "Other accounts: could not switch off receiving for the proxied login's own mailbox"),
        }
    }

    /// Drop the logins of users without a live session (signed out, or timed
    /// out: called after the session store's periodic purge).
    pub fn retain_sessions(&self, alive: impl Fn(&str) -> bool) {
        self.session_logins.lock().unwrap().retain(|user, _| alive(user));
    }

    /// Store every account secret still in the old form again in the new one
    /// (compare-and-set per row, so a concurrent change wins and an
    /// interrupted run is finished at the next start). Returns
    /// (re-sealed, unreadable, failed).
    pub async fn migrate_secrets(&self, data_dir: &str) -> (u32, u32, u32) {
        let (mut migrated, mut unreadable, mut failed) = (0, 0, 0);
        for user in db::pool::users_with_db(data_dir) {
            let accounts = match db::pool::with_user_db(&self.db, &user, db::fetch_accounts::list_accounts).await {
                Ok(a) => a,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            for a in accounts {
                match self.open_secret(&user, &a) {
                    Ok((plain, true)) => {
                        if self.store_secret(&user, a.id, a.password_enc.clone(), &plain).await {
                            migrated += 1;
                        } else {
                            failed += 1;
                        }
                    }
                    Ok((_, false)) => {}
                    Err(_) => unreadable += 1,
                }
            }
        }
        (migrated, unreadable, failed)
    }

    /// The user's last session here ended: drop the login kept from it.
    pub fn forget_session(&self, user_hash: &str) {
        self.session_logins.lock().unwrap().remove(user_hash);
    }

    /// Forget a session login the server rejected.
    pub fn session_rejected(&self, user_hash: &str, password: &str) {
        let mut logins = self.session_logins.lock().unwrap();
        if logins.get(user_hash).is_some_and(|c| c.password == password) {
            logins.remove(user_hash);
        }
    }

    pub fn account_lock(&self, user_hash: &str, id: i64) -> Arc<tokio::sync::Mutex<()>> {
        self.account_locks
            .lock()
            .unwrap()
            .entry((user_hash.to_string(), id))
            .or_default()
            .clone()
    }

    /// Fetch one account now (all its folders), waiting for a fetch already
    /// running. Records the outcome in the account's status.
    pub async fn fetch_now(&self, user_hash: &str, id: i64) -> Result<cycle::Report, FetchError> {
        self.fetch_now_as(user_hash, id, crate::activity_log::trigger::MANUAL).await
    }

    /// `fetch_now`, started by `trigger` (the Activity log's entry).
    pub async fn fetch_now_as(&self, user_hash: &str, id: i64, trigger: &str) -> Result<cycle::Report, FetchError> {
        let lock = self.account_lock(user_hash, id);
        let _one = lock.lock().await;
        let account = self.load_fetchable(user_hash, id).await?;
        let result = cycle::run_account_as(self, user_hash, &account, trigger).await;
        self.record(user_hash, id, result.as_ref().map(|_| ()).map_err(Clone::clone)).await;
        self.log_fetch(user_hash, &account, trigger, None, &result).await;
        result.map(|(r, _)| r)
    }

    /// The Activity log's entry of a fetch run (`folder`: the one folder it
    /// ran on; else every folder, listed in its details).
    pub(crate) async fn log_fetch(
        &self,
        user_hash: &str,
        account: &FetchAccount,
        trigger: &str,
        folder: Option<&str>,
        result: &Result<cycle::AccountRun, FetchError>,
    ) {
        let entry = self.fetch_entry(account, trigger, folder, result);
        crate::activity_log::record(&self.db, user_hash, entry).await;
    }

    /// The Activity log's entry of a fetch (`log_fetch`).
    pub(crate) fn fetch_entry(
        &self,
        account: &FetchAccount,
        trigger: &str,
        folder: Option<&str>,
        result: &Result<cycle::AccountRun, FetchError>,
    ) -> crate::db::activity_log::NewEntry {
        use crate::activity_log::{self as log, kind, outcome};
        let kind = if account.backfill_days.is_some() { kind::BACKFILL } else { kind::FETCH };
        let mut entry = log::account_entry(account, kind, trigger, outcome::OK);
        entry.folder = folder.map(str::to_string);
        let policy = serde_json::json!({
            "fetch_spam": account.fetch_spam,
            "backfill_days": account.backfill_days,
            "max_message_mb": self.max_message_bytes / (1024 * 1024),
        });
        match result {
            Ok((report, folders)) => {
                let folders: Vec<serde_json::Value> = folders.iter().map(|(f, r)| serde_json::json!({ "folder": f, "counts": r })).collect();
                entry.details = serde_json::json!({ "counts": report, "folders": folders, "policy": policy });
                entry
            }
            Err(e) => {
                entry.details = serde_json::json!({ "policy": policy });
                log::failed(entry, e)
            }
        }
    }

    /// `load`, refusing the login's own mailbox (`is_own_mailbox`): for what
    /// reads or changes the account's mail (fetch, cleanup, import), which
    /// would act on the very mail it shows. Sending stays.
    pub async fn load_fetchable(&self, user_hash: &str, id: i64) -> Result<FetchAccount, FetchError> {
        let account = self.load(user_hash, id).await?;
        if self.is_own_mailbox(&account.local_login, &account.username) {
            return Err(FetchError::new(codes::OWN_MAILBOX, "This account is your mailbox itself: there is nothing to fetch, clean up or import"));
        }
        Ok(account)
    }

    pub async fn load(&self, user_hash: &str, id: i64) -> Result<FetchAccount, FetchError> {
        db::pool::with_user_db(&self.db, user_hash, move |c| db::fetch_accounts::get_account(c, id))
            .await
            .map_err(|e| FetchError::new(codes::PROTOCOL, &e.to_string()))?
            .ok_or_else(|| FetchError::new(codes::INVALID, "No such account"))
    }

    /// Store how a fetch went.
    pub async fn record(&self, user_hash: &str, id: i64, result: Result<(), FetchError>) {
        let at = now();
        let saved = db::pool::with_user_db(&self.db, user_hash, move |c| match &result {
            Ok(()) => db::fetch_accounts::set_ok(c, id, at),
            Err(e) => db::fetch_accounts::set_error(c, id, e.code, &e.to_string(), at),
        })
        .await;
        if let Err(e) = saved {
            tracing::warn!(error = %e, "Other accounts: could not save the status");
        }
    }
}

/// Whether the user fetches mail from other accounts here: the feature is on
/// and they have an enabled account. Such a user's login is kept beyond the
/// session timeout and their mailbox watched by the background watch
/// (`realtime::background`), whether the mail is stored with that login
/// (APPEND) or over LMTP: fetched mail reaches the cache, the counts,
/// push and webhooks without a Rave window open (#172). Turning off or
/// removing the last account (or signing out of the last session) lets the
/// login go as usual.
pub async fn user_fetches(db: &db::pool::DbPoolManager, user_hash: &str) -> bool {
    if global().is_none() {
        return false;
    }
    db::pool::with_user_db(db, user_hash, |c| Ok::<_, crate::db::DbError>(db::fetch_accounts::has_enabled(c))).await.unwrap_or(false)
}

/// Fetched mail was delivered for the user: have their sync worker take it
/// in now (cache, folder counts, search, push, webhooks), not at the next
/// keepalive or IDLE news (which does not come for a folder other than the
/// inbox, nor without a watch). Uses the background watch's login; with
/// none, rings a worker only if one runs.
pub fn delivered(user_hash: &str) {
    host::host().delivered(user_hash);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Secrets are bound to the user and account; one stored before is
    /// still read, and stored again in the new form on first use.
    #[tokio::test]
    async fn secrets_are_bound_and_old_ones_upgraded() {
        use aes_gcm::aead::{Aead, KeyInit};
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_str().unwrap().to_string();
        crate::auth::user_data::provision_user_data(&dir, "ab12").unwrap();
        let db = Arc::new(db::pool::DbPoolManager::new(dir, 2, std::time::Duration::from_secs(60), 10));
        let svc = fake::service(Arc::clone(&db), fake::FakeRemote::new(), None);
        // The old form: nonce || ciphertext under the file key ([3; 32] in fake::service).
        let file = aes_gcm::Aes256Gcm::new(aes_gcm::Key::<aes_gcm::Aes256Gcm>::from_slice(&[3u8; 32]));
        let mut old = vec![9u8; 12];
        old.extend(file.encrypt(aes_gcm::Nonce::from_slice(&[9u8; 12]), &b"secret"[..]).unwrap());
        let old2 = old.clone();
        let id = db::pool::with_user_db(&db, "ab12", move |c| {
            c.execute(
                "INSERT INTO fetch_accounts (name, host, username, password_enc, created_at, updated_at) VALUES ('g', 'h', 'u', ?1, 1, 1)",
                [old2],
            )?;
            Ok::<_, crate::db::DbError>(c.last_insert_rowid())
        })
        .await
        .unwrap();
        let account = svc.load("ab12", id).await.unwrap();
        assert_eq!(svc.login_for("ab12", &account).await.unwrap().password, "secret");
        let account = svc.load("ab12", id).await.unwrap();
        assert_ne!(account.password_enc, old, "stored again");
        assert_eq!(account.password_enc[0], 2);
        assert_eq!(svc.open_secret("ab12", &account).unwrap(), ("secret".to_string(), false));
        // Bound: another user's or account's row does not open it.
        let mut moved = account.clone();
        moved.id += 1;
        assert!(svc.open_secret("ab12", &moved).is_err());
        assert!(svc.open_secret("cd34", &account).is_err());
    }

    /// The startup migration re-seals old-form secrets (compare-and-set) and
    /// then retires the old form.
    #[tokio::test]
    async fn startup_migration_reseals_old_secrets() {
        use aes_gcm::aead::{Aead, KeyInit};
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_str().unwrap().to_string();
        crate::auth::user_data::provision_user_data(&dir, "ab12").unwrap();
        let db = Arc::new(db::pool::DbPoolManager::new(dir.clone(), 2, std::time::Duration::from_secs(60), 10));
        let svc = fake::service(Arc::clone(&db), fake::FakeRemote::new(), None);
        let file = aes_gcm::Aes256Gcm::new(aes_gcm::Key::<aes_gcm::Aes256Gcm>::from_slice(&[3u8; 32]));
        let mut old = vec![7u8; 12];
        old.extend(file.encrypt(aes_gcm::Nonce::from_slice(&[7u8; 12]), &b"secret"[..]).unwrap());
        let stored = old.clone();
        let id = db::pool::with_user_db(&db, "ab12", move |c| {
            c.execute(
                "INSERT INTO fetch_accounts (name, host, username, password_enc, created_at, updated_at) VALUES ('g', 'h', 'u', ?1, 1, 1)",
                [stored],
            )?;
            c.execute(
                "INSERT INTO fetch_accounts (name, host, username, password_enc, created_at, updated_at) VALUES ('x', 'h', 'u', x'0011', 1, 1)",
                [],
            )?;
            Ok::<_, crate::db::DbError>(c.last_insert_rowid() - 1)
        })
        .await
        .unwrap();
        assert_eq!(svc.migrate_secrets(&dir).await, (1, 1, 0));
        let account = svc.load("ab12", id).await.unwrap();
        assert_eq!(svc.open_secret("ab12", &account).unwrap(), ("secret".to_string(), false));
        // Run again: nothing left to do.
        assert_eq!(svc.migrate_secrets(&dir).await, (0, 1, 0));
        svc.secrets.retire_legacy();
        let mut stale = account.clone();
        stale.password_enc = old;
        assert!(svc.open_secret("ab12", &stale).is_err(), "the old form is no longer read");
    }

    #[tokio::test]
    async fn logins_are_kept_only_as_long_as_needed() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_str().unwrap().to_string();
        crate::auth::user_data::provision_user_data(&dir, "ab12").unwrap();
        let db = Arc::new(db::pool::DbPoolManager::new(dir, 2, std::time::Duration::from_secs(60), 10));
        let creds = ImapCredentials { host: "h".into(), port: 993, tls: true, email: "a@h".into(), password: "pw".into() };
        let svc = fake::service(Arc::clone(&db), fake::FakeRemote::new(), None);
        svc.note_session("ab12", creds);
        assert!(svc.local_login("ab12").is_some());
        svc.forget_session("ab12");
        assert!(svc.local_login("ab12").is_none(), "gone with the last session");
        // A session that timed out: dropped after the session store's purge.
        svc.note_session("ab12", ImapCredentials { host: "h".into(), port: 993, tls: true, email: "a@h".into(), password: "pw".into() });
        svc.note_session("cd34", ImapCredentials { host: "h".into(), port: 993, tls: true, email: "b@h".into(), password: "pw".into() });
        svc.retain_sessions(|user| user == "cd34");
        assert!(svc.local_login("ab12").is_none());
        assert!(svc.local_login("cd34").is_some());
    }

    /// MAIL_PROXY_LOGIN handed on to MAIL_PROXY_USER: the other account for
    /// that mailbox gets receiving switched off at start; others stay.
    #[tokio::test]
    async fn the_proxied_logins_own_mailbox_is_not_received_from() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_str().unwrap().to_string();
        let login = "anna@own.example";
        let user = crate::auth::user_data::hash_email(login);
        crate::auth::user_data::provision_user_data(&dir, &user).unwrap();
        let db = Arc::new(db::pool::DbPoolManager::new(dir.clone(), 2, std::time::Duration::from_secs(60), 10));
        db::pool::with_user_db(&db, &user, move |c| {
            c.execute_batch(
                "INSERT INTO fetch_accounts (id, name, host, username, password_enc, local_login, enabled, created_at, updated_at)
                     VALUES (1, 'Provider', 'imap.provider.example', ' Anna@Provider.example', x'00', 'anna@own.example', 1, 1, 1),
                            (2, 'Elsewhere', 'imap.elsewhere.example', 'anna@elsewhere.example', x'00', 'anna@own.example', 1, 1, 1);",
            )
            .map_err(|e| e.to_string())
        })
        .await
        .unwrap();
        let config: AppConfig = figment::Figment::new()
            .merge(("data_dir", dir.clone()))
            .merge(("imap_host", "127.0.0.1"))
            .merge(("mail_proxy_login", "Anna@own.example"))
            .merge(("mail_proxy_user", "anna@provider.example"))
            .extract()
            .unwrap();
        let remote = fake::FakeRemote::new();
        let mut svc = fake::service(Arc::clone(&db), remote.clone(), None);
        svc.lmtp_skip = Some("anna@own.example".into());
        svc.proxy_user = Some("anna@provider.example".into());
        assert!(svc.is_own_mailbox("Anna@own.example", "anna@PROVIDER.example "));
        assert!(!svc.is_own_mailbox("bob@own.example", "anna@provider.example"), "another login's account");
        assert!(!svc.is_own_mailbox(login, "anna@elsewhere.example"));
        svc.switch_off_own_mailbox(&config).await;
        let enabled = db::pool::with_user_db(&db, &user, |c| {
            let mut st = c.prepare("SELECT id, enabled FROM fetch_accounts ORDER BY id").map_err(|e| e.to_string())?;
            let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?))).map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
        })
        .await
        .unwrap();
        assert_eq!(enabled, vec![(1, false), (2, true)]);

        // Asked for directly, not through the switch: refused before anything
        // connects (a cleanup would move the mailbox's own older mail away).
        let svc = Arc::new(svc);
        assert_eq!(svc.fetch_now(&user, 1).await.unwrap_err().code, codes::OWN_MAILBOX);
        for execute in [false, true] {
            assert_eq!(svc.cleanup_now(&user, 1, Some(7), execute).await.unwrap_err().code, codes::OWN_MAILBOX);
        }
        assert_eq!(svc.import_start(&user, 1).await.unwrap_err().code, codes::OWN_MAILBOX);
        // Nor spam reporting: nothing of the mailbox's own mail is moved.
        let change = db::fetch_accounts::SpamChange { ledger_id: 1, account_id: 1, remote_folder: "INBOX".into(), message_id: "<m@x>".into(), to_spam: true };
        assert_eq!(svc.report_account(&user, 1, std::slice::from_ref(&change)).await.unwrap_err().code, codes::OWN_MAILBOX);
        assert!(remote.state.lock().unwrap().hosts.is_empty(), "nothing connected to the other server");
        assert_eq!(svc.load_fetchable(&user, 2).await.map(|a| a.id), Ok(2), "another account of the login");
        let job = db::pool::with_user_db(&db, &user, |c| db::fetch_import::get_job(c, 1)).await.unwrap();
        assert!(job.is_none(), "no import job");
    }

    #[test]
    fn lmtp_recipients() {
        let t = LmtpTarget { host: "mail".into(), port: 24, recipient: "{login}".into() };
        assert_eq!(t.recipient_for("hek@example.com"), "hek@example.com");
        let t = LmtpTarget { recipient: "{local}@example.com".into(), ..t };
        assert_eq!(t.recipient_for("hek"), "hek@example.com");
    }
}
