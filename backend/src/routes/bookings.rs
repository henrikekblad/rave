//! Bookings found in mail (`crate::bookings`):
//!
//! - `GET    /api/messages/{folder}/{uid}/bookings`                 the message's bookings
//! - `POST   /api/messages/{folder}/{uid}/bookings/{idx}/calendar`  add to the calendar (or update the event)
//! - `DELETE /api/messages/{folder}/{uid}/bookings/{idx}/calendar`  take its event out again
//! - `GET    /api/bookings/upcoming?days=N`                         "Happening soon"
//! - `POST   /api/bookings/{key}/dismiss`                           leave out of (or back into) "Happening soon"

use axum::extract::{Path, Query};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::bookings::calendar::{self, AddBody};
use crate::bookings::store::{self, FoundBooking};
use crate::db;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::routes::AppServices;

/// Days "Happening soon" looks ahead when not told, and at most.
const DEFAULT_DAYS: i64 = 14;
const MAX_DAYS: i64 = 90;

#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MessageBookingsResponse {
    pub bookings: Vec<FoundBooking>,
}

/// `GET /api/messages/{folder}/{uid}/bookings`
pub async fn message_bookings(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path((folder_id, uid)): Path<(FolderId, u32)>,
) -> Result<Response, AppError> {
    let folder = crate::messages::access::folder_for(&session, &folder_id)?;
    let excluded = crate::folder_kind::is_excluded(&session.user_hash, &folder);
    let bookings = if excluded {
        Vec::new()
    } else {
        db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| store::for_message(conn, &folder, uid))
            .await
            .map_err(|e| AppError::InternalError(e.to_string()))?
    };
    Ok(Json(MessageBookingsResponse { bookings }).into_response())
}

/// `POST /api/messages/{folder}/{uid}/bookings/{idx}/calendar`
pub async fn add_to_calendar(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path((folder_id, uid, idx)): Path<(FolderId, u32, u32)>,
    Json(body): Json<AddBody>,
) -> Result<Response, AppError> {
    Ok(Json(calendar::add(&services, &session, &folder_id, uid, idx, body).await?).into_response())
}

/// `DELETE /api/messages/{folder}/{uid}/bookings/{idx}/calendar`
pub async fn remove_from_calendar(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path((folder_id, uid, idx)): Path<(FolderId, u32, u32)>,
) -> Result<Response, AppError> {
    Ok(Json(calendar::remove(&services, &session, &folder_id, uid, idx).await?).into_response())
}

#[derive(Deserialize, Default)]
pub struct UpcomingParams {
    #[serde(default)]
    pub days: Option<i64>,
}

/// A coming booking and the mail it is in.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct UpcomingBooking {
    #[serde(flatten)]
    pub found: FoundBooking,
    pub folder_id: FolderId,
    pub folder_name: String,
    pub uid: u32,
    pub subject: String,
}

#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct UpcomingBookingsResponse {
    pub bookings: Vec<UpcomingBooking>,
}

/// `GET /api/bookings/upcoming?days=N`: bookings from now to N days ahead
/// (and those under way), soonest first.
pub async fn upcoming(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Query(params): Query<UpcomingParams>,
) -> Result<Response, AppError> {
    let days = params.days.unwrap_or(DEFAULT_DAYS).clamp(1, MAX_DAYS);
    let now = chrono::Utc::now().timestamp();
    // Times without an offset are kept as if UTC: a day's margin either side.
    let (from, until) = (now - 12 * 3600, now + days * 86_400);
    let list = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| {
        store::prune(conn, now - 30 * 86_400);
        store::coming(conn, from, until)
    })
    .await
    .map_err(|e| AppError::InternalError(e.to_string()))?;
    let cipher = crate::messages::cipher_for(&session);
    let bookings = list
        .into_iter()
        .filter(|c| crate::messages::may_read(&session, &c.folder).is_ok())
        .map(|c| UpcomingBooking { found: c.found, folder_id: cipher.encrypt(&c.folder), folder_name: c.folder, uid: c.uid, subject: c.subject })
        .collect();
    Ok(Json(UpcomingBookingsResponse { bookings }).into_response())
}

#[derive(Deserialize)]
pub struct DismissBody {
    /// `false` puts it back.
    #[serde(default = "yes")]
    pub dismissed: bool,
}

fn yes() -> bool {
    true
}

/// `POST /api/bookings/{key}/dismiss`
pub async fn dismiss(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(key): Path<String>,
    Json(body): Json<DismissBody>,
) -> Result<Response, AppError> {
    if key.is_empty() || key.len() > 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::BadRequest("Invalid booking".to_string()));
    }
    db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |conn| store::dismiss(conn, &key, body.dismissed))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?;
    Ok(Json(serde_json::json!({ "dismissed": body.dismissed })).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post};

    Routes::new()
        .route("/messages/{folder}/{uid}/bookings", get(message_bookings))
        .route("/messages/{folder}/{uid}/bookings/{idx}/calendar", post(add_to_calendar).delete(remove_from_calendar))
        .demo_capped(Method::POST, Demo::Write, "calendar_events", 150)
        .demo(Method::DELETE, Demo::Write)
        .route("/bookings/upcoming", get(upcoming))
        .route("/bookings/{key}/dismiss", post(dismiss))
        .demo(Method::POST, Demo::Write)
        .authed()
}
