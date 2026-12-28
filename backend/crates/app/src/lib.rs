//! The application's shared services as the crates take them (#241): the
//! part of the server's `AppServices` whose types live in crates. The server
//! keeps `AppServices` (with its own fields: the session store, the IDLE,
//! sync and outbox workers, MFA, the drafts' locks, the administrators'
//! state, MCP), and `AppServices::base()` gives the server's code these
//! for the crates' feature functions that take [`Services`]. What a crate
//! needs of the server's own fields comes through a trait here: the outbox
//! worker's bell ([`OutboxBell`]) and the users' mail logins
//! ([`MailLogins`]).
//!
//! Route handlers in crates take [`Services`] as the server's take
//! `AppServices`: the same `Extension`s, layered in `routes::create_router`.

use std::sync::Arc;

use axum::Extension;
use axum::http::Extensions;
use futures::future::BoxFuture;
use rave_core::app_tokens::VerifiedToken;
use rave_core::config::AppConfig;
use rave_core::events::EventBus;
use rave_core::link_proxy::LinkProxySecret;
use rave_core::session::SessionState;
use rave_db::pool::DbPoolManager;
use rave_db::server::ServerDb;
use rave_fetch::FetchService;
use rave_mail::imap::client::{ImapClient, ImapCredentials};
use rave_mail::mail_transport::MailTransport;
use rave_mail::smtp::client::SmtpClient;
use rave_search::engine::SearchEngine;
use rave_search::office_preview::OfficePreview;

/// Wakes the user's outbox worker: mail was queued in the outbox (the
/// server's outbox worker, which sends it). The server's
/// `OutboxWorkerManager`; each `AppServices` has its own.
pub trait OutboxBell: Send + Sync {
    /// The user's worker (started with the session's login if none runs)
    /// looks at the outbox now.
    fn ring(&self, session: &SessionState);
}

/// The users' mail logins as the server holds them (its session store, the
/// login its background work keeps, the agents' state), for mail a feature
/// sends for a user who is not the one asking: a booking's owner, the
/// meeting a CalDAV client wrote. Each `AppServices` has its own (the
/// tests' stores and kept logins).
pub trait MailLogins: Send + Sync {
    /// The user's sessions signed in now (any client, agents' included).
    fn signed_in(&self, user_hash: &str) -> Vec<SessionState>;
    /// The login the server keeps for the user's background work.
    fn kept_login(&self, user_hash: &str) -> Option<ImapCredentials>;
    /// The kept login was used: it is not dropped as unused.
    fn login_used<'a>(&'a self, user_hash: &'a str) -> BoxFuture<'a, ()>;
    /// The session an app password acts as when it must send mail: the
    /// user's kept login, as agents use it; `None` when there is none for
    /// the configured server.
    fn agent_session(&self, token: &VerifiedToken, config: &AppConfig) -> Option<SessionState>;
    /// The session an app password plans mail with when there is no kept
    /// login: the user and their login, no password (it never sends).
    fn login_less_session(&self, token: &VerifiedToken, config: &AppConfig) -> SessionState;
}

/// The services every crate may use. Cheap to clone (all `Arc`s).
#[derive(Clone)]
pub struct Services {
    pub config: Arc<AppConfig>,
    pub transport: Arc<MailTransport>,
    pub imap_client: Arc<dyn ImapClient>,
    pub smtp_client: Arc<dyn SmtpClient>,
    pub http_client: Arc<reqwest::Client>,
    pub search_engine: Arc<SearchEngine>,
    pub event_bus: Arc<EventBus>,
    pub db_pool_manager: Arc<DbPoolManager>,
    /// DATA_DIR/server.sqlite: users and the administrators' log.
    pub server_db: Arc<ServerDb>,
    /// Other accounts; `None` when FETCH_ACCOUNTS_ENABLED is off.
    pub fetch: Option<Arc<FetchService>>,
    /// Office attachment previews; `None` without OFFICE_CONVERTER_URL.
    pub office_preview: Option<Arc<OfficePreview>>,
    pub link_proxy_secret: Option<Arc<LinkProxySecret>>,
    /// The outbox worker's bell, for mail a crate queues (invitations).
    pub outbox: Arc<dyn OutboxBell>,
    /// The users' mail logins, for mail sent for someone else (bookings,
    /// CalDAV clients' meetings).
    pub logins: Arc<dyn MailLogins>,
}

impl Services {
    /// From a request's extensions, as the server layers them; `None` when
    /// one is missing (`link_proxy_secret` is optional).
    pub fn from_extensions(ext: &Extensions) -> Option<Self> {
        Some(Services {
            config: ext.get::<Arc<AppConfig>>()?.clone(),
            transport: ext.get::<Arc<MailTransport>>()?.clone(),
            imap_client: ext.get::<Arc<dyn ImapClient>>()?.clone(),
            smtp_client: ext.get::<Arc<dyn SmtpClient>>()?.clone(),
            http_client: ext.get::<Arc<reqwest::Client>>()?.clone(),
            search_engine: ext.get::<Arc<SearchEngine>>()?.clone(),
            event_bus: ext.get::<Arc<EventBus>>()?.clone(),
            db_pool_manager: ext.get::<Arc<DbPoolManager>>()?.clone(),
            server_db: ext.get::<Arc<ServerDb>>()?.clone(),
            fetch: ext.get::<Option<Arc<FetchService>>>()?.clone(),
            office_preview: ext.get::<Option<Arc<OfficePreview>>>()?.clone(),
            link_proxy_secret: ext.get::<Arc<LinkProxySecret>>().cloned(),
            outbox: ext.get::<Arc<dyn OutboxBell>>()?.clone(),
            logins: ext.get::<Arc<dyn MailLogins>>()?.clone(),
        })
    }
}

/// As the server's `AppServices`: one `Extension` per field, refused as
/// a missing `Extension` is.
impl<S> axum::extract::FromRequestParts<S> for Services
where
    S: Send + Sync,
{
    type Rejection = axum::response::Response;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, state: &S) -> Result<Self, Self::Rejection> {
        use axum::response::IntoResponse;

        macro_rules! ext {
            ($ty:ty) => {
                Extension::<$ty>::from_request_parts(parts, state).await.map(|Extension(v)| v).map_err(IntoResponse::into_response)?
            };
        }

        Ok(Services {
            config: ext!(Arc<AppConfig>),
            transport: ext!(Arc<MailTransport>),
            imap_client: ext!(Arc<dyn ImapClient>),
            smtp_client: ext!(Arc<dyn SmtpClient>),
            http_client: ext!(Arc<reqwest::Client>),
            search_engine: ext!(Arc<SearchEngine>),
            event_bus: ext!(Arc<EventBus>),
            link_proxy_secret: Extension::<Arc<LinkProxySecret>>::from_request_parts(parts, state).await.ok().map(|Extension(v)| v),
            db_pool_manager: ext!(Arc<DbPoolManager>),
            server_db: ext!(Arc<ServerDb>),
            fetch: ext!(Option<Arc<FetchService>>),
            office_preview: ext!(Option<Arc<OfficePreview>>),
            outbox: ext!(Arc<dyn OutboxBell>),
            logins: ext!(Arc<dyn MailLogins>),
        })
    }
}
