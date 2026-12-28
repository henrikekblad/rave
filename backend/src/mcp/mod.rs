//! The MCP server for AI agents (docs/mcp.md). The protocol, the tokens'
//! checks, the limits, the audit log, OAuth, the tool registry and the tools
//! of the domains in crates (tasks and boards, chat, keyboard shortcuts) are
//! rave-mcp (crates/mcp, #241), re-exported here at their old paths. The
//! server keeps:
//!
//! - its tool set ([`tools`]: mail, and for now calendar, contacts, Files,
//!   notes and settings), registered into rave-mcp's registry, so they run
//!   through the same scope, limits and audit;
//! - [`ToolCtx`], what its tools run as: the request's `AppServices`;
//! - [`ServerMcp`], rave-mcp's host (the background watch's logins, the
//!   administrators' re-authentication, new-access notices), installed by
//!   `hosts::install_all` with the tool set;
//! - [`kept_logins`], the `McpState` with the background watch's logins;
//! - [`reply_identity`], which the push actions use too.

use std::sync::Arc;

use futures::future::BoxFuture;

use crate::app::AppServices;
use crate::auth::app_tokens::VerifiedToken;
use crate::auth::session::SessionState;

/// MCP (rave-mcp), at its old paths.
pub use rave_mcp::{McpState, NO_LOGIN, ToolError, ToolOutput, ToolReply, oauth, public_routes, routes, suspend_user};
#[cfg(test)]
pub use rave_mcp::{McpLimits, PROTOCOL_VERSION};
/// The free time between events (rave-calendar), at its old path.
pub use rave_calendar::free_time;
pub mod reply_identity;
pub mod tools;

/// What the server's tools run as: the token's user with the kept login
/// (rave-mcp's `ToolCtx`), and the request's `AppServices`.
pub struct ToolCtx {
    pub services: AppServices,
    pub session: SessionState,
    pub token: VerifiedToken,
}

impl tools::ToolSession for ToolCtx {
    fn pool(&self) -> &Arc<crate::db::pool::DbPoolManager> {
        &self.services.db_pool_manager
    }

    fn session(&self) -> &SessionState {
        &self.session
    }
}

/// The agents' state with the logins the background watch keeps (`main`,
/// and the tests' services).
pub fn kept_logins() -> Arc<McpState> {
    Arc::new(McpState::new(Arc::new(|user_hash: &str| crate::realtime::background::global().and_then(|w| w.creds(user_hash)))))
}

/// rave-mcp's host: what MCP needs of the server.
pub struct ServerMcp;

impl rave_mcp::host::McpHost for ServerMcp {
    /// The agent counts as a client while it uses the mail login: the kept
    /// login is not dropped as unused.
    fn login_used<'a>(&'a self, user_hash: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(watch) = crate::realtime::background::global() {
                watch.touch(user_hash).await;
            }
        })
    }

    fn reauthenticated(&self, ext: &axum::http::Extensions, session: &SessionState) -> bool {
        ext.get::<Arc<crate::routes::admin::AdminState>>().is_some_and(|admin| admin.session_recently_authenticated(session))
    }

    fn connection_made<'a>(
        &'a self,
        pool: &'a crate::db::pool::DbPoolManager,
        user_hash: &'a str,
        id: &'a str,
        name: &'a str,
        scope: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            crate::auth::new_access::announce(pool, user_hash, &crate::auth::new_access::Made { id, name, kind: "connection", scope }).await;
        })
    }
}

/// Install rave-mcp's host and the server's tools (`hosts::install_all`).
pub fn install_host() {
    rave_mcp::host::install(Arc::new(ServerMcp));
    rave_mcp::tools::install_server_tools(tools::SERVER_TOOLS);
}

/// Every tool, rave-mcp's and the server's (installed or not).
#[cfg(test)]
fn every_tool() -> impl Iterator<Item = &'static tools::ToolDef> {
    rave_mcp::tools::TOOLS.iter().chain(tools::SERVER_TOOLS)
}

#[cfg(test)]
pub fn tool_count() -> usize {
    every_tool().count()
}

/// The largest file `get_attachment` returns (not a picture).
#[cfg(test)]
pub fn max_attachment_file_bytes() -> usize {
    tools::max_attachment_file_bytes()
}

#[cfg(test)]
pub fn tool_scope(name: &str) -> Option<&'static str> {
    every_tool().find(|t| t.name == name).map(|t| t.scope)
}

/// Whether a tool needs the user's kept mail login (the MCP tool table).
#[cfg(test)]
pub fn tool_needs_login(name: &str) -> Option<bool> {
    every_tool().find(|t| t.name == name).map(|t| t.needs_login)
}

#[cfg(test)]
pub fn send_delay_secs() -> i64 {
    tools::SEND_DELAY_SECS
}
