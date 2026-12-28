//! The application's shared services (`AppServices`): built once at start
//! (`main.rs`), layered onto the router, and taken by route handlers, the
//! feature modules they call, MCP, WebDAV, CalDAV and background work.

use std::sync::Arc;

use axum::Extension;

use crate::auth::session::SessionStore;
use crate::config::AppConfig;
use crate::imap::client::ImapClient;
use crate::link_proxy::LinkProxySecret;
use crate::mail_transport::MailTransport;
use crate::mfa::crypto::MfaCrypto;
use crate::mfa::passkey::PasskeyService;
use crate::realtime::events::EventBus;
use crate::realtime::idle::IdleManager;
use crate::smtp::client::SmtpClient;

/// All application-level services passed into the router at startup.
///
/// Add new services here rather than adding more parameters to `create_router`.
/// Tests build an `AppServices` with `test_services(...)` and override only
/// the fields they care about using struct update syntax.
#[derive(Clone)]
pub struct AppServices {
    pub config: Arc<AppConfig>,
    pub transport: Arc<MailTransport>,
    pub store: Arc<SessionStore>,
    pub imap_client: Arc<dyn ImapClient>,
    pub smtp_client: Arc<dyn SmtpClient>,
    pub http_client: Arc<reqwest::Client>,
    pub search_engine: Arc<crate::search::engine::SearchEngine>,
    pub event_bus: Arc<EventBus>,
    pub idle_manager: Arc<IdleManager>,
    pub sync_worker_manager: Arc<crate::realtime::worker::SyncWorkerManager>,
    pub outbox_worker_manager: Arc<crate::realtime::outbox_worker::OutboxWorkerManager>,
    pub mfa_crypto: Arc<MfaCrypto>,
    pub passkey_service: Arc<PasskeyService>,
    pub link_proxy_secret: Option<Arc<LinkProxySecret>>,
    pub draft_locks: Arc<crate::drafts::DraftLocks>,
    pub db_pool_manager: Arc<crate::db::pool::DbPoolManager>,
    /// DATA_DIR/server.sqlite: users and the administrators' log.
    pub server_db: Arc<crate::db::server::ServerDb>,
    /// Other accounts; `None` when FETCH_ACCOUNTS_ENABLED is off.
    pub fetch: Option<Arc<crate::fetch::FetchService>>,
    /// Administrators' re-authentications and rate limits.
    pub admin: Arc<crate::routes::admin::AdminState>,
    /// Office attachment previews; `None` without OFFICE_CONVERTER_URL.
    pub office_preview: Option<Arc<crate::office_preview::OfficePreview>>,
    /// AI agents (MCP): where the mail login comes from, per-token limits.
    pub mcp: Arc<crate::mcp::McpState>,
}

impl AppServices {
    /// What the crates' feature functions take (rave-app): the handles whose
    /// types live in crates, the outbox worker's bell and the mail logins.
    /// Cheap (`Arc`s).
    pub fn base(&self) -> rave_app::Services {
        rave_app::Services {
            config: self.config.clone(),
            transport: self.transport.clone(),
            imap_client: self.imap_client.clone(),
            smtp_client: self.smtp_client.clone(),
            http_client: self.http_client.clone(),
            search_engine: self.search_engine.clone(),
            event_bus: self.event_bus.clone(),
            db_pool_manager: self.db_pool_manager.clone(),
            server_db: self.server_db.clone(),
            fetch: self.fetch.clone(),
            office_preview: self.office_preview.clone(),
            link_proxy_secret: self.link_proxy_secret.clone(),
            outbox: self.outbox_worker_manager.clone(),
            logins: self.logins(),
        }
    }

    /// The users' mail logins of these services (rave-app's `MailLogins`):
    /// their session store and MCP state.
    pub fn logins(&self) -> Arc<dyn rave_app::MailLogins> {
        Arc::new(ServerLogins { store: self.store.clone(), mcp: self.mcp.clone() })
    }

    /// From a request's extensions, as `create_router` layers them (the
    /// server's MCP tools, which rave-mcp runs with the request's
    /// extensions); `None` when one is missing.
    pub fn from_extensions(ext: &axum::http::Extensions) -> Option<Self> {
        fn get<T: Clone + Send + Sync + 'static>(ext: &axum::http::Extensions) -> Option<T> {
            ext.get::<T>().cloned()
        }
        let base = rave_app::Services::from_extensions(ext)?;
        Some(AppServices {
            config: base.config,
            transport: base.transport,
            store: get(ext)?,
            imap_client: base.imap_client,
            smtp_client: base.smtp_client,
            http_client: base.http_client,
            search_engine: base.search_engine,
            event_bus: base.event_bus,
            idle_manager: get(ext)?,
            sync_worker_manager: get(ext)?,
            outbox_worker_manager: get(ext)?,
            mfa_crypto: get(ext)?,
            passkey_service: get(ext)?,
            link_proxy_secret: base.link_proxy_secret,
            draft_locks: get(ext)?,
            db_pool_manager: base.db_pool_manager,
            server_db: base.server_db,
            fetch: base.fetch,
            admin: get(ext)?,
            office_preview: base.office_preview,
            mcp: get(ext)?,
        })
    }
}

/// Lets handlers take a single `AppServices` param instead of one `Extension<Arc<X>>`
/// per service they need. All fields below are layered unconditionally on the
/// outer router in `create_router` except `link_proxy_secret`, which is optional.
impl<S> axum::extract::FromRequestParts<S> for AppServices
where
    S: Send + Sync,
{
    type Rejection = axum::response::Response;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        use axum::response::IntoResponse;

        macro_rules! ext {
            ($ty:ty) => {
                Extension::<$ty>::from_request_parts(parts, state)
                    .await
                    .map(|Extension(v)| v)
                    .map_err(IntoResponse::into_response)?
            };
        }

        Ok(AppServices {
            config: ext!(Arc<AppConfig>),
            transport: ext!(Arc<MailTransport>),
            store: ext!(Arc<SessionStore>),
            imap_client: ext!(Arc<dyn ImapClient>),
            smtp_client: ext!(Arc<dyn SmtpClient>),
            http_client: ext!(Arc<reqwest::Client>),
            search_engine: ext!(Arc<crate::search::engine::SearchEngine>),
            event_bus: ext!(Arc<EventBus>),
            idle_manager: ext!(Arc<IdleManager>),
            sync_worker_manager: ext!(Arc<crate::realtime::worker::SyncWorkerManager>),
            outbox_worker_manager: ext!(Arc<crate::realtime::outbox_worker::OutboxWorkerManager>),
            mfa_crypto: ext!(Arc<MfaCrypto>),
            passkey_service: ext!(Arc<PasskeyService>),
            link_proxy_secret: Extension::<Arc<LinkProxySecret>>::from_request_parts(parts, state)
                .await
                .ok()
                .map(|Extension(v)| v),
            draft_locks: ext!(Arc<crate::drafts::DraftLocks>),
            db_pool_manager: ext!(Arc<crate::db::pool::DbPoolManager>),
            server_db: ext!(Arc<crate::db::server::ServerDb>),
            fetch: ext!(Option<Arc<crate::fetch::FetchService>>),
            admin: ext!(Arc<crate::routes::admin::AdminState>),
            office_preview: ext!(Option<Arc<crate::office_preview::OfficePreview>>),
            mcp: ext!(Arc<crate::mcp::McpState>),
        })
    }
}

/// The users' mail logins as one `AppServices` holds them (rave-app's
/// `MailLogins`): its session store, its MCP state (the kept login an app
/// password acts with) and the background watch's kept logins.
struct ServerLogins {
    store: Arc<SessionStore>,
    mcp: Arc<crate::mcp::McpState>,
}

impl rave_app::MailLogins for ServerLogins {
    fn signed_in(&self, user_hash: &str) -> Vec<crate::auth::session::SessionState> {
        self.store.user_sessions(user_hash).into_iter().filter_map(|s| self.store.get_session_for_account(&s.account_id)).collect()
    }

    fn kept_login(&self, user_hash: &str) -> Option<crate::imap::client::ImapCredentials> {
        crate::realtime::background::global().and_then(|w| w.creds(user_hash))
    }

    fn login_used<'a>(&'a self, user_hash: &'a str) -> futures::future::BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(watch) = crate::realtime::background::global() {
                watch.touch(user_hash).await;
            }
        })
    }

    fn agent_session(&self, token: &crate::auth::app_tokens::VerifiedToken, config: &AppConfig) -> Option<crate::auth::session::SessionState> {
        self.mcp.kept_session(token, config)
    }

    fn login_less_session(&self, token: &crate::auth::app_tokens::VerifiedToken, config: &AppConfig) -> crate::auth::session::SessionState {
        self.mcp.login_less_session(token, config)
    }
}
