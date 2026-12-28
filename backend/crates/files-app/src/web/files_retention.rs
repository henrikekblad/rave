//! Files retention lock (`crate::files::retention_lock`): a folder's
//! *Keep files for N years*.
//!
//! - `GET /api/files/retention`: every folder with its own lock.
//! - `PUT /api/files/{id}/retention` `{"years": N | null}`: set, change or
//!   turn off a folder's lock. A new or longer lock is free; a shorter one
//!   or `null` needs a recent re-authentication (401 `REAUTH_REQUIRED`,
//!   as for app passwords). Every change is in the Activity log.
//!
//! A server administrator lifts a lock from `routes::admin` (the server's
//! `routes::files_retention_admin`).

use axum::extract::Path;
use axum::http::{Extensions, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use rave_app::Services;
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
pub async fn list(Extension(session): Extension<SessionState>, services: Services) -> Result<Json<Vec<LockedFolder>>, AppError> {
    Ok(Json(run(&services, &session, lock::list).await?))
}

enum Change {
    Done { before: Option<FolderLock>, after: Option<FolderLock>, path: String },
    NeedsReauth,
    NotAFolder,
}

/// `PUT /api/files/{id}/retention`.
pub async fn put(
    Extension(session): Extension<SessionState>,
    services: Services,
    ext: Extensions,
    Path(id): Path<String>,
    Json(body): Json<RetentionBody>,
) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    if let Some(y) = body.years
        && !(1..=lock::MAX_YEARS).contains(&y)
    {
        return Err(AppError::BadRequest(format!("Keep files for 1 to {} years", lock::MAX_YEARS)));
    }
    let years = body.years;
    let fresh = crate::host::host().reauthenticated(&ext, &session);
    let now = crate::files::now();
    let change = run(&services, &session, move |c| {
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
        Change::NeedsReauth => Ok(crate::error::json_error(
            StatusCode::UNAUTHORIZED,
            crate::error::codes::REAUTH_REQUIRED,
            "Enter your password again to keep files for a shorter time",
        )),
        Change::Done { before, after, path } => {
            let (from, to) = (before.map(|l| l.years), after.map(|l| l.years));
            if from != to {
                let entry = lock::activity_entry(id, &path, from, to, ChangedBy::Owner);
                crate::activity_log::record(&services.db_pool_manager, &session.user_hash, entry).await;
                ops::publish(&services, &session, vec![id], vec![id]).await;
            }
            Ok(Json(RetentionAnswer { folder_id: id, years: to, set_at: after.map(|l| l.set_at) }).into_response())
        }
    }
}

/// This module's routes (`routes::registry`): signed in, with CSRF, and 404
/// FILES_DISABLED unless FILES_ENABLED (`files::guard`).
pub fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::get;

    // Not in the demo: a lock there would stop other visitors' deletes.

    Routes::new()
        .route("/files/retention", get(list))
        .route("/files/{id}/retention", axum::routing::put(put))
        .layer(axum::middleware::from_fn(super::files::guard))
        .authed()
}
