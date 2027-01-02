//! Translating a message in the reading pane (see `crate::translate`).
//!
//! - `GET /api/translate`: the engine and the language pairs it has
//!   (English is the pivot: the browser goes through it for other pairs).
//! - `GET /api/translate/models/{from}/{to}`: Bergamot: a pair's files.
//! - `GET /api/translate/files/{sha256}`: Bergamot: one file, the engine's or
//!   a model's, fetched from Mozilla and checked first when it is not kept
//!   yet. Its name is its hash, so the browser keeps it for good.
//! - `POST /api/translate/text`: LibreTranslate: `{ from, to, format, texts }`
//!   → `{ texts }`. The texts are passed on, never kept or logged.
//! - `GET /api/admin/translate`, `DELETE /api/admin/translate/cache`:
//!   the engine and the models kept, and removing them (administrators).
//!
//! Translation off (`TRANSLATE_ENABLED=false`), or a route of the other
//! engine: 404 `TRANSLATE_DISABLED`.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use crate::config::AppConfig;
use crate::error::{AppError, codes};
use crate::translate::libre::{Format, Libre, LibreError};
use crate::translate::models::{ModelsError, Models, is_language};
use crate::translate::{Engine, engine};

/// Most blocks in one request (the browser sends a long message in batches).
pub const MAX_TEXTS: usize = 100;
/// Most characters in one request, all blocks together.
pub const MAX_CHARS: usize = 50_000;

/// A language pair.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct LanguagePair {
    pub from: String,
    pub to: String,
}

/// What translates here and which pairs it has.
#[derive(Debug, Serialize)]
pub struct TranslateInfo {
    pub engine: Engine,
    pub pairs: Vec<LanguagePair>,
    /// Bergamot: the engine's file (`GET /api/translate/files/{sha256}`);
    /// None when Mozilla no longer lists the build the web app's glue was
    /// made for (no pairs are offered then).
    pub engine_file: Option<String>,
    /// Its bytes, for the download's progress.
    pub engine_size: Option<u64>,
}

/// One file of a pair, for the engine: its kind and name decide how it is loaded.
#[derive(Debug, Serialize)]
pub struct ModelFile {
    pub file_type: String,
    pub name: String,
    pub sha256: String,
    /// Bytes, as served.
    pub size: u64,
}

#[derive(Debug, Serialize)]
pub struct ModelFiles {
    pub files: Vec<ModelFile>,
}

#[derive(Debug, Deserialize)]
pub struct TranslateText {
    pub from: String,
    pub to: String,
    pub format: Format,
    pub texts: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct TranslatedText {
    pub texts: Vec<String>,
}

fn disabled() -> AppError {
    AppError::NotFound("Translation is not available on this server".into()).with_code(codes::TRANSLATE_DISABLED)
}

fn no_model() -> AppError {
    AppError::NotFound("No language model for this pair".into()).with_code(codes::TRANSLATE_NO_MODEL)
}

fn unavailable(detail: &str, message: String) -> AppError {
    AppError::Status { status: StatusCode::BAD_GATEWAY, code: "BAD_GATEWAY", message }
        .with_code(codes::TRANSLATE_UNAVAILABLE)
        .with_detail(detail)
}

fn models_error(e: ModelsError) -> AppError {
    match e {
        ModelsError::NotListed => no_model(),
        ModelsError::Unavailable(_) | ModelsError::Refused => unavailable("download", e.to_string()),
        ModelsError::Integrity => unavailable("integrity", e.to_string()),
        ModelsError::TooLarge => unavailable("too_large", e.to_string()),
        ModelsError::Io(m) => AppError::InternalError(format!("Translation models: {m}")),
    }
}

fn libre_error(e: LibreError) -> AppError {
    match e {
        LibreError::Unsupported => no_model(),
        other => unavailable("server", other.to_string()),
    }
}

fn bergamot(config: &AppConfig) -> Result<Arc<Models>, AppError> {
    if engine(config) != Some(Engine::Bergamot) {
        return Err(disabled());
    }
    Models::for_config(config).map_err(AppError::InternalError)
}

fn libretranslate(config: &AppConfig) -> Result<Arc<Libre>, AppError> {
    if engine(config) != Some(Engine::Libretranslate) {
        return Err(disabled());
    }
    Libre::for_config(config).map_err(libre_error)
}

/// `GET /api/translate`
pub async fn info(Extension(config): Extension<Arc<AppConfig>>) -> Result<Json<TranslateInfo>, AppError> {
    match engine(&config) {
        None => Err(disabled()),
        Some(Engine::Bergamot) => {
            let registry = bergamot(&config)?.registry().await.map_err(|e| unavailable("registry", e.to_string()))?;
            let engine_file = registry.engine.as_ref().map(|f| f.decompressed_sha256.clone());
            let engine_size = registry.engine.as_ref().map(|f| f.decompressed_size);
            // Without the engine no pair can be translated.
            let pairs = if engine_file.is_some() {
                registry.pairs.iter().map(|p| LanguagePair { from: p.from.clone(), to: p.to.clone() }).collect()
            } else {
                Vec::new()
            };
            Ok(Json(TranslateInfo { engine: Engine::Bergamot, pairs, engine_file, engine_size }))
        }
        Some(Engine::Libretranslate) => {
            let pairs = libretranslate(&config)?.pairs().await.map_err(libre_error)?;
            Ok(Json(TranslateInfo {
                engine: Engine::Libretranslate,
                pairs: pairs.into_iter().map(|(from, to)| LanguagePair { from, to }).collect(),
                engine_file: None,
                engine_size: None,
            }))
        }
    }
}

/// `GET /api/translate/models/{from}/{to}`
pub async fn model_files(
    Extension(config): Extension<Arc<AppConfig>>,
    Path((from, to)): Path<(String, String)>,
) -> Result<Json<ModelFiles>, AppError> {
    let models = bergamot(&config)?;
    if !is_language(&from) || !is_language(&to) {
        return Err(no_model());
    }
    let registry = models.registry().await.map_err(|e| unavailable("registry", e.to_string()))?;
    let pair = registry.pair(&from, &to).ok_or_else(no_model)?;
    Ok(Json(ModelFiles {
        files: pair
            .files
            .iter()
            .map(|f| ModelFile { file_type: f.file_type.clone(), name: f.name.clone(), sha256: f.decompressed_sha256.clone(), size: f.decompressed_size })
            .collect(),
    }))
}

/// `GET /api/translate/files/{sha256}`
pub async fn file(Extension(config): Extension<Arc<AppConfig>>, Path(sha256): Path<String>) -> Result<Response, AppError> {
    let models = bergamot(&config)?;
    let (path, file) = models.file(&sha256).await.map_err(models_error)?;
    let f = tokio::fs::File::open(&path).await.map_err(|e| AppError::InternalError(format!("Translation model file: {e}")))?;
    // Streamed in pieces: a model is tens of MB.
    let stream = futures::stream::unfold(f, |mut f| async move {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 256 * 1024];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(axum::body::Bytes::from(buf)), f))
            }
            Err(e) => Some((Err(e), f)),
        }
    });
    let kind = if file.file_type == "wasm" { "application/wasm" } else { "application/octet-stream" };
    let mut res = Body::from_stream(stream).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(file.decompressed_size));
    // The name is the file's hash: it never changes. Private: only for the signed in.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable"));
    Ok(res)
}

/// `POST /api/translate/text`
pub async fn text(Extension(config): Extension<Arc<AppConfig>>, Json(req): Json<TranslateText>) -> Result<Json<TranslatedText>, AppError> {
    let libre = libretranslate(&config)?;
    if !is_language(&req.from) || !is_language(&req.to) {
        return Err(no_model());
    }
    if req.texts.len() > MAX_TEXTS || req.texts.iter().map(|t| t.chars().count()).sum::<usize>() > MAX_CHARS {
        return Err(AppError::BadRequest(format!("At most {MAX_TEXTS} texts and {MAX_CHARS} characters at once")));
    }
    let texts = libre.translate(&req.from, &req.to, req.format, &req.texts).await.map_err(libre_error)?;
    Ok(Json(TranslatedText { texts }))
}

/// The engine and the models kept, for administrators.
#[derive(Debug, Serialize)]
pub struct TranslateAdmin {
    /// None: translation is off.
    pub engine: Option<Engine>,
    /// Bergamot: the files kept and their bytes, and the limit (`TRANSLATE_CACHE_MB`).
    pub cache_files: u64,
    pub cache_bytes: u64,
    pub cache_limit: u64,
    /// LibreTranslate: its address (`scheme://host[:port]`).
    pub server: Option<String>,
}

/// `GET /api/admin/translate`
pub async fn admin_info(Extension(config): Extension<Arc<AppConfig>>) -> Result<Json<TranslateAdmin>, AppError> {
    let engine = engine(&config);
    let models = Models::for_config(&config).map_err(AppError::InternalError)?;
    // Models kept from before a switch to LibreTranslate still count (and can be cleared).
    let usage = models.usage().await;
    let server = (engine == Some(Engine::Libretranslate))
        .then(|| config.translate_url.as_deref().and_then(|u| url::Url::parse(u.trim()).ok()).map(|u| rave_core::http::url_display(&u)))
        .flatten();
    Ok(Json(TranslateAdmin { engine, cache_files: usage.files, cache_bytes: usage.bytes, cache_limit: models.cap(), server }))
}

/// `DELETE /api/admin/translate/cache`
pub async fn admin_clear(Extension(config): Extension<Arc<AppConfig>>) -> Result<Response, AppError> {
    Models::for_config(&config).map_err(AppError::InternalError)?.clear().await.map_err(models_error)?;
    Ok(Json(serde_json::json!({ "ok": true })).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post};

    Routes::new()
        .route("/translate", get(info))
        .route("/translate/models/{from}/{to}", get(model_files))
        .route("/translate/files/{sha256}", get(file))
        .route("/translate/text", post(text))
        .demo(Method::POST, Demo::Search)
        .authed()
}

/// The administrators' routes (nested below `/admin` by `admin::routes`).
pub(crate) fn admin_routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{delete, get};

    Routes::new()
        .route("/translate", get(admin_info))
        .demo_hidden()
        .route("/translate/cache", delete(admin_clear))
        .demo_hidden()
}
