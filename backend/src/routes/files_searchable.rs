//! *Make searchable* for files already in Files
//! (`crate::files::searchable_job`): `/api/files/searchable`, which files it
//! is offered on, and its background jobs (start, list, stop, resume,
//! dismiss). Works whether *Make scans searchable* is on or not; needs the
//! built-in OCR (409 `FILES_NO_OCR` without it).

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use super::AppServices;
use crate::auth::session::SessionState;
use crate::db::tag_jobs::{self as jobs, state};
use crate::error::AppError;
use crate::files::ops::status;
use crate::files::searchable_job::{self as sj, JobView, Scope, Status};

/// The server has no OCR: nothing can be made searchable.
pub const NO_OCR: &str = "FILES_NO_OCR";
const NOT_FOUND: &str = crate::files::ops::codes::NOT_FOUND;

fn env() -> Result<sj::Env, AppError> {
    sj::env().ok_or_else(|| status(StatusCode::CONFLICT, NO_OCR, "Text recognition (OCR) is off on this server"))
}

async fn db<T: Send + 'static>(
    services: &AppServices,
    session: &SessionState,
    f: impl FnOnce(&rusqlite::Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, AppError> {
    if services.db_pool_manager.gate().is_deleted(&session.user_hash) {
        return Err(AppError::NotFound("This user's data is being removed".into()));
    }
    crate::db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, f).await.map_err(AppError::InternalError)
}

async fn view_of(services: &AppServices, session: &SessionState, id: String) -> Result<JobView, AppError> {
    db(services, session, move |c| sj::job(c, &id)).await?.ok_or_else(|| status(StatusCode::NOT_FOUND, NOT_FOUND, "No such job"))
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "SearchableCheckBody"))]
pub struct CheckBody {
    pub ids: Vec<i64>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "SearchableCheckResponse"))]
pub struct CheckResponse {
    /// *Make searchable* does something for these.
    pub candidates: Vec<i64>,
    /// PDFs not looked at yet (ask again in a moment).
    pub unknown: Vec<i64>,
    /// Each file asked about that is still there.
    pub status: std::collections::BTreeMap<i64, Status>,
    /// *Read the text again* runs the OCR on these (scans and pictures,
    /// with text or not).
    pub rereadable: Vec<i64>,
}

/// `POST /api/files/searchable/check`: which of these files *Make
/// searchable* is offered on. Without OCR: none.
pub async fn check(Extension(session): Extension<SessionState>, Json(body): Json<CheckBody>) -> Result<Response, AppError> {
    let Some(env) = sj::env() else {
        return Ok(Json(CheckResponse { candidates: Vec::new(), unknown: Vec::new(), status: Default::default(), rereadable: Vec::new() }).into_response());
    };
    let found = sj::checked(&env, &session.user_hash, body.ids).await.map_err(AppError::InternalError)?;
    let status: std::collections::BTreeMap<i64, Status> = found.status.into_iter().collect();
    let of = |s: Status| status.iter().filter(|(_, v)| **v == s).map(|(id, _)| *id).collect::<Vec<_>>();
    Ok(Json(CheckResponse { candidates: of(Status::Candidate), unknown: of(Status::Unknown), status, rereadable: found.rereadable }).into_response())
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "SearchableReadAgainResponse"))]
pub struct ReadAgainResponse {
    /// Files queued to be read again (copies of a content included).
    pub queued: usize,
}

/// `POST /api/files/searchable/read-again`: *Read the text again* on these
/// files: the Files search reads them again, the OCR too, in the
/// background (scans and pictures, with text or not). Without OCR: 409.
pub async fn read_again(Extension(session): Extension<SessionState>, Json(body): Json<CheckBody>) -> Result<Response, AppError> {
    let env = env()?;
    let queued = sj::read_again(&env, &session.user_hash, body.ids).await.map_err(AppError::InternalError)?;
    Ok(Json(ReadAgainResponse { queued }).into_response())
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "SearchableJobsResponse"))]
pub struct JobsResponse {
    pub jobs: Vec<JobView>,
    /// The server reads text with OCR (without it nothing is made).
    pub ocr: bool,
}

/// `GET /api/files/searchable/jobs`: the user's jobs, newest first (a job
/// a restart left running is resumed).
pub async fn list(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let env = sj::env();
    if let Some(env) = &env {
        sj::resume_pending(env, &session.user_hash).await;
    }
    let jobs = db(&services, &session, sj::views).await?;
    Ok(Json(JobsResponse { jobs, ocr: env.is_some() }).into_response())
}

/// `POST /api/files/searchable/jobs`: make these files searchable, in the
/// background (added to the job that runs, if one does).
pub async fn start(Extension(session): Extension<SessionState>, services: AppServices, Json(scope): Json<Scope>) -> Result<Response, AppError> {
    let env = env()?;
    let id = db(&services, &session, move |c| {
        let title = match &scope {
            Scope::Files { ids } if ids.len() == 1 => name_of(c, ids[0])?,
            Scope::Folder { id: Some(id), .. } => match crate::files::db::live_folder(c, Some(*id)) {
                Ok(_) => name_of(c, *id)?,
                Err(_) => return Ok(None),
            },
            _ => String::new(),
        };
        let files = sj::files_of(c, &scope).map_err(|e| e.to_string())?;
        sj::start(c, scope, &title, files).map(Some)
    })
    .await?
    .ok_or_else(|| status(StatusCode::NOT_FOUND, NOT_FOUND, "No such folder"))?;
    sj::spawn(env, &session.user_hash, &id);
    let view = view_of(&services, &session, id).await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

fn name_of(c: &rusqlite::Connection, id: i64) -> Result<String, String> {
    use rusqlite::OptionalExtension;
    Ok(c.query_row("SELECT name FROM files WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(|e| e.to_string())?.unwrap_or_default())
}

/// `POST /api/files/searchable/jobs/{id}/stop`: stop after the files being
/// made (it can be resumed).
pub async fn stop(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let job = id.clone();
    let known = db(&services, &session, move |c| match sj::job(c, &job)? {
        Some(_) => jobs::request_cancel(c, &job).map(|_| true).map_err(String::from),
        None => Ok(false),
    })
    .await?;
    if !known {
        return Err(status(StatusCode::NOT_FOUND, NOT_FOUND, "No such job"));
    }
    Ok(Json(view_of(&services, &session, id).await?).into_response())
}

/// `POST /api/files/searchable/jobs/{id}/resume`: go on with a stopped or
/// failed job where it stood, its failed files tried again (*Try the failed
/// ones again* on a done job).
pub async fn resume(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let env = env()?;
    let job = id.clone();
    // One write, as the worker's end is: a job still stopping goes on, one
    // that has just ended is started again, never a resume in between that
    // the worker's end undoes.
    let ok = db(&services, &session, move |c| {
        crate::db::write_atomic(c, |c| {
            let Some(v) = sj::job(c, &job)? else { return Ok(None) };
            if v.state == state::RUNNING {
                // Still stopping: it goes on instead.
                sj::go_on(c, &job)?;
                return Ok(Some(true));
            }
            // One at a time: another running is resumed instead. Done: only
            // its failed files, tried again.
            if jobs::running_of_kind(c, sj::KIND)?.is_some() || !sj::ready_to_resume(c, &job)? {
                return Ok(Some(false));
            }
            jobs::set_state(c, &job, state::RUNNING, None)?;
            Ok(Some(true))
        })
    })
    .await?;
    match ok {
        None => return Err(status(StatusCode::NOT_FOUND, NOT_FOUND, "No such job")),
        Some(false) => return Err(status(StatusCode::CONFLICT, "FILES_JOB_BUSY", "Another job is running, or this one is done with none failed")),
        Some(true) => {
            sj::spawn(env, &session.user_hash, &id);
        }
    }
    Ok(Json(view_of(&services, &session, id).await?).into_response())
}

/// `DELETE /api/files/searchable/jobs/{id}`: forget a job that has ended.
pub async fn delete(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let deleted = db(&services, &session, move |c| match sj::job(c, &id)? {
        Some(v) if v.state != state::RUNNING => jobs::delete_job(c, &id).map_err(String::from),
        _ => Ok(false),
    })
    .await?;
    if !deleted {
        return Err(status(StatusCode::NOT_FOUND, NOT_FOUND, "No such job that has ended"));
    }
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{delete, get, post};

    Routes::new()
        .route("/files/searchable/check", post(check))
        .route("/files/searchable/read-again", post(read_again))
        .route("/files/searchable/jobs", get(list).post(start))
        .route("/files/searchable/jobs/{id}", delete(self::delete))
        .route("/files/searchable/jobs/{id}/stop", post(stop))
        .route("/files/searchable/jobs/{id}/resume", post(resume))
        .layer(axum::middleware::from_fn(crate::routes::files::guard))
        .authed()
}
