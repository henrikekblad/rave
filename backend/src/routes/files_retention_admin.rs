//! A Files retention lock lifted by a server administrator (under
//! `routes::admin`'s guards): the user's own routes are rave-files-app's
//! (`web::files_retention`, at `crate::routes::files_retention`).
//!
//! - `GET /api/admin/users/{login}/files-retention`: the user's locked folders.
//! - `DELETE /api/admin/users/{login}/files-retention/{folder_id}`: lift one.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};

use super::AppServices;
use crate::auth::session::SessionState;
use crate::files::db as fdb;
use crate::files::ops::codes;
use crate::files::retention_lock::{self as lock, ChangedBy, FolderLock};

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
