//! Settings → Apps & access (session auth + CSRF): everything that gets into
//! the user's Rave without their password, in one list.
//!
//! - `GET /api/tokens`: the signed-in user's tokens of every kind (never a
//!   secret), each with `kind` (`agent`, `connection`, `caldav`, `webdav`,
//!   `badge`), `expires_at` (its own end date, or null) and `expired` (past
//!   that date, or an agent token or app password unused too long).
//! - `POST /api/tokens` `{name, scope?, expires_at?}`: make a badge token
//!   (`scope` absent or `unread:read`), an app password (`files:webdav` with
//!   `FILES_ENABLED`, `calendar:dav` with `CALDAV_SERVER_ENABLED`,
//!   `contacts:dav` with `CARDDAV_SERVER_ENABLED`, or several space-separated
//!   on one token; never in the demo; see `crate::webdav`,
//!   `crate::caldav_server` and `crate::carddav_server`), or
//!   `{name, scopes: [...], expires_at?}` an MCP token for AI agents
//!   (`crate::mcp`; scopes from `app_tokens::MCP_SCOPES`, refused when
//!   `MCP_ENABLED` is off). `expires_at` (Unix seconds) is when it stops
//!   working; absent or null: never. The token is in this response only
//!   (`Cache-Control: no-store`). An app password, or an MCP token with
//!   `files.write`, needs a recent re-authentication (`POST /api/mfa/reauth`):
//!   both can change or delete the user's files or calendars. Every new
//!   token is announced with a Web Push and an Activity log entry
//!   (`auth::new_access`).
//! - `PATCH /api/tokens/{id}` `{scopes?, name?, expires_at?}`: change an MCP
//!   token's scopes (never another kind's), any token's name or end date
//!   (`null`: never). More scopes, a later end date or none need a recent
//!   re-authentication (`POST /api/mfa/reauth`, as for sign-in changes);
//!   fewer, or an earlier date, do not. Agents' scope and end date changes
//!   go into the agents' audit log.
//! - `DELETE /api/tokens/{id}`: revoke one; an open badge stream with it ends.
//! - Shared mailboxes for agents (`shared_mailbox::agents`): `GET
//!   /api/tokens/shared-mailboxes` lists those the user is a member of (role,
//!   `agents_allowed`); `shared_mailboxes: [ids]` on create and PATCH sets
//!   which an agent token or connection reaches (none by default; only
//!   where an administrator allows agents; adding one needs a recent
//!   re-authentication and goes into the agents' audit log). The list
//!   gives each agent token its `shared_mailboxes`.
//!
//! Tokens are also revoked when an administrator disables the user, resets
//! their password or deletes their data (`users::shutdown`). A badge token
//! survives the user's own password change: it reads only the unread count,
//! is listed and revoked on the same page, and a password change would
//! otherwise silently break the badge script on every desktop. MCP tokens
//! read mail and WebDAV app passwords read and change files, so a password
//! change revokes those (`routes::auth`).

use std::sync::Arc;

use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

use crate::auth::app_tokens::{self, AppTokenState};
use crate::auth::session::SessionState;
use crate::db::app_tokens as store;
use crate::db::server::{ServerDb, with_server_db};
use crate::error::{AppError, codes};
use crate::routes::admin::AdminState;
use crate::routes::auth::json_error;

const MAX_NAME_CHARS: usize = 64;

fn db_error(e: String) -> AppError {
    AppError::InternalError(format!("Database error: {e}"))
}

pub async fn list_tokens(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<ServerDb>>,
) -> Result<Response, AppError> {
    let user_hash = session.user_hash.clone();
    let (tokens, ticked) = with_server_db(&server_db, move |c| {
        let tokens = store::list(c, &user_hash)?;
        let ticked = crate::db::shared_mailboxes::tokens_mailboxes(c, &user_hash).map_err(|e| e.to_string())?;
        Ok((tokens, ticked))
    })
    .await
    .map_err(db_error)?;
    // Each agent token (and connection) with the shared mailboxes ticked on it.
    let tokens: Vec<serde_json::Value> = tokens
        .into_iter()
        .map(|t| {
            let ids: Vec<i64> = ticked.iter().filter(|(id, _)| *id == t.id).map(|(_, m)| *m).collect();
            let mut v = serde_json::to_value(&t).unwrap_or_default();
            if app_tokens::is_mcp(&t.scope) {
                v["shared_mailboxes"] = serde_json::json!(ids);
            }
            v
        })
        .collect();
    Ok(Json(serde_json::json!({ "tokens": tokens })).into_response())
}

/// `GET /api/tokens/shared-mailboxes`: the shared mailboxes the user may
/// tick on an agent token: those they are a member of, with their role and
/// whether an administrator allows agents there (only those can be ticked).
pub async fn shared_mailboxes(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<ServerDb>>,
) -> Result<Response, AppError> {
    let rows = crate::shared_mailbox::agents::offered(&server_db, &session.email).await.map_err(db_error)?;
    let mailboxes: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|(m, role)| serde_json::json!({ "id": m.id, "name": m.name, "address": m.login, "role": role, "agents_allowed": m.agents_allowed }))
        .collect();
    Ok(Json(serde_json::json!({ "mailboxes": mailboxes })).into_response())
}

/// The shared mailboxes asked for on an agent token, checked: each one the
/// user is a member of and where an administrator allows agents (refused
/// 400 `SHARED_MAILBOX_AGENTS` otherwise); sorted, without duplicates.
async fn shared_choice(server_db: &ServerDb, login: &str, asked: &[i64]) -> Result<Vec<i64>, AppError> {
    let mut ids: Vec<i64> = asked.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(ids);
    }
    let offered = crate::shared_mailbox::agents::offered(server_db, login).await.map_err(db_error)?;
    for id in &ids {
        if !offered.iter().any(|(m, _)| m.id == *id && m.agents_allowed) {
            return Err(AppError::BadRequest(
                "A shared mailbox can be given to an agent only by its members, and only where an administrator allows agents".into(),
            )
            .with_code(codes::SHARED_MAILBOX_AGENTS));
        }
    }
    Ok(ids)
}

/// The refusal of a Files scope on a server without Files.
const FILES_OFF: &str = "Files are not enabled on this server";
const NOTES_OFF: &str = "Notes are not enabled on this server";
const CALDAV_OFF: &str = "Calendars on your phone (CalDAV) are not enabled on this server";
const CARDDAV_OFF: &str = "Contacts on your phone (CardDAV) are not enabled on this server";

#[derive(Deserialize)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default)]
    pub scope: Option<String>,
    /// MCP scopes: makes an MCP token instead of a badge token.
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    /// When it stops working (Unix seconds); absent or null: never.
    #[serde(default)]
    pub expires_at: Option<i64>,
    /// Shared mailboxes an MCP token may reach (`shared_mailbox::agents`);
    /// absent or empty: none.
    #[serde(default)]
    pub shared_mailboxes: Option<Vec<i64>>,
}

/// A name for a token: trimmed, not empty, not too long, no control characters.
fn token_name(name: &str) -> Result<String, AppError> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::BadRequest("Enter a name".into()).with_code(codes::NAME_REQUIRED));
    }
    if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(AppError::BadRequest("The name is too long".into()).with_code(codes::NAME_TOO_LONG));
    }
    Ok(name)
}

/// An end date for a token: in the future, and not absurdly far ahead.
fn check_expiry(expires_at: Option<i64>, now: i64) -> Result<(), AppError> {
    match expires_at.and_then(|at| app_tokens::expiry_problem(at, now)) {
        Some(problem) => Err(AppError::BadRequest(problem.into()).with_code(codes::TOKEN_EXPIRY)),
        None => Ok(()),
    }
}

/// Whether a new token with `scope` needs the user to have signed in again
/// lately: it can change or delete their files or calendars (an app
/// password), or an agent may send in their name or change their files, as
/// an app's OAuth consent asks (`app_tokens::RECENT_SIGN_IN_SCOPES`).
fn create_needs_reauth(scope: &str) -> bool {
    app_tokens::is_app_password(scope) || app_tokens::needs_recent_sign_in(scope.split_whitespace())
}

pub async fn create_token(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<ServerDb>>,
    Extension(config): Extension<Arc<crate::config::AppConfig>>,
    Extension(admin): Extension<Arc<AdminState>>,
    Extension(pool): Extension<Arc<crate::db::pool::DbPoolManager>>,
    Json(req): Json<CreateTokenRequest>,
) -> Result<Response, AppError> {
    let name = token_name(&req.name)?;
    let now = chrono::Utc::now().timestamp();
    check_expiry(req.expires_at, now)?;
    if req.shared_mailboxes.as_ref().is_some_and(|l| !l.is_empty()) && req.scopes.is_none() {
        return Err(AppError::BadRequest("Only an agent token can reach shared mailboxes".into()));
    }
    let shared = shared_choice(&server_db, &session.email, req.shared_mailboxes.as_deref().unwrap_or_default()).await?;
    let scope = match req.scopes {
        Some(scopes) => {
            if !config.mcp_enabled {
                return Err(AppError::NotFound("AI agents (MCP) are turned off on this server".into()).with_code(codes::MCP_DISABLED));
            }
            if req.scope.is_some() {
                return Err(AppError::BadRequest("Give either scope or scopes".into()));
            }
            let list = app_tokens::mcp_scope_list(&scopes).map_err(AppError::BadRequest)?;
            if !config.files_enabled && list.split(' ').any(|s| s.starts_with("files.")) {
                return Err(AppError::BadRequest(FILES_OFF.into()));
            }
            if !config.notebook_on() && list.split(' ').any(|s| s.starts_with("notes.")) {
                return Err(AppError::BadRequest(NOTES_OFF.into()));
            }
            // Chat scopes only where the user is offered chat.
            #[cfg(feature = "matrix")]
            if list.split(' ').any(|s| s.starts_with("chat."))
                && !crate::routes::chat::chat_available(&session.user_hash).await
            {
                return Err(AppError::BadRequest("Chat is not set up on this server".into()));
            }
            list
        }
        None => {
            let scope = req.scope.unwrap_or_else(|| app_tokens::SCOPE_UNREAD.to_string());
            if scope.trim() == app_tokens::SCOPE_UNREAD {
                app_tokens::SCOPE_UNREAD.to_string()
            } else {
                // App passwords: files:webdav, calendar:dav, contacts:dav or
                // several on one token (one DAVx⁵ account syncing them all),
                // each only where its part of /dav/ answers.
                let list = app_tokens::dav_scope_list(&scope).map_err(|_| {
                    AppError::BadRequest(format!(
                        "Unknown scope; {}, {}, {} or {} is offered",
                        app_tokens::SCOPE_UNREAD,
                        app_tokens::SCOPE_FILES_WEBDAV,
                        app_tokens::SCOPE_CALENDAR_DAV,
                        app_tokens::SCOPE_CONTACTS_DAV
                    ))
                })?;
                if app_tokens::is_webdav(&list) && (!config.files_enabled || config.demo.mode) {
                    return Err(AppError::BadRequest(FILES_OFF.into()));
                }
                if app_tokens::is_caldav(&list) && !config.caldav_server_on() {
                    return Err(AppError::BadRequest(CALDAV_OFF.into()));
                }
                if app_tokens::is_carddav(&list) && !config.carddav_server_on() {
                    return Err(AppError::BadRequest(CARDDAV_OFF.into()));
                }
                list
            }
        }
    };
    // Other people's mail too: as a scope that sends, only after a recent sign-in.
    if (create_needs_reauth(&scope) || !shared.is_empty()) && !admin.session_recently_authenticated(&session) {
        return Ok(json_error(StatusCode::UNAUTHORIZED, codes::REAUTH_REQUIRED, "Enter your password again to continue"));
    }

    let minted = app_tokens::mint();
    let (id, user_hash, login, hash) =
        (minted.id.clone(), session.user_hash.clone(), session.email.clone(), minted.secret_sha256.clone());
    let (n, s, expires_at, ticked) = (name.clone(), scope.clone(), req.expires_at, shared.clone());
    let created = with_server_db(&server_db, move |c| {
        let row = store::NewToken {
            id: &id,
            user_hash: &user_hash,
            login: &login,
            name: &n,
            scope: &s,
            secret_sha256: &hash,
            created_at: now,
            expires_at,
        };
        let created = store::create(c, &row, app_tokens::MAX_PER_USER)?;
        if created && !ticked.is_empty() {
            crate::db::shared_mailboxes::set_token_mailboxes(c, &id, &ticked).map_err(|e| e.to_string())?;
        }
        Ok(created)
    })
    .await
    .map_err(db_error)?;
    if !created {
        return Err(AppError::BadRequest(format!(
            "At most {} app tokens; revoke one first",
            app_tokens::MAX_PER_USER
        ))
        .with_code(codes::TOKEN_LIMIT));
    }
    // The id is public; the token itself is never logged.
    tracing::info!(token = %minted.id, "App token created");
    let kind = app_tokens::kind(&scope, false);
    {
        let (user_hash, id, name, scope) = (session.user_hash.clone(), minted.id.clone(), name.clone(), scope.clone());
        tokio::spawn(async move {
            crate::auth::new_access::announce(&pool, &user_hash, &crate::auth::new_access::Made { id: &id, name: &name, kind, scope: &scope }).await;
        });
    }
    let body = serde_json::json!({
        "id": minted.id,
        "name": name,
        "scope": scope,
        "kind": kind,
        "created_at": now,
        "last_used_at": null,
        "expires_at": req.expires_at,
        "expired": false,
        "token": minted.token,
        "shared_mailboxes": if app_tokens::is_mcp(&scope) { serde_json::json!(shared) } else { serde_json::Value::Null },
        // The user name a WebDAV client signs in with (with the token as its password).
        "login": session.email,
    });
    let mut resp = (StatusCode::CREATED, Json(body)).into_response();
    resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

pub async fn revoke_token(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<ServerDb>>,
    Extension(state): Extension<Arc<AppTokenState>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let (user_hash, token_id) = (session.user_hash.clone(), id.clone());
    let revoked = with_server_db(&server_db, move |c| store::revoke(c, &user_hash, &token_id)).await.map_err(|e| db_error(e.to_string()))?;
    if !revoked {
        return Err(AppError::NotFound("No such token".into()));
    }
    state.announce_revoked(&id);
    tracing::info!(token = %id, "App token revoked");
    Ok(Json(serde_json::json!({ "revoked": true })).into_response())
}

#[derive(Deserialize)]
pub struct UpdateTokenRequest {
    /// New MCP scopes (agent tokens and connections only).
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub name: Option<String>,
    /// A new end date: absent leaves it, `null` means never.
    #[serde(default, deserialize_with = "double_option")]
    pub expires_at: Option<Option<i64>>,
    /// The shared mailboxes the agent token reaches (all of them; `[]`: none).
    #[serde(default)]
    pub shared_mailboxes: Option<Vec<i64>>,
}

/// Tells a field that is absent (`None`) from one that is `null` (`Some(None)`).
fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Option::<i64>::deserialize(d).map(Some)
}

pub async fn update_token(
    Extension(session): Extension<SessionState>,
    Extension(server_db): Extension<Arc<ServerDb>>,
    Extension(config): Extension<Arc<crate::config::AppConfig>>,
    Extension(admin): Extension<Arc<AdminState>>,
    Extension(pool): Extension<Arc<crate::db::pool::DbPoolManager>>,
    Path(id): Path<String>,
    Json(req): Json<UpdateTokenRequest>,
) -> Result<Response, AppError> {
    if req.scopes.is_none() && req.name.is_none() && req.expires_at.is_none() && req.shared_mailboxes.is_none() {
        return Err(AppError::BadRequest("Nothing to change".into()));
    }
    if (req.scopes.is_some() || req.shared_mailboxes.is_some()) && !config.mcp_enabled {
        return Err(AppError::NotFound("AI agents (MCP) are turned off on this server".into()).with_code(codes::MCP_DISABLED));
    }
    let name = req.name.as_deref().map(token_name).transpose()?;
    let now = chrono::Utc::now().timestamp();
    check_expiry(req.expires_at.flatten(), now)?;
    let token_id = id.clone();
    let stored = with_server_db(&server_db, move |c| store::find(c, &token_id)).await.map_err(|e| db_error(e.to_string()))?;
    let Some(stored) = stored.filter(|t| t.user_hash == session.user_hash) else {
        return Err(AppError::NotFound("No such token".into()));
    };
    let scope = match &req.scopes {
        Some(scopes) => {
            let scope = app_tokens::mcp_scope_list(scopes).map_err(AppError::BadRequest)?;
            // A badge token or app password never becomes an agent token.
            if !app_tokens::is_mcp(&stored.scope) {
                return Err(AppError::BadRequest("Only an agent token's permissions can be changed".into()));
            }
            check_new_scopes(&config, &session, &stored.scope, &scope).await?;
            Some(scope)
        }
        None => None,
    };
    // The shared mailboxes: an agent token's only; a mailbox added widens it.
    let (old_shared, new_shared) = {
        let token_id = id.clone();
        let old = with_server_db(&server_db, move |c| crate::db::shared_mailboxes::token_mailboxes(c, &token_id).map_err(|e| e.to_string()))
            .await
            .map_err(db_error)?;
        let new = match &req.shared_mailboxes {
            Some(asked) => {
                if !app_tokens::is_mcp(&stored.scope) {
                    return Err(AppError::BadRequest("Only an agent token can reach shared mailboxes".into()));
                }
                // Those already ticked stay allowed to untick or keep, even
                // if the mailbox no longer allows agents (it is not reached then).
                let added: Vec<i64> = asked.iter().copied().filter(|m| !old.contains(m)).collect();
                shared_choice(&server_db, &session.email, &added).await?;
                let mut all = asked.clone();
                all.sort_unstable();
                all.dedup();
                all
            }
            None => old.clone(),
        };
        (old, new)
    };
    let shared_widens = new_shared.iter().any(|m| !old_shared.contains(m));
    let new_scope = scope.as_deref().unwrap_or(&stored.scope);
    let new_expiry = req.expires_at.unwrap_or(stored.expires_at);
    let new_name = name.as_deref().unwrap_or(&stored.name);
    let unchanged = new_scope == stored.scope && new_expiry == stored.expires_at && new_name == stored.name && new_shared == old_shared;
    let answer = |scope: &str, name: &str, expires_at: Option<i64>, shared: &[i64]| {
        Json(serde_json::json!({ "id": stored.id, "scope": scope, "name": name, "expires_at": expires_at, "shared_mailboxes": shared })).into_response()
    };
    if unchanged {
        return Ok(answer(&stored.scope, &stored.name, stored.expires_at, &old_shared));
    }
    let widens = app_tokens::widens(&stored.scope, new_scope) || app_tokens::expiry_widens(stored.expires_at, new_expiry) || shared_widens;
    if widens && !admin.session_recently_authenticated(&session) {
        return Ok(json_error(StatusCode::UNAUTHORIZED, codes::REAUTH_REQUIRED, "Enter your password again to continue"));
    }
    let (user_hash, token_id) = (session.user_hash.clone(), id.clone());
    let (old_scope, old_expires_at) = (stored.scope.clone(), stored.expires_at);
    let (scope_set, name_set) = (scope.clone().filter(|s| *s != stored.scope), name.clone().filter(|n| *n != stored.name));
    let expiry_set = req.expires_at.filter(|e| *e != stored.expires_at);
    let shared_set = (new_shared != old_shared).then(|| new_shared.clone());
    // A connection's refresh token was capped at its old end: a later end
    // carries over to it, or the app could not renew its access once the old
    // end has passed. One that has ended and cannot be brought back is refused.
    let revive = stored.oauth_client_id.is_some() && app_tokens::expiry_widens(stored.expires_at, new_expiry);
    let ended = app_tokens::past_expiry(stored.expires_at, now);
    let updated = with_server_db(&server_db, move |c| {
        let change = store::Change {
            old_scope: &old_scope,
            old_expires_at,
            scope: scope_set.as_deref(),
            name: name_set.as_deref(),
            expires_at: expiry_set,
        };
        // Undone as a whole when the connection cannot be brought back.
        let done = crate::db::write_atomic(c, |c| {
            if !store::update(c, &user_hash, &token_id, &change)? {
                return Ok(false);
            }
            if let Some(ids) = &shared_set {
                crate::db::shared_mailboxes::set_token_mailboxes(c, &token_id, ids).map_err(|e| NotUpdated::Db(e.to_string()))?;
            }
            if revive && !crate::db::oauth::extend_refresh(c, &token_id, new_expiry, crate::mcp::oauth::REFRESH_TTL, now).map_err(|e| NotUpdated::Db(e.to_string()))? && ended {
                return Err(NotUpdated::ConnectionGone);
            }
            Ok(true)
        });
        match done {
            Ok(done) => Ok(Ok(done)),
            Err(NotUpdated::ConnectionGone) => Ok(Err(())),
            Err(NotUpdated::Db(e)) => Err(e),
        }
    })
    .await
    .map_err(db_error)?;
    match updated {
        Ok(true) => {}
        Ok(false) => return Err(AppError::BadRequest("The token changed meanwhile; reload and try again".into())),
        Err(()) => {
            return Err(AppError::BadRequest("This app's connection has ended for good; revoke it and connect the app again".into())
                .with_code(codes::CONNECTION_ENDED));
        }
    }
    tracing::info!(token = %id, "App token changed");
    // Agents' permissions and lifetime go into their audit log.
    if app_tokens::is_mcp(&stored.scope) {
        if new_scope != stored.scope {
            let summary = serde_json::json!({ "from": stored.scope, "to": new_scope });
            audit_change(&pool, &session.user_hash, &stored, SCOPES_CHANGED, summary).await;
        }
        if new_expiry != stored.expires_at {
            let summary = serde_json::json!({ "from": stored.expires_at, "to": new_expiry });
            audit_change(&pool, &session.user_hash, &stored, EXPIRY_CHANGED, summary).await;
        }
        if new_shared != old_shared {
            let summary = serde_json::json!({ "from": old_shared, "to": new_shared });
            audit_change(&pool, &session.user_hash, &stored, SHARED_MAILBOXES_CHANGED, summary).await;
        }
    }
    Ok(answer(new_scope, new_name, new_expiry, &new_shared))
}

/// Why [`update_token`]'s write was undone.
enum NotUpdated {
    Db(String),
    /// An ended connection has no refresh token a later date could revive.
    ConnectionGone,
}

impl From<String> for NotUpdated {
    fn from(e: String) -> Self {
        NotUpdated::Db(e)
    }
}

impl From<crate::db::DbError> for NotUpdated {
    fn from(e: crate::db::DbError) -> Self {
        NotUpdated::Db(e.to_string())
    }
}

/// New Files, notes or chat scopes only where the server (and, for chat,
/// the user) has them, as when creating.
async fn check_new_scopes(config: &crate::config::AppConfig, session: &SessionState, old: &str, new: &str) -> Result<(), AppError> {
    let added = |prefix: &str| new.split(' ').any(|s| s.starts_with(prefix) && !old.split(' ').any(|o| o == s));
    if !config.files_enabled && added("files.") {
        return Err(AppError::BadRequest(FILES_OFF.into()));
    }
    if !config.notebook_on() && added("notes.") {
        return Err(AppError::BadRequest(NOTES_OFF.into()));
    }
    #[cfg(feature = "matrix")]
    if added("chat.") && !crate::routes::chat::chat_available(&session.user_hash).await {
        return Err(AppError::BadRequest("Chat is not set up on this server".into()));
    }
    #[cfg(not(feature = "matrix"))]
    let _ = session;
    Ok(())
}

/// One row in the agents' activity log: which token, and what changed
/// (`{from, to}`) under the pseudo-tool `what`.
async fn audit_change(pool: &crate::db::pool::DbPoolManager, user_hash: &str, token: &store::StoredToken, what: &'static str, summary: serde_json::Value) {
    let summary = summary.to_string();
    let (token_id, token_name) = (token.id.clone(), token.name.clone());
    let result = crate::db::pool::with_user_db(pool, user_hash, move |conn| {
        crate::db::mcp_audit::record(
            conn,
            &crate::db::mcp_audit::NewEntry {
                at: chrono::Utc::now().timestamp(),
                token_id: &token_id,
                token_name: &token_name,
                tool: what,
                args_summary: &summary,
                outcome: "ok",
                result_count: None,
                error: None,
                duration_ms: 0,
                detail: None,
            },
        )
    })
    .await;
    if let Err(e) = result {
        tracing::warn!(error = %e, "Could not log the token's change");
    }
}

/// The activity log's name for a change of a token's scopes (not a tool).
pub const SCOPES_CHANGED: &str = "scopes_changed";

/// The activity log's name for a change of a token's end date (not a tool).
pub const EXPIRY_CHANGED: &str = "expiry_changed";

/// The activity log's name for a change of the shared mailboxes a token reaches (not a tool).
pub const SHARED_MAILBOXES_CHANGED: &str = "shared_mailboxes_changed";

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, patch};

    Routes::new()
        .route("/tokens", get(list_tokens).post(create_token))
        .demo_hidden()
        .route("/tokens/shared-mailboxes", get(shared_mailboxes))
        .demo_hidden()
        .route("/tokens/{id}", patch(update_token).delete(revoke_token))
        .demo_hidden()
        .authed()
}
