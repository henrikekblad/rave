//! Files retention lock (`crate::files::retention_lock`): a folder's
//! *Keep files for N years*.
//!
//! - `GET /api/files/retention`: every folder with its own lock.
//! - `PUT /api/files/{id}/retention` `{"years": N | null}`: set, change or
//!   turn off a folder's lock. A new or longer lock is free; a shorter one
//!   or `null` needs a recent re-authentication (401 `REAUTH_REQUIRED`,
//!   as for app passwords). Every change is in the Activity log.
//!
//! A server administrator lifts a lock from `routes::admin`.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use super::AppServices;
use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::files::db as fdb;
use crate::files::ops::{self, codes, run, status};
use crate::files::retention_lock::{self as lock, ChangedBy, FolderLock, LockedFolder};

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct RetentionBody {
    /// 1 to 30 years; `null` turns the lock off.
    pub years: Option<u32>,
}

/// A folder's lock after a change.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct RetentionAnswer {
    pub folder_id: i64,
    /// `null`: no lock of its own.
    pub years: Option<u32>,
    pub set_at: Option<i64>,
}

fn parse_id(id: &str) -> Result<i64, AppError> {
    id.parse::<i64>().map_err(|_| AppError::BadRequest("Bad id".into()))
}

/// `GET /api/files/retention`.
pub async fn list(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Json<Vec<LockedFolder>>, AppError> {
    Ok(Json(run(&services.base(), &session, lock::list).await?))
}

enum Change {
    Done { before: Option<FolderLock>, after: Option<FolderLock>, path: String },
    NeedsReauth,
    NotAFolder,
}

/// `PUT /api/files/{id}/retention`.
pub async fn put(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>, Json(body): Json<RetentionBody>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    if let Some(y) = body.years
        && !(1..=lock::MAX_YEARS).contains(&y)
    {
        return Err(AppError::BadRequest(format!("Keep files for 1 to {} years", lock::MAX_YEARS)));
    }
    let years = body.years;
    let fresh = services.admin.session_recently_authenticated(&session);
    let now = crate::files::now();
    let change = run(&services.base(), &session, move |c| {
        let f = fdb::get_live(c, id)?;
        if !f.is_folder() {
            return Ok(Change::NotAFolder);
        }
        let before = lock::lock_of(c, id)?;
        if lock::shortens(before, years) && !fresh {
            return Ok(Change::NeedsReauth);
        }
        if before.map(|b| b.years) == years {
            return Ok(Change::Done { before, after: before, path: String::new() });
        }
        lock::set(c, id, years, now)?;
        Ok(Change::Done { before, after: lock::lock_of(c, id)?, path: fdb::display_path(c, id)? })
    })
    .await?;
    match change {
        Change::NotAFolder => Err(status(StatusCode::BAD_REQUEST, codes::RETENTION_FOLDER_ONLY, "Only a folder keeps its files for a number of years")),
        Change::NeedsReauth => Ok(crate::routes::auth::json_error(
            StatusCode::UNAUTHORIZED,
            crate::error::codes::REAUTH_REQUIRED,
            "Enter your password again to keep files for a shorter time",
        )),
        Change::Done { before, after, path } => {
            let (from, to) = (before.map(|l| l.years), after.map(|l| l.years));
            if from != to {
                let entry = lock::activity_entry(id, &path, from, to, ChangedBy::Owner);
                crate::activity_log::record(&services.db_pool_manager, &session.user_hash, entry).await;
                ops::publish(&services.base(), &session, vec![id], vec![id]).await;
            }
            Ok(Json(RetentionAnswer { folder_id: id, years: to, set_at: after.map(|l| l.set_at) }).into_response())
        }
    }
}

/// A user's Files databases (every spelling of the login with data).
async fn user_dbs(services: &AppServices, login: &str) -> Vec<String> {
    let gate = services.db_pool_manager.gate().clone();
    crate::users::accounts::user_hashes(services, login)
        .await
        .into_iter()
        .filter(|h| !gate.is_deleted(h) && std::path::Path::new(&services.config.data_dir).join(h).is_dir())
        .collect()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::error!(error = %e, "Files retention lock");
    crate::routes::auth::json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "An internal error occurred")
}

/// `GET /api/admin/users/{login}/files-retention`: the user's locked folders.
pub async fn admin_list(services: AppServices, Path(login): Path<String>) -> Response {
    let login = match crate::routes::admin::clean_login(&login) {
        Ok(l) => l,
        Err(r) => return *r,
    };
    let mut out = Vec::new();
    for hash in user_dbs(&services, &login).await {
        match crate::db::pool::with_user_db(&services.db_pool_manager, &hash, |c| lock::list(c).map_err(|e| format!("{e:?}"))).await {
            Ok(list) => out.extend(list),
            Err(e) => return internal(e),
        }
    }
    Json(out).into_response()
}

/// `DELETE /api/admin/users/{login}/files-retention/{folder_id}`: lift a
/// folder's lock (in the administrators' log and the user's Activity log).
pub async fn admin_lift(Extension(session): Extension<SessionState>, services: AppServices, Path((login, folder)): Path<(String, String)>) -> Response {
    let login = match crate::routes::admin::clean_login(&login) {
        Ok(l) => l,
        Err(r) => return *r,
    };
    let Ok(folder) = folder.parse::<i64>() else {
        return crate::routes::auth::json_error(StatusCode::BAD_REQUEST, "BAD_REQUEST", "Bad id");
    };
    let mut lifted = None;
    for hash in user_dbs(&services, &login).await {
        let done = crate::db::pool::with_user_db(&services.db_pool_manager, &hash, move |c| {
            let run = || -> fdb::R<Option<(FolderLock, String)>> {
                let Some(before) = lock::lock_of(c, folder)? else { return Ok(None) };
                let path = fdb::display_path(c, folder)?;
                // A folder in the trash keeps its setting; lift it there too.
                lock::forget(c, &[folder])?;
                Ok(Some((before, path)))
            };
            run().map_err(|e| format!("{e:?}"))
        })
        .await;
        match done {
            Ok(Some((before, path))) => {
                let entry = lock::activity_entry(folder, &path, Some(before.years), None, ChangedBy::Admin);
                crate::activity_log::record(&services.db_pool_manager, &hash, entry).await;
                lifted = Some((before, path));
                break;
            }
            Ok(None) => {}
            Err(e) => return internal(e),
        }
    }
    let Some((before, path)) = lifted else {
        return crate::routes::auth::json_error(StatusCode::NOT_FOUND, codes::NOT_FOUND, "No retention lock on that folder");
    };
    let detail = format!("{path}: {} years", before.years);
    crate::routes::admin::log_action_detail(&services, &session.email, "lift_files_retention", &login, Some(detail)).await;
    tracing::info!(admin = %session.email, user = %login, folder, "Administrator lifted a Files retention lock");
    Json(serde_json::json!({ "folderId": folder, "years": null })).into_response()
}

/// The administrators' routes, under `routes::admin`'s guards (an
/// administrator who re-authenticated recently).
pub(crate) fn admin_routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{delete, get};

    Routes::new()
        .route("/users/{login}/files-retention", get(admin_list))
        .demo_hidden()
        .route("/users/{login}/files-retention/{folder}", delete(admin_lift))
        .demo_hidden()
}

/// This module's routes (`routes::registry`): signed in, with CSRF, and 404
/// FILES_DISABLED unless FILES_ENABLED (`files::guard`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    // Not in the demo: a lock there would stop other visitors' deletes.

    Routes::new()
        .route("/files/retention", get(list))
        .route("/files/{id}/retention", axum::routing::put(put))
        .layer(axum::middleware::from_fn(crate::routes::files::guard))
        .authed()
}
