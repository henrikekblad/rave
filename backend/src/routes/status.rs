//! Settings → Account → Status: read-only state of the user's sync, push and
//! storage on the server, and the Rave version. Administrators also see
//! which *Sign in with Google / Microsoft* the server offers, and why not
//! (names of missing variables, never their values), and the document
//! editors of Files (`OFFICE_EDITOR_URL`): set or not, refused and why, and
//! whether their address answers Rave's server (the web app checks the same
//! from the browser, which is what counts), and whether the links for people
//! outside are on an address that looks internal.
//!
//! - `GET /api/status`
//! - `POST /api/search/rebuild`: rebuild the search index (from the cache,
//!   bodies no longer cached fetched again by the deep indexer).
//! - `POST /api/status/reclaim`: give the space of dropped message bodies back
//!   to the disk (see `crate::body_cache`).

use std::path::Path;
use std::sync::Arc;

use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::auth::session::SessionState;
use crate::config::AppConfig;
use crate::db;
use crate::error::AppError;
use crate::realtime::idle::IdleState;
use crate::search::engine::SearchEngine;

#[derive(Debug, Serialize)]
pub struct StatusResponse {
    pub version: &'static str,
    pub sync: SyncStatus,
    pub background: BackgroundStatus,
    pub push: PushStatus,
    pub storage: StorageStatus,
    /// Other accounts mail is fetched from; `None` when the feature is off.
    pub other_accounts: Option<Vec<OtherAccountStatus>>,
    pub search: SearchStatus,
    /// The server's copy of this login's mailbox from the server it is handed
    /// on to (`rave-admin mail-backup`); `None` when there is none for it.
    pub mail_backup: Option<MailBackupStatus>,
    /// Sign in with Google / Microsoft as set up on the server; only for
    /// administrators (`None` for everyone else).
    pub sign_in: Option<Vec<crate::fetch::oauth::SignInSetup>>,
    /// Files (`FILES_ENABLED`): what the user's files take and their quota;
    /// `None` when Files are off.
    pub files: Option<crate::routes::files::FilesUsage>,
    /// The document editors (`OFFICE_EDITOR_URL`); only for administrators.
    pub editors: Option<EditorsStatus>,
    /// The addresses links for people outside are given out on; only for
    /// administrators.
    pub public_links: Option<PublicLinksStatus>,
}

/// Where the links for people outside point, and whether that looks like an
/// address only this network reaches (`AppConfig::address_looks_internal`):
/// a home server reached only on the LAN or over a VPN, whose booking pages,
/// polls and share links do not open for anyone outside.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PublicLinksStatus {
    /// `WEBAUTHN_RP_ORIGIN` with `BASE_PATH`; `None` when not set.
    pub url: Option<String>,
    pub local: bool,
    /// The links to people outside Rave's page (`FILES_EXTERNAL_URL`, else
    /// `url`); `None` when sharing with them is off.
    pub external_url: Option<String>,
    pub external_local: bool,
}

fn public_links_state(config: &AppConfig) -> PublicLinksStatus {
    let external = config.files_external_on();
    PublicLinksStatus {
        url: config.public_url(),
        local: config.public_links_local(),
        external_url: if external { config.files_external_url().or_else(|| config.public_url()) } else { None },
        external_local: external && config.files_external_links_local(),
    }
}

/// The document editors of Files as set up on the server.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EditorsStatus {
    /// `off` (no `OFFICE_EDITOR_URL`), `no_files` (set, but Files is off),
    /// `refused` (set, but not usable: `refused` says why) or `on`.
    pub state: &'static str,
    /// The address set (also with Files off).
    pub url: Option<String>,
    pub origin: Option<String>,
    pub refused: Option<&'static str>,
    /// What Rave's server finds at the address; with `on` only.
    pub server: Option<EditorsServerCheck>,
}

/// One look from Rave's server at the editors' address (kept a minute).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EditorsServerCheck {
    /// The bridge page answered 200.
    pub reachable: bool,
    pub http_status: Option<u16>,
    /// Why it did not answer (connection refused, timeout, DNS...).
    pub error: Option<String>,
    /// The bridge page's `frame-ancestors` (which pages may show the
    /// editors), as the editors' server sends it.
    pub frame_ancestors: Option<String>,
    /// `probe.html` answers (rave-office 0.26 and later): the web app's
    /// check from the browser needs it.
    pub probe: bool,
    pub checked_at: i64,
}

/// The editors' state from the configuration (no network).
fn editors_state(config: &AppConfig) -> EditorsStatus {
    let raw = config.office_editor_url.as_deref().map(str::trim).filter(|u| !u.is_empty());
    let (state, url, origin, refused) = match (config.office_editor(), raw, config.office_editor_refused) {
        (Some(e), _, _) => ("on", Some(e.url), Some(e.origin), None),
        (None, Some(u), _) if !config.files_enabled => ("no_files", Some(u.to_string()), None, None),
        (None, Some(u), _) => ("refused", Some(u.to_string()), None, Some("OFFICE_EDITOR_URL is not a plain http(s) URL; the editors are off")),
        (None, None, Some(why)) => ("refused", None, None, Some(why)),
        (None, None, None) => ("off", None, None, None),
    };
    EditorsStatus { state, url, origin, refused, server: None }
}

/// The `frame-ancestors` directive's sources in a Content-Security-Policy.
fn frame_ancestors(csp: &str) -> Option<String> {
    csp.split(';')
        .map(str::trim)
        .find_map(|d| d.strip_prefix("frame-ancestors").filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace)))
        .map(|rest| rest.split_whitespace().collect::<Vec<_>>().join(" "))
}

static EDITORS_CHECK: std::sync::Mutex<Option<(std::time::Instant, String, EditorsServerCheck)>> = std::sync::Mutex::new(None);

/// Rave's server at the editors' address: the bridge page (its status and
/// who may frame it) and the probe page. No redirects, 5 s each; the
/// answer is kept a minute (the page is polled while open).
async fn editors_server_check(url: &str) -> EditorsServerCheck {
    if let Some((at, u, c)) = EDITORS_CHECK.lock().ok().and_then(|g| g.clone())
        && u == url
        && at.elapsed() < std::time::Duration::from_secs(60)
    {
        return c;
    }
    let checked_at = chrono::Utc::now().timestamp();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build();
    let check = match client {
        Err(e) => EditorsServerCheck { reachable: false, http_status: None, error: Some(e.to_string()), frame_ancestors: None, probe: false, checked_at },
        Ok(client) => {
            let bridge = client.head(format!("{url}/bridge.html")).send().await;
            match bridge {
                Err(e) => {
                    let why = if e.is_timeout() { "no answer within 5 s".to_string() } else if e.is_connect() { "could not connect".to_string() } else { "request failed".to_string() };
                    EditorsServerCheck { reachable: false, http_status: None, error: Some(why), frame_ancestors: None, probe: false, checked_at }
                }
                Ok(r) => {
                    let status = r.status();
                    let fa = r.headers().get(reqwest::header::CONTENT_SECURITY_POLICY).and_then(|v| v.to_str().ok()).and_then(frame_ancestors);
                    let probe = matches!(client.head(format!("{url}/probe.html")).send().await, Ok(p) if p.status() == reqwest::StatusCode::OK);
                    EditorsServerCheck {
                        reachable: status == reqwest::StatusCode::OK,
                        http_status: Some(status.as_u16()),
                        error: None,
                        frame_ancestors: fa,
                        probe,
                        checked_at,
                    }
                }
            }
        }
    };
    if let Ok(mut g) = EDITORS_CHECK.lock() {
        *g = Some((std::time::Instant::now(), url.to_string(), check.clone()));
    }
    check
}

/// The editors for an administrator: the configuration, and with `on` what
/// Rave's server finds at their address.
pub async fn editors_status(config: &AppConfig) -> EditorsStatus {
    let mut s = editors_state(config);
    if let Some(url) = s.url.clone().filter(|_| s.state == "on") {
        s.server = Some(editors_server_check(&url).await);
    }
    s
}

/// `DATA_DIR/mail-backup.json`, written by `rave-admin mail-backup` (as root)
/// after every copy and when it is switched on or off. Read only for the
/// login it names.
pub const MAIL_BACKUP_FILE: &str = "mail-backup.json";

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct MailBackupStatus {
    /// The hourly copy is switched on.
    pub enabled: bool,
    /// The last copy that worked (Unix seconds) and the messages in it.
    pub last_ok_at: Option<i64>,
    pub messages: Option<u64>,
    /// The last failure since that copy, if any.
    pub last_error: Option<String>,
    pub last_error_at: Option<i64>,
}

#[derive(Deserialize)]
struct MailBackupFile {
    login: String,
    #[serde(flatten)]
    status: MailBackupStatus,
}

/// The mail backup status in `data_dir` for `login`, if the file is there,
/// readable and for that login.
pub fn read_mail_backup(data_dir: &Path, login: &str) -> Option<MailBackupStatus> {
    let path = data_dir.join(MAIL_BACKUP_FILE);
    // A small file written by rave-admin; anything larger is not it.
    if std::fs::metadata(&path).ok()?.len() > 64 * 1024 {
        return None;
    }
    let file: MailBackupFile = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    let login = login.trim();
    (!login.is_empty() && file.login.trim().eq_ignore_ascii_case(login)).then_some(file.status)
}

#[derive(Debug, Serialize)]
pub struct SearchStatus {
    /// Rave reads documents (PDF, Office, OpenDocument, RTF, text) itself.
    pub builtin_text: bool,
    /// How far attachment indexing has come; `None` when nothing reads
    /// attachments.
    pub attachments: Option<db::attachment_index::Progress>,
    /// Files (`FILES_ENABLED`): the user's files and those whose text is
    /// still to be read for the Files search; `None` without Files, without
    /// readers or before the first file.
    pub files_text: Option<crate::search::files::Progress>,
    /// Scanned pages and images are read (the built-in OCR).
    pub ocr: bool,
    /// The same as `ocr` (kept for clients from when Tika could do the OCR).
    pub builtin_ocr: bool,
    /// The built-in OCR's languages (Tesseract codes, `eng+swe`).
    pub ocr_langs: Option<String>,
    /// After the readers changed: messages checked for attachments to
    /// read again, while that runs.
    pub recheck: Option<db::attachment_index::RecheckProgress>,
    /// SERVER_SEARCH: "auto", "always" or "off".
    pub server_search: &'static str,
    /// Rave's own index covers the mailbox (bodies and attachments): with
    /// `auto`, search no longer asks the IMAP server.
    pub index_complete: bool,
}

#[derive(Debug, Serialize)]
pub struct OtherAccountStatus {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub last_ok_at: Option<i64>,
    pub last_error: Option<String>,
    pub last_error_code: Option<String>,
    pub last_error_at: Option<i64>,
    pub fetched_today: u32,
    /// Left at the source, not delivered here (refused, too large).
    pub not_delivered: u32,
    pub last_not_delivered: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SyncStatus {
    /// The live IMAP connection (IDLE on INBOX): "connected", "connecting",
    /// "error" or "off" (no Rave window open and no background watch).
    pub idle: &'static str,
    /// Connected since / failed at (Unix seconds).
    pub idle_since: Option<i64>,
    pub idle_error: Option<String>,
    /// Failing since (Unix seconds): the first failure after the last connection.
    pub idle_failing_since: Option<i64>,
    /// Whether the sync worker is running.
    pub worker_running: bool,
    /// Last sync that finished without error, since the server started.
    pub last_sync: Option<i64>,
    pub last_error: Option<String>,
    pub last_error_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct BackgroundStatus {
    /// BACKGROUND_WATCH is on for this server.
    pub enabled: bool,
    /// The login is kept for watching without an open window.
    pub remembered: bool,
    /// It is being watched now (push, vacation responder or snoozed mail).
    pub watching: bool,
    /// Last time a Rave window was connected (Unix seconds).
    pub last_client: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct PushStatus {
    /// Web Push is set up on the server.
    pub available: bool,
    pub devices: usize,
    /// Last push delivered to one of the devices, since the server started.
    pub last_sent: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct StorageStatus {
    /// The user's SQLite database (with its WAL), in bytes.
    pub database_bytes: u64,
    pub search_index_bytes: u64,
    pub messages_cached: u64,
    pub bodies_cached: u64,
    /// Documents in the search index.
    pub indexed: u64,
    /// Messages indexed so far while a rebuild runs.
    pub rebuild_progress: Option<u64>,
    pub body_cache: BodyCacheStatus,
}

/// The message body cache (`crate::body_cache`).
#[derive(Debug, Serialize)]
pub struct BodyCacheStatus {
    /// BODY_CACHE_DAYS (`None`: every body is kept) and BODY_CACHE_RECENT_OPEN_DAYS.
    pub recent_days: Option<u32>,
    pub open_days: u32,
    #[serde(flatten)]
    pub stats: crate::body_cache::CacheStats,
    /// Disk space a full VACUUM needs while it runs (with auto_vacuum "none").
    pub reclaim_needs_bytes: u64,
    /// The last (or running) reclaim since the server started.
    pub reclaim: Option<crate::body_cache::ReclaimState>,
}

/// Total size of the files under `path` (0 when it does not exist).
fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    std::fs::read_dir(path)
        .map(|entries| entries.flatten().map(|e| dir_size(&e.path())).sum())
        .unwrap_or(0)
}

/// The live IMAP connection (IDLE on INBOX) of a user: what
/// `GET /api/status/connection` answers, and part of `GET /api/status`.
#[derive(Debug, Serialize)]
pub struct ConnectionStatus {
    /// "connected", "connecting", "error" or "off".
    pub idle: &'static str,
    /// Connected since / failed at (Unix seconds).
    pub since: Option<i64>,
    pub error: Option<String>,
    /// Failing since (Unix seconds): the first failure after the last connection.
    pub failing_since: Option<i64>,
}

fn connection_of(user: &str) -> ConnectionStatus {
    let (idle, since, error, failing_since) = match crate::realtime::idle::idle_state(user) {
        Some(IdleState::Connected { since }) => ("connected", Some(since), None, None),
        Some(IdleState::Connecting) => ("connecting", None, None, None),
        Some(IdleState::Failed { at, since, error }) => ("error", Some(at), Some(error), Some(since)),
        None => ("off", None, None, None),
    };
    ConnectionStatus { idle, since, error, failing_since }
}

/// `GET /api/status/connection`: only the mail connection's state, cheap
/// enough for the mail view to ask now and then (the full status counts
/// storage on disk).
pub async fn get_connection(Extension(session): Extension<SessionState>) -> Response {
    Json(connection_of(&session.user_hash)).into_response()
}

/// `GET /api/status/sync-problems`: calendar, contacts and tasks syncs that
/// keep failing or need a new sign-in, for the warnings in their views.
pub async fn get_sync_problems(Extension(session): Extension<SessionState>, services: crate::routes::AppServices) -> Result<Response, AppError> {
    let now = chrono::Utc::now().timestamp();
    let problems = crate::db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| crate::db::sync_problems::problems(c, now))
        .await
        .map_err(AppError::from)?;
    Ok(Json(serde_json::json!({ "problems": problems })).into_response())
}

/// `GET /api/status`; `?time_zone=` (the browser's IANA zone) sets the day
/// the connected accounts' "fetched today" counts.
pub async fn get_status(
    Extension(session): Extension<SessionState>,
    services: crate::routes::AppServices,
    axum::extract::Query(zone): axum::extract::Query<crate::routes::fetch_accounts::ZoneQuery>,
) -> Result<Response, AppError> {
    let crate::routes::AppServices { config, db_pool_manager, sync_worker_manager, search_engine, fetch, server_db, .. } = services;
    let user = session.user_hash.clone();
    let files = crate::routes::files::status_usage(&config, &server_db, &db_pool_manager, &user).await;
    let other_accounts = match fetch {
        Some(_) => Some(
            crate::routes::fetch_accounts::list_views(&db_pool_manager, &user, zone.time_zone)
                .await
                .map_err(AppError::InternalError)?
                .into_iter()
                .map(|a| OtherAccountStatus {
                    id: a.id,
                    name: a.name,
                    enabled: a.enabled,
                    last_ok_at: a.last_ok_at,
                    last_error: a.last_error,
                    last_error_code: a.last_error_code,
                    last_error_at: a.last_error_at,
                    fetched_today: a.fetched_today,
                    not_delivered: a.not_delivered,
                    last_not_delivered: a.last_not_delivered,
                })
                .collect(),
        ),
        None => None,
    };

    let connection = connection_of(&user);
    let (idle, idle_since, idle_error, idle_failing_since) = (connection.idle, connection.since, connection.error, connection.failing_since);
    let sync = crate::realtime::worker::sync_state(&user);
    let watch = crate::realtime::background::global().and_then(|w| w.status(&user));
    let push = crate::web_push::global();

    let uh = user.clone();
    let (devices, (messages_cached, bodies_cached), cache_stats, vacuum) = db::pool::with_user_db(&db_pool_manager, &user, move |c| {
        crate::folder_kind::load_flags(&uh, c);
        Ok((
            db::push::count_subscriptions(c)?,
            db::messages::cache_counts(c)?,
            crate::body_cache::stats(c)?,
            crate::body_cache::vacuum_estimate(c)?,
        ))
    })
    .await
    .map_err(|e: db::DbError| AppError::InternalError(e.to_string()))?;
    let policy = crate::body_cache::policy();

    let user_dir = Path::new(&config.data_dir).join(&user);
    let (database_bytes, search_index_bytes) = {
        let dir = user_dir.clone();
        tokio::task::spawn_blocking(move || {
            let db: u64 = ["db.sqlite", "db.sqlite-wal", "db.sqlite-shm"]
                .iter()
                .map(|f| dir_size(&dir.join(f)))
                .sum();
            (db, dir_size(&dir.join("tantivy")))
        })
        .await
        .unwrap_or((0, 0))
    };
    let indexed = search_engine.open_user_index(&user).map(|ix| ix.num_docs()).unwrap_or(0);

    let extractor = crate::search::extract::global();
    let (attachments, recheck) = match extractor {
        Some(_) => {
            let uh = user.clone();
            let (progress, recheck) = db::pool::with_user_db(&db_pool_manager, &user, move |c| {
                crate::folder_kind::load_flags(&uh, c);
                Ok((db::attachment_index::progress(c)?, db::attachment_index::recheck_progress(c)?))
            })
            .await
            .map_err(AppError::InternalError)?;
            (Some(progress), recheck)
        }
        None => (None, None),
    };
    let files_text = match extractor {
        Some(_) if config.files_enabled => crate::files::text::progress(&search_engine, &user).await,
        _ => None,
    };
    let search = SearchStatus {
        builtin_text: extractor.is_some_and(|x| x.builtin.is_some()),
        attachments,
        files_text,
        ocr: extractor.is_some_and(|x| x.ocr_on()),
        builtin_ocr: extractor.is_some_and(|x| x.ocr.is_some()),
        ocr_langs: extractor.and_then(|x| x.ocr.as_ref()).map(|o| o.langs()),
        recheck,
        server_search: match config.server_search_mode() {
            crate::config::ServerSearchMode::Auto => "auto",
            crate::config::ServerSearchMode::Always => "always",
            crate::config::ServerSearchMode::Off => "off",
        },
        index_complete: crate::search::mail::rave_index_complete(&db_pool_manager, &user).await,
    };

    let mail_backup = {
        let (dir, login) = (std::path::PathBuf::from(&config.data_dir), session.email.clone());
        tokio::task::spawn_blocking(move || read_mail_backup(&dir, &login)).await.unwrap_or(None)
    };

    // Administrators: named in RAVE_ADMINS (or the first-run administrator)
    // and signed in to the configured mail server.
    let admin = config.is_admin(&session.email) && config.is_configured_server(&session.imap_host, session.imap_port, session.imap_tls);
    let sign_in = admin.then(|| crate::fetch::oauth::sign_in_setup(&config));
    let editors = if admin { Some(editors_status(&config).await) } else { None };
    let public_links = admin.then(|| public_links_state(&config));

    let status = StatusResponse {
        files,
        version: env!("CARGO_PKG_VERSION"),
        sync: SyncStatus {
            idle,
            idle_since,
            idle_error,
            idle_failing_since,
            worker_running: sync_worker_manager.is_running(&user),
            last_sync: sync.last_ok,
            last_error_at: sync.last_error.as_ref().map(|(at, _)| *at),
            last_error: sync.last_error.map(|(_, e)| e),
        },
        background: BackgroundStatus {
            enabled: config.background_watch && crate::realtime::background::global().is_some(),
            remembered: watch.is_some(),
            watching: watch.is_some_and(|w| w.watching),
            last_client: watch.map(|w| w.last_seen as i64),
        },
        push: PushStatus {
            available: push.is_some(),
            devices,
            last_sent: push.and_then(|p| p.last_sent(&user)),
        },
        storage: StorageStatus {
            database_bytes,
            search_index_bytes,
            messages_cached,
            bodies_cached,
            indexed,
            rebuild_progress: crate::search::rebuild::progress(&user),
            body_cache: BodyCacheStatus {
                recent_days: policy.recent_days,
                open_days: policy.open_days,
                reclaim_needs_bytes: if cache_stats.auto_vacuum == "incremental" { 0 } else { vacuum.needs_bytes },
                stats: cache_stats,
                reclaim: crate::body_cache::reclaim_state(&user),
            },
        },
        other_accounts,
        search,
        mail_backup,
        sign_in,
        editors,
        public_links,
    };
    Ok(Json(status).into_response())
}

/// `POST /api/search/rebuild`: clear the user's search index and index the
/// messages again, in the background (`search::rebuild`). 409 while one is running.
pub async fn rebuild_search_index(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(search_engine): Extension<Arc<SearchEngine>>,
) -> Response {
    if crate::search::rebuild::start(search_engine, db_pool_manager, session.user_hash.clone(), true) {
        (axum::http::StatusCode::ACCEPTED, Json(serde_json::json!({ "status": "started" }))).into_response()
    } else {
        (axum::http::StatusCode::CONFLICT, Json(serde_json::json!({ "status": "running" }))).into_response()
    }
}

/// `POST /api/status/reclaim`: give the free space in the user's database
/// back to the disk, in the background. 202 with the expected savings; 409
/// while one runs; 503 when the disk has no room for the one-time VACUUM.
pub async fn reclaim_space(
    Extension(session): Extension<SessionState>,
    Extension(config): Extension<Arc<AppConfig>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    use crate::body_cache::ReclaimRefused;
    match crate::body_cache::reclaim(db_pool_manager, config.data_dir.clone(), session.user_hash.clone()).await {
        Ok(estimate) => Ok((
            axum::http::StatusCode::ACCEPTED,
            Json(serde_json::json!({ "status": "started", "reclaimable_bytes": estimate.free_bytes_in_file })),
        )
            .into_response()),
        Err(ReclaimRefused::Running) => Ok((axum::http::StatusCode::CONFLICT, Json(serde_json::json!({ "status": "running" }))).into_response()),
        Err(ReclaimRefused::NoRoom(e)) => Err(AppError::ServiceUnavailable(e)),
    }
}


/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post};

    Routes::new()
        .route("/status", get(get_status))
        .route("/status/connection", get(get_connection))
        .route("/status/sync-problems", get(get_sync_problems))
        .route("/search/rebuild", post(rebuild_search_index))
        .route("/status/reclaim", post(reclaim_space))
        .authed()
}

#[cfg(test)]
mod mail_backup_tests {
    use super::*;

    fn write(dir: &Path, body: &str) {
        std::fs::write(dir.join(MAIL_BACKUP_FILE), body).unwrap();
    }

    #[test]
    fn only_for_the_login_it_names() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_mail_backup(dir.path(), "anna@own.example"), None);
        write(
            dir.path(),
            r#"{"login":"Anna@Own.example","enabled":true,"last_ok_at":1700000000,"messages":1234,"last_error":"no answer","last_error_at":1700003600,"extra":1}"#,
        );
        let s = read_mail_backup(dir.path(), "anna@own.example").unwrap();
        assert_eq!(
            s,
            MailBackupStatus {
                enabled: true,
                last_ok_at: Some(1_700_000_000),
                messages: Some(1234),
                last_error: Some("no answer".into()),
                last_error_at: Some(1_700_003_600),
            }
        );
        assert_eq!(read_mail_backup(dir.path(), "bob@own.example"), None);
        assert_eq!(read_mail_backup(dir.path(), ""), None);
    }

    #[test]
    fn editors_state_says_what_is_set() {
        let mut config = AppConfig::test_defaults();
        assert_eq!(super::editors_state(&config).state, "off");
        config.office_editor_url = Some("https://office.example.com/".into());
        let s = super::editors_state(&config);
        assert_eq!((s.state, s.url.as_deref()), ("no_files", Some("https://office.example.com/")));
        config.files_enabled = true;
        let s = super::editors_state(&config);
        assert_eq!((s.state, s.url.as_deref(), s.origin.as_deref()), ("on", Some("https://office.example.com"), Some("https://office.example.com")));
        config.office_editor_url = Some("ftp://office.example.com".into());
        assert_eq!(super::editors_state(&config).state, "refused");
        // Refused at start (Rave's own origin): dropped, the reason kept.
        config.office_editor_url = None;
        config.office_editor_refused = Some("OFFICE_EDITOR_URL is on Rave's own origin");
        let s = super::editors_state(&config);
        assert_eq!((s.state, s.url, s.refused), ("refused", None, Some("OFFICE_EDITOR_URL is on Rave's own origin")));
    }

    #[test]
    fn public_links_state_says_where_the_links_point() {
        let mut config = AppConfig::test_defaults();
        assert_eq!(super::public_links_state(&config), super::PublicLinksStatus { url: None, local: false, external_url: None, external_local: false });
        config.webauthn_rp_origin = Some("http://nas.lan:3011".into());
        config.files_enabled = true;
        let s = super::public_links_state(&config);
        assert_eq!((s.url.as_deref(), s.local, s.external_url.as_deref(), s.external_local), (Some("http://nas.lan:3011"), true, Some("http://nas.lan:3011"), true));
        config.files_external_url = Some("https://files.example.com".into());
        let s = super::public_links_state(&config);
        assert_eq!((s.local, s.external_url.as_deref(), s.external_local), (true, Some("https://files.example.com"), false));
    }

    #[test]
    fn frame_ancestors_of_a_policy() {
        let csp = "default-src 'self'; script-src 'self'; frame-ancestors  https://mail.example.com http://10.0.0.5:3011";
        assert_eq!(super::frame_ancestors(csp).as_deref(), Some("https://mail.example.com http://10.0.0.5:3011"));
        assert_eq!(super::frame_ancestors("frame-ancestors 'self' https://a.example.com; base-uri 'none'").as_deref(), Some("'self' https://a.example.com"));
        assert_eq!(super::frame_ancestors("default-src 'self'"), None);
        assert_eq!(super::frame_ancestors("frame-ancestorsx a"), None);
    }

    #[test]
    fn nothing_yet_and_broken_files() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), r#"{"login":"anna@own.example","enabled":true,"last_ok_at":null,"messages":null,"last_error":null,"last_error_at":null}"#);
        let s = read_mail_backup(dir.path(), "anna@own.example").unwrap();
        assert!(s.enabled && s.last_ok_at.is_none() && s.last_error.is_none());
        write(dir.path(), "not json");
        assert_eq!(read_mail_backup(dir.path(), "anna@own.example"), None);
        write(dir.path(), &format!(r#"{{"login":"anna@own.example","enabled":true,"last_error":"{}"}}"#, "x".repeat(70_000)));
        assert_eq!(read_mail_backup(dir.path(), "anna@own.example"), None);
    }
}
