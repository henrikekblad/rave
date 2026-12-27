//! An AI agent's reach into shared mailboxes (board #122), read from the
//! server database at the start of every tool call, so a change counts from
//! the next call. The gates themselves, the refusals and the Outbox's check
//! are the server's (`shared_mailbox::agents`).

use rave_db::DbError;
use rave_db::shared_mailboxes as store;

use crate::app_tokens::{self, VerifiedToken};
use crate::session::AgentAccess;

/// The token's reach now, for a tool call: none when the server database
/// cannot be read (the agent then sees only the user's own mail).
pub async fn load(server: &rave_db::server::ServerDb, token: &VerifiedToken) -> AgentAccess {
    let (id, login) = (token.id.clone(), token.login.clone());
    let shared = match rave_db::server::with_server_db(server, move |c| store::agent_reach(c, &id, &login)).await {
        Ok(rows) => rows,
        Err(e) => {
            let e: DbError = e;
            tracing::warn!(error = %e, "Shared mailboxes: an agent's reach could not be read; none for this call");
            Vec::new()
        }
    };
    AgentAccess {
        token_id: token.id.clone(),
        token_name: token.name.clone(),
        may_send: app_tokens::has_scope(&token.scope, app_tokens::SCOPE_MAIL_SEND),
        shared,
    }
}
