//! Shared mailboxes for AI agents (phase 2 of board #122). Phase 1 kept
//! agents out of shared mailboxes entirely; now a token may reach one when
//! every gate holds:
//!
//! - its user ticked the mailbox on the token (Settings → Apps & access; off
//!   by default; an app's OAuth connection is a token row and is ticked the
//!   same way);
//! - an administrator allows agents on the mailbox (`agents_allowed`, off by
//!   default: the mailbox is shared, so one member does not open it to their
//!   agent alone);
//! - the user is an active member: the agent does there what the member's
//!   role allows and never more (a read-only member's agent only reads).
//!
//! Sending as the mailbox also needs the token's `mail.send` and the
//! member's send role, checked when the send is queued and again when the
//! Outbox sends it ([`may_send_now`]); the mailbox's activity log names the
//! agent next to the member.
//!
//! The reach is read from the server database at the start of every tool
//! call ([`load`]), so a change (a mailbox unticked, agents turned off, a
//! member removed) counts from the next call. The session carries it
//! ([`AgentAccess`]); `messages::access` and the MCP tools ask it.

use crate::auth::app_tokens::{self, VerifiedToken};
use crate::db;
use crate::db::DbError;
use crate::db::shared_mailboxes::{self as store, Reached};
use crate::error::{AppError, codes};

/// What an agent's session carries (`AccountSession::agent`): the token and
/// the shared mailboxes it reaches now.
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
        let owner = super::names::owner_segment(folder)?;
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

/// The token's reach now, for a tool call: none when the server database
/// cannot be read (the agent then sees only the user's own mail).
pub async fn load(server: &db::server::ServerDb, token: &VerifiedToken) -> AgentAccess {
    let (id, login) = (token.id.clone(), token.login.clone());
    let shared = match db::server::with_server_db(server, move |c| store::agent_reach(c, &id, &login)).await {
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

/// The refusal of a shared mailbox an agent does not reach or may not send as.
pub fn refused(message: &str) -> AppError {
    super::forbidden(codes::SHARED_MAILBOX_AGENTS, message)
}

/// When the Outbox sends what agent token `token_id` queued as shared
/// mailbox `mailbox_id` for `member`: every gate again, as it is now (the
/// token still there, not past its end, with `mail.send`; the mailbox still
/// ticked and allowing agents; `member` still a member who may send). The
/// member's own right to send is checked apart (`send_credentials`).
pub async fn may_send_now(server: &db::server::ServerDb, token_id: &str, member: &str, mailbox_id: i64) -> Result<(), AppError> {
    let (id, login) = (token_id.to_string(), member.trim().to_lowercase());
    let found = db::server::with_server_db(server, move |c| {
        let token = db::app_tokens::find(c, &id).map_err(|e| DbError::Unavailable(e.to_string()))?;
        let reach = store::agent_reach(c, &id, &login)?;
        Ok::<_, DbError>((token, reach))
    })
    .await
    .map_err(|e| AppError::InternalError(e.to_string()))?;
    let (token, reach) = found;
    let Some(token) = token else {
        return Err(refused("The AI agent's token that queued this message was revoked"));
    };
    let now = chrono::Utc::now().timestamp();
    if app_tokens::past_expiry(token.expires_at, now) || !app_tokens::has_scope(&token.scope, app_tokens::SCOPE_MAIL_SEND) {
        return Err(refused("The AI agent's token that queued this message may no longer send"));
    }
    match reach.iter().find(|r| r.mailbox_id == mailbox_id) {
        Some(r) if r.role.may_send() => Ok(()),
        Some(_) => Err(super::forbidden(codes::SHARED_MAILBOX_READ_ONLY, "You may read this shared mailbox but not send as it")),
        None => Err(refused("AI agents may no longer reach this shared mailbox with this token")),
    }
}

/// [`may_send_now`] with the server database the shared mailboxes started
/// with (the Outbox worker has none at hand); refused without it.
pub async fn may_send_now_global(token_id: &str, member: &str, mailbox_id: i64) -> Result<(), AppError> {
    let Some(ctx) = super::global() else {
        return Err(AppError::ServiceUnavailable("Shared mailboxes are not available".into()).with_code(codes::SHARED_MAILBOX_UNAVAILABLE));
    };
    may_send_now(&ctx.users.server_db, token_id, member, mailbox_id).await
}

/// The mailboxes a user may tick on a token: those they are an active
/// member of, with the role and whether agents are allowed there.
pub async fn offered(server: &db::server::ServerDb, login: &str) -> Result<Vec<(store::SharedMailbox, store::Role)>, String> {
    let l = login.trim().to_lowercase();
    db::server::with_server_db(server, move |c| store::memberships(c, &l)).await.map_err(|e: DbError| format!("shared mailboxes: {e}"))
}
