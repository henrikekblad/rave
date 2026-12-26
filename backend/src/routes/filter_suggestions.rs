//! Filter suggestions (#89, `crate::filter_suggest`): counting the user's own
//! moves and tags as they happen, the suggestion that goes back with the
//! answer, and Settings → Filters' "Suggest filters" and dismissed senders.

use std::sync::Arc;

use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::filter_suggest::{self as fs, DismissedSender};
use crate::db::DbResult;

/// Settings → Filters: whether filters are suggested, and the senders and
/// domains turned down.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FilterSuggestionSettings {
    pub enabled: bool,
    pub dismissed: Vec<DismissedSender>,
}

fn settings(conn: &rusqlite::Connection) -> DbResult<FilterSuggestionSettings> {
    Ok(FilterSuggestionSettings { enabled: fs::enabled(conn)?, dismissed: fs::dismissed(conn)? })
}

/// `GET /api/filters/suggestions`
pub async fn get_settings(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let v = db::pool::with_user_db(&pool, &session.user_hash, settings).await.map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(Json(v).into_response())
}

#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct SetSuggestionsBody {
    pub enabled: bool,
}

/// `PUT /api/filters/suggestions {enabled}`: on or off ("Never ask"); off
/// forgets what was counted.
pub async fn set_settings(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<SetSuggestionsBody>,
) -> Result<Response, AppError> {
    let v = db::pool::with_user_db(&pool, &session.user_hash, move |conn| {
        fs::set_enabled(conn, body.enabled)?;
        settings(conn)
    })
    .await
    .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(Json(v).into_response())
}

#[derive(Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DismissBody {
    /// A sender's address, or a domain.
    pub key: String,
}

/// Longest key taken (an address is at most 254 characters).
const MAX_KEY: usize = 320;

fn check_key(key: &str) -> Result<(), AppError> {
    let key = key.trim();
    if key.is_empty() || key.len() > MAX_KEY || key.chars().any(char::is_whitespace) {
        return Err(AppError::BadRequest("Give a sender's address or a domain".to_string()));
    }
    Ok(())
}

/// `POST /api/filters/suggestions/dismissed {key}`: "Not for this sender".
pub async fn dismiss(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<DismissBody>,
) -> Result<Response, AppError> {
    check_key(&body.key)?;
    let v = db::pool::with_user_db(&pool, &session.user_hash, move |conn| {
        fs::dismiss(conn, &body.key, fs::now())?;
        settings(conn)
    })
    .await
    .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(Json(v).into_response())
}

/// `POST /api/filters/suggestions/dismissed/remove {key}`: undo a dismissal.
pub async fn undismiss(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<DismissBody>,
) -> Result<Response, AppError> {
    check_key(&body.key)?;
    let v = db::pool::with_user_db(&pool, &session.user_hash, move |conn| {
        fs::undismiss(conn, &body.key)?;
        settings(conn)
    })
    .await
    .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(Json(v).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post};

    Routes::new()
        .route(
            "/filters/suggestions",
            get(get_settings).put(set_settings),
        )
        .demo(Method::PUT, Demo::Write)
        .route("/filters/suggestions/dismissed", post(dismiss))
        .route("/filters/suggestions/dismissed/remove", post(undismiss))
        .authed()
}
