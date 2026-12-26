use std::sync::Arc;

use axum::extract::Path as AxumPath;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use chrono::Utc;
use serde::Serialize;

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::error::AppError;
use crate::realtime::events::{EventBus, MailEvent};
use crate::realtime::outbox_worker::OutboxWorkerManager;
use crate::outbox::{self, iso};
use crate::send::SendRequest;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct ListResponse {
    pub entries: Vec<db::outbox::OutboxEntry>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct StatusResponse {
    pub status: String,
}

/// `POST /api/outbox` — Queue a message for sending after the user's
/// undo-send delay, or at `send_at` ("Send later"). Returns immediately; the actual SMTP send happens in
/// the background via `OutboxWorkerManager`. Earlier queued sends of the same
/// draft are cancelled first, so a scheduled draft sent again goes only once.
pub async fn enqueue_handler(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(outbox_worker_manager): Extension<Arc<OutboxWorkerManager>>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(req): Json<SendRequest>,
) -> Result<Response, AppError> {
    let queued = outbox::enqueue(&session, &config, &outbox_worker_manager, &event_bus, &db_pool_manager, req).await?;
    Ok(Json(queued).into_response())
}

/// `GET /api/outbox` — List entries still scheduled or permanently failed.
pub async fn list_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let entries = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        let mut entries = db::outbox::list_visible(conn)?;
        for e in &mut entries {
            if let Some(d) = &e.draft_id {
                e.draft_uid = db::drafts::get_staging(conn, d)?.and_then(|s| s.imap_uid);
            }
        }
        Ok(entries)
    })
    .await
    .map_err(AppError::InternalError)?;

    Ok(Json(ListResponse { entries }).into_response())
}

/// `DELETE /api/outbox/{id}` — Undo (while still scheduled) or discard
/// (while failed) a queued send. Rejected if the send is already in flight.
pub async fn delete_handler(
    Extension(session): Extension<SessionState>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Response, AppError> {
    enum DeleteOutcome {
        Deleted,
        NotFound,
        InProgress,
    }

    let outcome = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let id = id.clone();
        move |conn| {
            let Some(entry) = db::outbox::get(conn, &id)? else {
                return Ok(DeleteOutcome::NotFound);
            };

            if entry.state == "sending" {
                return Ok(DeleteOutcome::InProgress);
            }

            db::outbox::delete(conn, &id)?;
            Ok(DeleteOutcome::Deleted)
        }
    })
    .await
    .map_err(AppError::InternalError)?;

    match outcome {
        DeleteOutcome::Deleted => {}
        DeleteOutcome::NotFound => return Err(AppError::NotFound("Outbox entry not found".to_string())),
        DeleteOutcome::InProgress => return Err(AppError::BadRequest("Send already in progress, cannot cancel".to_string())),
    }

    event_bus
        .publish(&session.user_hash, MailEvent::OutboxStateChanged {
            id,
            state: "cancelled".to_string(),
            fail_reason: None,
        })
        .await;

    Ok(Json(StatusResponse { status: "cancelled".to_string() }).into_response())
}

/// `POST /api/outbox/{id}/retry` — Requeue a permanently failed entry for
/// an immediate retry (no additional undo delay).
pub async fn retry_handler(
    Extension(session): Extension<SessionState>,
    Extension(outbox_worker_manager): Extension<Arc<OutboxWorkerManager>>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Response, AppError> {
    let requeued = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let id = id.clone();
        move |conn| {
            let now = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
            db::outbox::requeue(conn, &id, &now)
        }
    })
    .await
    .map_err(AppError::from)?;
    if !requeued {
        return Err(AppError::NotFound("No failed outbox entry with that id".to_string()));
    }

    outbox_worker_manager
        .ensure_worker(crate::send::SendCredentials::for_session(&session))
        .notify_one();

    event_bus
        .publish(&session.user_hash, MailEvent::OutboxStateChanged {
            id,
            state: "scheduled".to_string(),
            fail_reason: None,
        })
        .await;

    Ok(Json(StatusResponse { status: "scheduled".to_string() }).into_response())
}

/// `POST /api/outbox/{id}/send-now` — Send a scheduled message right away
/// instead of at its chosen time.
pub async fn send_now_handler(
    Extension(session): Extension<SessionState>,
    Extension(outbox_worker_manager): Extension<Arc<OutboxWorkerManager>>,
    Extension(event_bus): Extension<Arc<EventBus>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Response, AppError> {
    let moved = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let id = id.clone();
        move |conn| db::outbox::send_now(conn, &id, &iso(Utc::now()))
    })
    .await
    .map_err(AppError::from)?;
    if !moved {
        return Err(AppError::NotFound("No scheduled outbox entry with that id".to_string()));
    }

    outbox_worker_manager
        .ensure_worker(crate::send::SendCredentials::for_session(&session))
        .notify_one();

    event_bus
        .publish(&session.user_hash, MailEvent::OutboxStateChanged {
            id,
            state: "scheduled".to_string(),
            fail_reason: None,
        })
        .await;

    Ok(Json(StatusResponse { status: "scheduled".to_string() }).into_response())
}


/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, delete};

    Routes::new()
        .route(
            "/outbox",
            get(list_handler)
                .post(enqueue_handler)
                .layer(axum::extract::DefaultBodyLimit::max(crate::send::PGP_REQUEST_LIMIT)),
        )
        .demo(Method::POST, Demo::Send)
        .route("/outbox/{id}", delete(delete_handler))
        .demo(Method::DELETE, Demo::Write)
        .route("/outbox/{id}/retry", post(retry_handler))
        .demo(Method::POST, Demo::Send)
        .route("/outbox/{id}/send-now", post(send_now_handler))
        .demo(Method::POST, Demo::Send)
        .authed()
}
