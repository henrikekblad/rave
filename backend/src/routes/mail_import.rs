//! Import mail from a file (`crate::fetch::mail_import`): a
//! Google Takeout archive or `.mbox`, any mbox, or an Outlook `.pst` file.
//! Part of other accounts: 404 `FETCH_DISABLED` when they are off.
//!
//! - `GET    /api/mail-import`                   the imports, uploads, files put on the server, limits
//! - `POST   /api/mail-import/uploads`           begin an upload (`name`, `size`)
//! - `GET    /api/mail-import/uploads/{id}`      how much of it arrived
//! - `PATCH  /api/mail-import/uploads/{id}`      the next chunk as the raw body, starting at
//!   `Upload-Offset` (what arrived so far; 409 with the upload when it is not)
//! - `DELETE /api/mail-import/uploads/{id}`      remove an upload no running import uses
//! - `POST   /api/mail-import/inspect`           look at a file: its format and folders, where
//!   each goes here, and the room needed and free (`source`, `prefix`)
//! - `POST   /api/mail-import/jobs`              import (or with `dry_run`, only count) a file:
//!   `source` (`{"upload": id}`, `{"file": id}` from Files, `{"server": name}`), optional
//!   `folders` (`[{name, chosen}]`), `prefix`, `force` (start without the room for it)
//! - `GET    /api/mail-import/jobs/{id}`         one import's progress
//! - `POST   /api/mail-import/jobs/{id}/stop`    stop after the current message
//! - `POST   /api/mail-import/jobs/{id}/resume`  go on where it stood
//! - `DELETE /api/mail-import/jobs/{id}`         forget an import that has ended (its upload goes)

use std::collections::HashMap;
use axum::body::Body;
use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use super::AppServices;
use crate::auth::session::SessionState;
use crate::db::tag_jobs as jobs;
use crate::error::AppError;
use crate::fetch::mail_import::uploads::{self, SourceRef, Upload, UploadError};
use crate::fetch::mail_import::source::Format;
use crate::fetch::mail_import::{self as mi, codes, Folder, JobView, Plan};
use crate::fetch::FetchService;
use crate::imap::client::ImapCredentials;

fn status(status: StatusCode, code: &'static str, message: impl Into<String>) -> AppError {
    AppError::Status { status, code, message: message.into() }.with_code(code)
}


fn env(services: &AppServices) -> Result<mi::Env, AppError> {
    let svc = services.fetch.clone().ok_or_else(|| AppError::NotFound("Other accounts are turned off on this server".into()).with_code(crate::fetch::codes::DISABLED))?;
    Ok(mi::Env { svc, data_dir: std::path::PathBuf::from(&services.config.data_dir), files_dir: services.config.files_dir().map(str::to_string) })
}

/// Remember the session's login: the import stores mail with it.
fn note(svc: &FetchService, session: &SessionState) -> ImapCredentials {
    let creds = ImapCredentials {
        host: session.imap_host.clone(),
        port: session.imap_port,
        tls: session.imap_tls,
        email: session.email.clone(),
        password: session.password.clone(),
    };
    svc.note_session(&session.user_hash, creds.clone());
    creds
}

fn user_dir(env: &mi::Env, session: &SessionState) -> Result<std::path::PathBuf, AppError> {
    env.dir(&session.user_hash).ok_or_else(|| AppError::BadRequest("Not a user".into()))
}

async fn db<T: Send + 'static>(
    env: &mi::Env,
    session: &SessionState,
    f: impl FnOnce(&rusqlite::Connection) -> crate::db::DbResult<T> + Send + 'static,
) -> Result<T, AppError> {
    // Always a 500, as when these were strings.
    crate::db::pool::with_user_db(&env.svc.db, &session.user_hash, f).await.map_err(|e| AppError::InternalError(e.to_string()))
}

fn not_found() -> AppError {
    AppError::NotFound("No such import".into())
}

fn upload_error(e: UploadError) -> AppError {
    match e {
        UploadError::NotFound => AppError::NotFound("No such upload".into()),
        UploadError::TooLarge => status(StatusCode::PAYLOAD_TOO_LARGE, codes::UPLOAD, "The file or the chunk is larger than allowed or announced"),
        UploadError::NoRoom(free) => {
            status(StatusCode::INSUFFICIENT_STORAGE, codes::NO_ROOM, "There is not enough room on the server's disk for this file").with_detail(free.to_string())
        }
        UploadError::Offset(at) => status(StatusCode::CONFLICT, codes::UPLOAD, "The chunk does not start where the upload stands").with_detail(at.to_string()),
        UploadError::Busy(at) => status(StatusCode::CONFLICT, codes::UPLOAD, "Another chunk of this upload is still arriving").with_detail(at.to_string()),
        UploadError::Body(e) => status(StatusCode::BAD_REQUEST, codes::UPLOAD, format!("The upload broke off: {e}")),
        UploadError::Io(e) => AppError::InternalError(format!("Mail import: could not store the upload: {e}")),
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MailImportServerFile {
    pub name: String,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub size: u64,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MailImportListResponse {
    pub jobs: Vec<JobView>,
    pub uploads: Vec<Upload>,
    /// Files the administrator put into `DATA_DIR/<user>/mail-import/server/`.
    pub server_files: Vec<MailImportServerFile>,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub max_upload_bytes: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub max_chunk_bytes: u64,
}

/// `GET /api/mail-import`
pub async fn list(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let env = env(&services)?;
    let dir = user_dir(&env, &session)?;
    let (jobs, used) = db(&env, &session, |c| Ok((mi::views(c)?, mi::uploads_in_use(c)?))).await?;
    uploads::sweep(&dir, &used, crate::fetch::now()).await;
    let server_files = uploads::server_files(&dir).await.into_iter().map(|(name, size)| MailImportServerFile { name, size }).collect();
    Ok(Json(MailImportListResponse {
        jobs,
        uploads: uploads::list(&dir).await,
        server_files,
        max_upload_bytes: uploads::MAX_UPLOAD,
        max_chunk_bytes: uploads::MAX_CHUNK,
    })
    .into_response())
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MailImportUploadBody {
    pub name: String,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub size: u64,
}

/// `POST /api/mail-import/uploads`
pub async fn upload_create(Extension(session): Extension<SessionState>, services: AppServices, Json(body): Json<MailImportUploadBody>) -> Result<Response, AppError> {
    let env = env(&services)?;
    let dir = user_dir(&env, &session)?;
    let used = db(&env, &session, mi::uploads_in_use).await?;
    uploads::sweep(&dir, &used, crate::fetch::now()).await;
    let u = uploads::create(&dir, &body.name, body.size, crate::fetch::now()).await.map_err(upload_error)?;
    Ok((StatusCode::CREATED, Json(u)).into_response())
}

/// `GET /api/mail-import/uploads/{id}`
pub async fn upload_get(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let env = env(&services)?;
    let u = uploads::get(&user_dir(&env, &session)?, &id).await.ok_or(UploadError::NotFound).map_err(upload_error)?;
    Ok(Json(u).into_response())
}

/// `PATCH /api/mail-import/uploads/{id}` with `Upload-Offset`: the next chunk.
pub async fn upload_chunk(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, AppError> {
    let env = env(&services)?;
    let dir = user_dir(&env, &session)?;
    let offset = headers
        .get("upload-offset")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .ok_or_else(|| status(StatusCode::BAD_REQUEST, codes::UPLOAD, "Upload-Offset is missing"))?;
    let declared = headers.get(axum::http::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|n| n > uploads::MAX_CHUNK) {
        return Err(upload_error(UploadError::TooLarge));
    }
    match uploads::append(&dir, &id, offset, body.into_data_stream()).await {
        Ok(u) => Ok(Json(u).into_response()),
        // Not where it stands, or another chunk of it still arriving (a stalled
        // request): where it stands, so the browser waits or goes on from there.
        Err(UploadError::Offset(at) | UploadError::Busy(at)) => {
            let u = uploads::get(&dir, &id).await.ok_or(UploadError::NotFound).map_err(upload_error)?;
            let mut res = (StatusCode::CONFLICT, Json(u)).into_response();
            if let Ok(v) = at.to_string().parse() {
                res.headers_mut().insert("upload-offset", v);
            }
            Ok(res)
        }
        Err(e) => Err(upload_error(e)),
    }
}

/// `DELETE /api/mail-import/uploads/{id}`
pub async fn upload_delete(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let env = env(&services)?;
    let dir = user_dir(&env, &session)?;
    let running = {
        let id = id.clone();
        db(&env, &session, move |c| {
            Ok(jobs::rows_of_kind(c, mi::KIND)?.iter().any(|r| {
                r.job.state == jobs::state::RUNNING && serde_json::from_str::<Plan>(&r.plan).is_ok_and(|p| p.source == SourceRef::Upload { id: id.clone() })
            }))
        })
        .await?
    };
    if running {
        return Err(status(StatusCode::CONFLICT, codes::BUSY, "An import is reading this file; stop it first"));
    }
    if !uploads::remove(&dir, &id).await {
        return Err(upload_error(UploadError::NotFound));
    }
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

/// Which file: one of the three.
#[derive(Debug, Deserialize, Default, Clone)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MailImportSourceBody {
    /// A finished upload's id.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub upload: Option<String>,
    /// A file in Files (its id).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "number"))]
    pub file: Option<i64>,
    /// A file the administrator put on the server (its name).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub server: Option<String>,
}

/// The source asked for, with its name; checked to be there.
async fn source_of(env: &mi::Env, services: &AppServices, session: &SessionState, body: &MailImportSourceBody) -> Result<(SourceRef, String, std::path::PathBuf), AppError> {
    let dir = user_dir(env, session)?;
    let invalid = || AppError::BadRequest("Give one of upload, file or server".into()).with_code(crate::fetch::codes::INVALID);
    let (source, name) = match (&body.upload, body.file, &body.server) {
        (Some(id), None, None) => {
            let u = uploads::get(&dir, id).await.ok_or(UploadError::NotFound).map_err(upload_error)?;
            if !u.complete {
                return Err(status(StatusCode::CONFLICT, codes::UPLOAD, "The upload is not complete").with_detail(u.received.to_string()));
            }
            (SourceRef::Upload { id: id.clone() }, u.name)
        }
        (None, Some(file_id), None) => {
            if !services.config.files_enabled {
                return Err(crate::files::ops::disabled());
            }
            // rave-files still answers in strings.
            let found = crate::db::pool::with_user_db(&env.svc.db, &session.user_hash, move |c| {
                let f = match crate::files::db::get_live(c, file_id) {
                    Ok(f) => f,
                    Err(crate::files::db::FilesError::NotFound) => return Ok(None),
                    Err(e) => return Err(format!("{e:?}")),
                };
                let Some(v) = f.current_version_id else { return Ok(None) };
                let v = crate::files::db::version(c, file_id, v).map_err(|e| format!("{e:?}"))?;
                Ok(Some((f.name, v.sha256)))
            })
            .await
            .map_err(AppError::InternalError)?;
            let Some((name, sha256)) = found else { return Err(AppError::NotFound("No such file".into())) };
            (SourceRef::Files { file_id, sha256 }, name)
        }
        (None, None, Some(name)) if uploads::valid_name(name) => (SourceRef::Server { name: name.clone() }, name.clone()),
        _ => return Err(invalid()),
    };
    let path = env.path(&session.user_hash, &source).filter(|p| p.is_file()).ok_or_else(|| mi::source_error(&mi::source::SourceError::Gone))?;
    Ok((source, name, path))
}

#[derive(Debug, Deserialize, Clone)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MailImportFolderChoice {
    pub name: String,
    pub chosen: bool,
}

#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MailImportInspectBody {
    pub source: MailImportSourceBody,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub prefix: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub folders: Option<Vec<MailImportFolderChoice>>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MailImportInspectResponse {
    pub name: String,
    pub format: Format,
    pub folders: Vec<Folder>,
    pub prefix: Option<String>,
    /// What the import may store at most: the chosen folders (mbox), the file (pst).
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub bytes_needed: u64,
    /// Free space in the mailbox here, when it has a quota.
    #[cfg_attr(feature = "ts-export", ts(type = "number | null"))]
    pub room: Option<u64>,
    /// `bytes_needed` does not fit into `room` (starting needs `force`).
    pub no_room: bool,
}

const MAX_FOLDERS: usize = 10_000;
const MAX_PREFIX: usize = 200;

fn clean_prefix(prefix: Option<String>) -> Result<Option<String>, AppError> {
    let p = prefix.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    if p.as_ref().is_some_and(|p| p.len() > MAX_PREFIX || p.chars().any(char::is_control)) {
        return Err(AppError::BadRequest("Invalid prefix".into()).with_code(crate::fetch::codes::INVALID).with_detail("prefix"));
    }
    Ok(p)
}

fn choices(folders: Option<Vec<MailImportFolderChoice>>) -> Result<HashMap<String, bool>, AppError> {
    let list = folders.unwrap_or_default();
    if list.len() > MAX_FOLDERS || list.iter().any(|f| f.name.is_empty() || f.name.len() > 1000 || f.name.chars().any(char::is_control)) {
        return Err(AppError::BadRequest("Invalid folders".into()).with_code(crate::fetch::codes::INVALID).with_detail("folders"));
    }
    Ok(list.into_iter().map(|f| (f.name, f.chosen)).collect())
}

/// Look at the file and plan it: (plan without a position, file size).
async fn planned(
    env: &mi::Env,
    services: &AppServices,
    session: &SessionState,
    source: &MailImportSourceBody,
    prefix: Option<String>,
    folders: Option<Vec<MailImportFolderChoice>>,
    dry_run: bool,
) -> Result<(Plan, u64), AppError> {
    let prefix = clean_prefix(prefix)?;
    let choices = choices(folders)?;
    let (source, name, path) = source_of(env, services, session, source).await?;
    let max = env.svc.max_message_bytes as usize;
    let (p, n) = (path.clone(), name.clone());
    let (format, units, labelled) = tokio::task::spawn_blocking(move || mi::inspect(&p, &n, max))
        .await
        .map_err(|e| AppError::InternalError(e.to_string()))?
        .map_err(|e| AppError::from(mi::source_error(&e)))?;
    let creds = note(&env.svc, session);
    let here = mi::here(&env.svc, Some(&creds)).await;
    let folders = mi::plan_folders(&units, &labelled, &here, prefix.as_deref(), &choices);
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let plan = Plan {
        source,
        name,
        format,
        dry_run,
        prefix,
        folders,
        pos: Default::default(),
        counts: Default::default(),
        bytes_total: 0,
        bytes_done: 0,
        check_first: false,
    };
    Ok((plan, size))
}

/// `POST /api/mail-import/inspect`
pub async fn inspect(Extension(session): Extension<SessionState>, services: AppServices, Json(body): Json<MailImportInspectBody>) -> Result<Response, AppError> {
    let env = env(&services)?;
    let (plan, size) = planned(&env, &services, &session, &body.source, body.prefix, body.folders, true).await?;
    let needed = mi::bytes_needed(&plan, size);
    let room = mi::room(&env.svc, &session.user_hash).await;
    Ok(Json(MailImportInspectResponse {
        name: plan.name,
        format: plan.format,
        folders: plan.folders,
        prefix: plan.prefix,
        bytes_needed: needed,
        room,
        no_room: room.is_some_and(|r| needed > r),
    })
    .into_response())
}

#[derive(Debug, Deserialize, Default)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct MailImportStartBody {
    pub source: MailImportSourceBody,
    /// Only count what the import would bring.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub dry_run: Option<bool>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub folders: Option<Vec<MailImportFolderChoice>>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub prefix: Option<String>,
    /// Start although the mail may not fit (duplicates are not counted before).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub force: Option<bool>,
}

async fn view_of(env: &mi::Env, session: &SessionState, id: &str) -> Result<JobView, AppError> {
    let id = id.to_string();
    db(env, session, move |c| Ok(jobs::get_job(c, &id)?.filter(|r| r.job.kind == mi::KIND).and_then(|r| mi::view(&r)))).await?.ok_or_else(not_found)
}

fn busy() -> AppError {
    status(StatusCode::CONFLICT, codes::BUSY, "Another mail import is running; one at a time")
}

/// `POST /api/mail-import/jobs`
pub async fn start(Extension(session): Extension<SessionState>, services: AppServices, Json(body): Json<MailImportStartBody>) -> Result<Response, AppError> {
    let env = env(&services)?;
    let dry_run = body.dry_run.unwrap_or(false);
    let (plan, size) = planned(&env, &services, &session, &body.source, body.prefix, body.folders, dry_run).await?;
    if !dry_run && !body.force.unwrap_or(false) {
        let needed = mi::bytes_needed(&plan, size);
        if let Some(free) = mi::room(&env.svc, &session.user_hash).await
            && needed > free
        {
            return Err(status(StatusCode::INSUFFICIENT_STORAGE, codes::NO_ROOM, "The mail in this file may not fit into your mailbox").with_detail(format!("{needed}/{free}")));
        }
    }
    if mi::running(&session.user_hash).is_some() {
        return Err(busy());
    }
    let id = db(&env, &session, move |c| {
        crate::db::write_atomic(c, |c| {
            if jobs::running_of_kind(c, mi::KIND)?.is_some() {
                return Ok(None);
            }
            mi::create(c, &plan).map(Some)
        })
    })
    .await?
    .ok_or_else(busy)?;
    mi::spawn(env.clone(), &session.user_hash, &id);
    Ok((StatusCode::CREATED, Json(view_of(&env, &session, &id).await?)).into_response())
}

/// `GET /api/mail-import/jobs/{id}`
pub async fn get(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let env = env(&services)?;
    Ok(Json(view_of(&env, &session, &id).await?).into_response())
}

/// `POST /api/mail-import/jobs/{id}/stop`
pub async fn stop(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let env = env(&services)?;
    view_of(&env, &session, &id).await?;
    let running_here = mi::running(&session.user_hash).as_deref() == Some(id.as_str());
    let i = id.clone();
    db(&env, &session, move |c| {
        jobs::request_cancel(c, &i)?;
        // Not running in this process (waiting for a login): stopped at once.
        if !running_here && jobs::get_job(c, &i)?.is_some_and(|r| r.job.state == jobs::state::RUNNING) {
            jobs::set_state(c, &i, jobs::state::CANCELLED, None)?;
        }
        Ok(())
    })
    .await?;
    mi::signal_stop(&session.user_hash, &id);
    Ok(Json(view_of(&env, &session, &id).await?).into_response())
}

/// `POST /api/mail-import/jobs/{id}/resume`
pub async fn resume(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let env = env(&services)?;
    note(&env.svc, &session);
    let job = view_of(&env, &session, &id).await?;
    if job.state == jobs::state::DONE {
        return Err(status(StatusCode::CONFLICT, codes::BUSY, "This import is done; start a new one"));
    }
    if mi::running(&session.user_hash).is_some() {
        return Err(busy());
    }
    let i = id.clone();
    let ok = db(&env, &session, move |c| {
        crate::db::write_atomic(c, |c| {
            if jobs::running_of_kind(c, mi::KIND)?.is_some_and(|r| r != i) {
                return Ok(false);
            }
            jobs::set_state(c, &i, jobs::state::RUNNING, None)?;
            Ok(true)
        })
    })
    .await?;
    if !ok || !mi::spawn(env.clone(), &session.user_hash, &id) {
        return Err(busy());
    }
    Ok(Json(view_of(&env, &session, &id).await?).into_response())
}

/// `DELETE /api/mail-import/jobs/{id}`
pub async fn delete(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let env = env(&services)?;
    view_of(&env, &session, &id).await?;
    let i = id.clone();
    let removed = db(&env, &session, move |c| {
        let plan = jobs::get_job(c, &i)?.and_then(|r| serde_json::from_str::<Plan>(&r.plan).ok());
        if !jobs::delete_job(c, &i)? {
            return Ok(None);
        }
        // Its upload goes, unless another import still uses it.
        let used = mi::uploads_in_use(c)?;
        Ok(Some(plan.and_then(|p| match p.source {
            SourceRef::Upload { id } if !used.contains(&id) => Some(id),
            _ => None,
        })))
    })
    .await?;
    let Some(upload) = removed else { return Err(status(StatusCode::CONFLICT, codes::BUSY, "Stop the import first")) };
    if let Some(u) = upload {
        uploads::remove(&user_dir(&env, &session)?, &u).await;
    }
    Ok(Json(serde_json::json!({ "status": "ok" })).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF; not in the demo.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get as get_r, post};

    Routes::new()
        .route("/mail-import", get_r(list))
        .route("/mail-import/uploads", post(upload_create))
        .route(
            "/mail-import/uploads/{id}",
            get_r(upload_get).patch(upload_chunk).delete(upload_delete).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/mail-import/inspect", post(inspect))
        .route("/mail-import/jobs", post(start))
        .route("/mail-import/jobs/{id}", get_r(get).delete(delete))
        .route("/mail-import/jobs/{id}/stop", post(stop))
        .route("/mail-import/jobs/{id}/resume", post(resume))
        .demo_hidden_all()
        .authed()
}
