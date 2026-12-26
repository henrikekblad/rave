//! Sharing across kinds (`crate::sharing`), below `/api/sharing`:
//!
//! - `GET /` → `{with_me, by_me, links, files_sharing, public_links,
//!   custom_server}`: Settings → Sharing (`sharing::overview`), each item
//!   `{kind, id, name, owner?, level?, raw_level?, people?, people_count,
//!   created_at?, available, place?}`; changes go through each kind's routes.
//! - `GET /people?q=&limit=` → `{people: [{login, seen_in: [calendar |
//!   files | mailbox]}]}`: who to suggest in a share dialog, only people the
//!   user already shares with (never a list of the server's users).
//!
//! Signed in, with CSRF; never for an MCP agent (403) and hidden in the demo
//! (as the share routes are).

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;

use super::AppServices;
use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::db::DbError;
use crate::sharing;

fn db_err(e: DbError) -> AppError {
    AppError::InternalError(format!("sharing: {e}"))
}

/// Agents see their user's own data only, not who they share with.
fn not_for_agents() -> Result<(), AppError> {
    if db::pool::in_agent_task() {
        return Err(AppError::Status { status: StatusCode::FORBIDDEN, code: "SHARING_NOT_FOR_AGENTS", message: "Not available to agents".to_string() });
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
pub struct PeopleQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// `GET /api/sharing/people`: people the user already shares with.
pub async fn people(Extension(session): Extension<SessionState>, services: AppServices, Query(query): Query<PeopleQuery>) -> Result<Response, AppError> {
    not_for_agents()?;
    if query.q.len() > 320 {
        return Ok(Json(serde_json::json!({ "people": [] })).into_response());
    }
    let (me, login, limit) = (session.user_hash.clone(), session.email.clone(), query.limit.unwrap_or(20));
    let people = db::server::with_server_db(&services.server_db, move |c| sharing::people::people(c, &me, &login, &query.q, limit)).await.map_err(db_err)?;
    Ok(Json(serde_json::json!({ "people": people })).into_response())
}

/// `GET /api/sharing`: everything shared with the user and by them.
pub async fn overview(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    not_for_agents()?;
    Ok(Json(sharing::overview::overview(&services, &session).await?).into_response())
}

/// This module's routes (`routes::registry`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    Routes::new()
        // Other users' logins: never in the demo.
        .route("/sharing", get(overview))
        .demo_hidden()
        .route("/sharing/people", get(people))
        .demo_hidden()
        .authed()
}
