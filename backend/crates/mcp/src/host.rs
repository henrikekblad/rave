//! What MCP needs of the server (#241): installed by the server's
//! `hosts::install_all`, with the server's tool set
//! ([`crate::tools::install_server_tools`]). Until it is installed, a
//! `NoServer` stands in: it keeps nothing alive and refuses what decides
//! access.

use std::sync::{Arc, OnceLock};

use axum::http::Extensions;
use futures::future::BoxFuture;
use rave_core::session::SessionState;
use rave_db::pool::DbPoolManager;

/// The server's side of MCP.
pub trait McpHost: Send + Sync {
    /// A tool that needed the mail login succeeded: the background watch
    /// keeps the login (it counts as a client).
    fn login_used<'a>(&'a self, user_hash: &'a str) -> BoxFuture<'a, ()>;

    /// Whether the user signed in again recently enough to allow an app
    /// that sends in their name or changes their files (the OAuth consent).
    /// `ext`: the request's extensions.
    fn reauthenticated(&self, ext: &Extensions, session: &SessionState) -> bool;

    /// An app connected with OAuth: the activity log and the user's devices
    /// are told (`auth::new_access`). `id`: the connection's token id.
    fn connection_made<'a>(&'a self, pool: &'a DbPoolManager, user_hash: &'a str, id: &'a str, name: &'a str, scope: &'a str) -> BoxFuture<'a, ()>;
}

static HOST: OnceLock<Arc<dyn McpHost>> = OnceLock::new();

/// Install the server's host. A second call is ignored.
pub fn install(host: Arc<dyn McpHost>) {
    let _ = HOST.set(host);
}

/// Whether the server installed its host and its tools.
pub fn installed() -> bool {
    HOST.get().is_some() && crate::tools::server_tools_installed()
}

/// The installed host, or one that keeps nothing and refuses.
pub(crate) fn get() -> &'static dyn McpHost {
    match HOST.get() {
        Some(h) => h.as_ref(),
        None => &NoServer,
    }
}

/// Without a server: no login is kept alive, no re-authentication counts,
/// nobody is told.
struct NoServer;

impl McpHost for NoServer {
    fn login_used<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn reauthenticated(&self, _: &Extensions, _: &SessionState) -> bool {
        false
    }

    fn connection_made<'a>(&'a self, _: &'a DbPoolManager, _: &'a str, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}
