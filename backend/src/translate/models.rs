//! Mozilla's language models for Bergamot, fetched on first use, checked and
//! kept on disk for the browsers.
//!
//! The source is the one Firefox uses: Mozilla's Remote Settings, the
//! collections `translations-models-v2` (one record per file of a language
//! pair: the model, its shortlist and vocabulary) and `translations-wasm-v2`
//! (the engine), at <https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/>,
//! with the files on <https://firefox-settings-attachments.cdn.mozilla.net/>.
//! The models are Mozilla's, trained with <https://github.com/mozilla/translations>
//! and distributed under the Mozilla Public License 2.0, as is the engine.
//!
//! - Only those two hosts, over https, through the guarded client
//!   (`net_guard::guarded_client`: no proxy, no private addresses) with no
//!   redirects.
//! - The files are zstd compressed. Each is checked against the record's
//!   hashes, compressed and uncompressed, and its sizes; a file that does not
//!   match is not kept.
//! - Kept under `DATA_DIR/translate/files/<sha256>` (the uncompressed file),
//!   at most `TRANSLATE_CACHE_MB` in all, the least recently used removed
//!   first. The registry is kept beside them (`registry.json`) for a day, and
//!   used longer when Mozilla cannot be reached.
//! - Language pairs: the model files of the highest version of the major
//!   version the engine reads ([`MODEL_MAJOR`]); records for Firefox Nightly
//!   only (a filter on `env.channel`) are left out. English is the pivot: the
//!   browser translates zh → sv as zh → en → sv, so only pairs with English
//!   exist.
//! - The engine: the build the web app's glue was made for
//!   (`frontend/public/translate/bergamot-translator.js`), by its hash
//!   ([`ENGINE_SHA256`]); a newer build Mozilla publishes is not used until
//!   the glue is updated with it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::AppConfig;

/// Remote Settings' collections (Firefox's source of the models).
pub const MOZILLA_COLLECTIONS: &str = "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/";
/// Where Remote Settings keeps the files.
pub const MOZILLA_ATTACHMENTS: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";
/// The collection of the language models.
pub const MODELS_COLLECTION: &str = "translations-models-v2";
/// The collection of the engine.
pub const ENGINE_COLLECTION: &str = "translations-wasm-v2";
/// The major version of the models the engine reads (Firefox's
/// `LANGUAGE_MODEL_MAJOR_VERSION_MIN` and `_MAX`).
pub const MODEL_MAJOR: u32 = 3;
/// The major version of the engine's records (Firefox's `BERGAMOT_MAJOR_VERSION`).
pub const ENGINE_MAJOR: u32 = 4;
/// The uncompressed engine (bergamot-translator v0.6.0) the web app's glue
/// was built with.
pub const ENGINE_SHA256: &str = "f38ef807636a7c994afedaab7ff8ffe0d590d21897f05139f747b80fd7bbe926";

/// How long the registry is used before it is read again.
const REGISTRY_TTL: Duration = Duration::from_secs(24 * 3600);
/// After a failed read, how long before the next try (the old copy meanwhile).
const REGISTRY_RETRY: Duration = Duration::from_secs(10 * 60);
/// A registry larger than this is refused (today's is about 270 KB).
const MAX_REGISTRY_BYTES: usize = 8 * 1024 * 1024;
/// A file larger than this is refused, whatever its record says (the
/// largest model today is 60 MB uncompressed).
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for the next bytes.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest one download may take.
const FILE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Where the registry and the files come from.
#[derive(Debug, Clone)]
pub struct Sources {
    collections: url::Url,
    attachments: url::Url,
    /// The hosts that may be contacted.
    hosts: Vec<String>,
    https_only: bool,
    engine_sha256: String,
}

impl Sources {
    /// Mozilla's.
    pub fn mozilla() -> Self {
        Sources {
            collections: url::Url::parse(MOZILLA_COLLECTIONS).expect("collections URL"),
            attachments: url::Url::parse(MOZILLA_ATTACHMENTS).expect("attachments URL"),
            hosts: vec!["firefox.settings.services.mozilla.com".into(), "firefox-settings-attachments.cdn.mozilla.net".into()],
            https_only: true,
            engine_sha256: ENGINE_SHA256.into(),
        }
    }

    /// A fake server on this machine (`http://127.0.0.1:<port>`) in tests,
    /// with the engine of that hash.
    #[cfg(test)]
    pub fn local(base: &str, engine_sha256: &str) -> Self {
        let host = url::Url::parse(base).unwrap().host_str().unwrap().to_string();
        Sources {
            collections: url::Url::parse(&format!("{base}/v1/buckets/main/collections/")).unwrap(),
            attachments: url::Url::parse(&format!("{base}/attachments/")).unwrap(),
            hosts: vec![host],
            https_only: false,
            engine_sha256: engine_sha256.into(),
        }
    }

    /// A URL of these sources may be fetched: an allowed host, https unless
    /// this is a test's server.
    fn check(&self, url: &url::Url) -> Result<(), ModelsError> {
        let scheme_ok = url.scheme() == "https" || (!self.https_only && url.scheme() == "http");
        let host_ok = url.host_str().is_some_and(|h| self.hosts.iter().any(|a| a.eq_ignore_ascii_case(h)));
        if scheme_ok && host_ok && url.username().is_empty() && url.password().is_none() {
            Ok(())
        } else {
            Err(ModelsError::Refused)
        }
    }
}

/// Why a file or the registry is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelsError {
    /// No such file in the registry (or no such pair).
    NotListed,
    /// A URL outside the allowed hosts (a record pointing elsewhere).
    Refused,
    /// Mozilla could not be reached or answered with an error.
    Unavailable(String),
    /// The file did not match its record's hashes or sizes.
    Integrity,
    /// The file is larger than the cache may hold (`TRANSLATE_CACHE_MB`).
    TooLarge,
    /// Writing or reading the cache failed.
    Io(String),
}

impl std::fmt::Display for ModelsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModelsError::NotListed => write!(f, "not in the registry"),
            ModelsError::Refused => write!(f, "address not allowed"),
            ModelsError::Unavailable(e) => write!(f, "Mozilla's server: {e}"),
            ModelsError::Integrity => write!(f, "file does not match its published hash"),
            ModelsError::TooLarge => write!(f, "file larger than TRANSLATE_CACHE_MB"),
            ModelsError::Io(e) => write!(f, "cache: {e}"),
        }
    }
}

/// One file as the registry lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    /// model, lex, vocab, srcvocab or trgvocab; `wasm` for the engine.
    pub file_type: String,
    /// The file's name (`model.sven.intgemm.alphas.bin`): the engine's
    /// settings depend on it.
    pub name: String,
    /// Its place below the attachments' address.
    pub location: String,
    /// Compressed, as downloaded.
    pub size: u64,
    pub sha256: String,
    /// Uncompressed, as kept and served.
    pub decompressed_size: u64,
    pub decompressed_sha256: String,
}

/// A language pair with its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    pub from: String,
    pub to: String,
    pub files: Vec<FileRef>,
}

/// What the registry offers: the engine and the language pairs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registry {
    /// When it was read from Mozilla (seconds since 1970).
    pub fetched_at: u64,
    /// The engine the glue was made for; None when Mozilla no longer lists it.
    pub engine: Option<FileRef>,
    pub pairs: Vec<Pair>,
}

#[derive(Deserialize)]
struct Records {
    #[serde(default)]
    data: Vec<Record>,
}

#[derive(Deserialize)]
struct Record {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default, rename = "fileType")]
    file_type: String,
    #[serde(default, rename = "sourceLanguage")]
    source_language: String,
    #[serde(default, rename = "targetLanguage")]
    target_language: String,
    #[serde(default)]
    architecture: String,
    #[serde(default)]
    filter_expression: String,
    attachment: Option<Attachment>,
    #[serde(default, rename = "decompressedHash")]
    decompressed_hash: String,
    #[serde(default, rename = "decompressedSize")]
    decompressed_size: u64,
}

#[derive(Deserialize)]
struct Attachment {
    #[serde(default)]
    hash: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    location: String,
}

const FILE_TYPES: &[&str] = &["model", "lex", "vocab", "srcvocab", "trgvocab"];

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A place below the attachments' address: no way up or out.
fn is_location(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 512
        && !s.starts_with('/')
        && !s.split('/').any(|p| p.is_empty() || p == "." || p == "..")
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/'))
}

/// A language code as Mozilla writes it (`sv`, `zh-Hans`).
pub fn is_language(s: &str) -> bool {
    let (base, script) = s.split_once('-').map_or((s, None), |(a, b)| (a, Some(b)));
    (2..=3).contains(&base.len())
        && base.bytes().all(|b| b.is_ascii_lowercase())
        && script.is_none_or(|t| (2..=4).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// `3.1` as (3, 1); None for a pre-release (`3.0a1`) or anything else.
fn version(v: &str) -> Option<(u32, u32)> {
    let (major, minor) = v.split_once('.').unwrap_or((v, "0"));
    Some((major.parse().ok()?, minor.parse().ok()?))
}

impl Record {
    fn file(&self, file_type: &str) -> Option<FileRef> {
        let a = self.attachment.as_ref()?;
        let ok = is_sha256(&a.hash)
            && is_sha256(&self.decompressed_hash)
            && is_location(&a.location)
            && a.size > 0
            && a.size <= MAX_FILE_BYTES
            && self.decompressed_size > 0
            && self.decompressed_size <= MAX_FILE_BYTES
            && self.name.len() <= 200;
        ok.then(|| FileRef {
            file_type: file_type.to_string(),
            name: self.name.clone(),
            location: a.location.clone(),
            size: a.size,
            sha256: a.hash.clone(),
            decompressed_size: self.decompressed_size,
            decompressed_sha256: self.decompressed_hash.clone(),
        })
    }

    /// Records Firefox gives only to its Nightly builds.
    fn nightly_only(&self) -> bool {
        self.filter_expression.contains("env.channel")
    }
}

impl Registry {
    /// The registry from the two collections' records (`GET …/records`).
    pub fn from_records(models: &[u8], engine: &[u8], engine_sha256: &str, fetched_at: u64) -> Result<Self, String> {
        let models: Records = serde_json::from_slice(models).map_err(|e| format!("models: {e}"))?;
        let engines: Records = serde_json::from_slice(engine).map_err(|e| format!("engine: {e}"))?;

        // (from, to, version, architecture) → files by type.
        type Key = (String, String, (u32, u32), String);
        let mut groups: HashMap<Key, HashMap<String, FileRef>> = HashMap::new();
        for r in &models.data {
            let Some(v) = version(&r.version) else { continue };
            if v.0 != MODEL_MAJOR
                || r.nightly_only()
                || !FILE_TYPES.contains(&r.file_type.as_str())
                || !is_language(&r.source_language)
                || !is_language(&r.target_language)
                || r.source_language == r.target_language
            {
                continue;
            }
            let Some(file) = r.file(&r.file_type) else { continue };
            groups
                .entry((r.source_language.clone(), r.target_language.clone(), v, r.architecture.clone()))
                .or_default()
                .insert(r.file_type.clone(), file);
        }

        // Per pair, the complete set of the highest version (the smaller on a tie).
        type Best = ((u32, u32), u64, Vec<FileRef>);
        let mut best: HashMap<(String, String), Best> = HashMap::new();
        for ((from, to, v, _arch), files) in groups {
            let vocab = files.contains_key("vocab") || (files.contains_key("srcvocab") && files.contains_key("trgvocab"));
            if !files.contains_key("model") || !vocab {
                continue;
            }
            let mut list: Vec<FileRef> = FILE_TYPES
                .iter()
                .filter(|t| !(files.contains_key("vocab") && (**t == "srcvocab" || **t == "trgvocab")))
                .filter_map(|t| files.get(*t).cloned())
                .collect();
            list.sort_by_key(|f| FILE_TYPES.iter().position(|t| *t == f.file_type));
            let size: u64 = list.iter().map(|f| f.decompressed_size).sum();
            let better = match best.get(&(from.clone(), to.clone())) {
                None => true,
                Some((bv, bsize, _)) => v > *bv || (v == *bv && size < *bsize),
            };
            if better {
                best.insert((from, to), (v, size, list));
            }
        }
        let mut pairs: Vec<Pair> = best.into_iter().map(|((from, to), (_, _, files))| Pair { from, to, files }).collect();
        pairs.sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));

        let engine = engines
            .data
            .iter()
            .filter(|r| r.name == "bergamot-translator" && version(&r.version).is_some_and(|v| v.0 == ENGINE_MAJOR))
            .filter(|r| r.decompressed_hash == engine_sha256)
            .find_map(|r| r.file("wasm"));
        Ok(Registry { fetched_at, engine, pairs })
    }

    pub fn pair(&self, from: &str, to: &str) -> Option<&Pair> {
        self.pairs.iter().find(|p| p.from == from && p.to == to)
    }

    /// A file of the registry by its uncompressed hash.
    pub fn file(&self, sha256: &str) -> Option<&FileRef> {
        self.engine
            .iter()
            .chain(self.pairs.iter().flat_map(|p| p.files.iter()))
            .find(|f| f.decompressed_sha256 == sha256)
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What the cache holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub files: u64,
    pub bytes: u64,
}

/// The registry in memory, with when it was last tried.
struct Cached {
    registry: Option<Arc<Registry>>,
    tried: Option<std::time::Instant>,
}

/// The models' cache of one data directory.
pub struct Models {
    dir: PathBuf,
    cap: u64,
    sources: Sources,
    http: reqwest::Client,
    registry: tokio::sync::Mutex<Cached>,
    /// One download per file at a time.
    downloads: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Models {
    /// The cache in `dir`, at most `cap` bytes, from `sources`.
    pub fn new(dir: PathBuf, cap: u64, sources: Sources) -> Result<Self, String> {
        let http = crate::net_guard::guarded_client()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .user_agent(format!("Rave/{}", rave_core::version::server()))
            .build()
            .map_err(|e| format!("translation models' HTTP client: {e}"))?;
        Ok(Models {
            dir,
            cap,
            sources,
            http,
            registry: tokio::sync::Mutex::new(Cached { registry: None, tried: None }),
            downloads: Mutex::new(HashMap::new()),
        })
    }

    /// The cache of this configuration (`DATA_DIR/translate`), one per data
    /// directory for the process.
    pub fn for_config(config: &AppConfig) -> Result<Arc<Models>, String> {
        static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Models>>>> = OnceLock::new();
        let dir = Path::new(&config.data_dir).join("translate");
        let mut all = ALL.get_or_init(Default::default).lock().map_err(|_| "translation models' lock".to_string())?;
        if let Some(m) = all.get(&dir) {
            return Ok(Arc::clone(m));
        }
        let m = Arc::new(Models::new(dir.clone(), config.translate_cache_mb.saturating_mul(1024 * 1024), Sources::mozilla())?);
        all.insert(dir, Arc::clone(&m));
        Ok(m)
    }

    fn files_dir(&self) -> PathBuf {
        self.dir.join("files")
    }

    fn registry_path(&self) -> PathBuf {
        self.dir.join("registry.json")
    }

    /// The registry: from memory or disk while under a day old, else read
    /// from Mozilla; when that fails, the last copy there is.
    pub async fn registry(&self) -> Result<Arc<Registry>, ModelsError> {
        let mut cached = self.registry.lock().await;
        let fresh = |r: &Registry| now_secs().saturating_sub(r.fetched_at) < REGISTRY_TTL.as_secs();
        if cached.registry.is_none() {
            let path = self.registry_path();
            let disk = tokio::task::spawn_blocking(move || std::fs::read(path).ok()).await.ok().flatten();
            cached.registry = disk.and_then(|b| serde_json::from_slice::<Registry>(&b).ok()).map(Arc::new);
        }
        if let Some(r) = cached.registry.as_ref().filter(|r| fresh(r)) {
            return Ok(Arc::clone(r));
        }
        // A failure a few minutes ago: the old copy, without asking again.
        if let (Some(r), Some(t)) = (cached.registry.as_ref(), cached.tried)
            && t.elapsed() < REGISTRY_RETRY
        {
            return Ok(Arc::clone(r));
        }
        cached.tried = Some(std::time::Instant::now());
        match self.fetch_registry().await {
            Ok(r) => {
                let r = Arc::new(r);
                let (path, json) = (self.registry_path(), serde_json::to_vec(&*r).unwrap_or_default());
                let dir = self.dir.clone();
                let saved = tokio::task::spawn_blocking(move || {
                    std::fs::create_dir_all(&dir)?;
                    write_atomic(&path, &json)
                })
                .await;
                if !matches!(saved, Ok(Ok(()))) {
                    tracing::warn!("Translation: could not save the model registry; read again after a restart");
                }
                cached.registry = Some(Arc::clone(&r));
                Ok(r)
            }
            Err(e) => match &cached.registry {
                Some(old) => {
                    tracing::warn!(error = %e, "Translation: Mozilla's model registry not read; the last copy is used");
                    Ok(Arc::clone(old))
                }
                None => {
                    tracing::warn!(error = %e, "Translation: Mozilla's model registry not read");
                    Err(e)
                }
            },
        }
    }

    async fn fetch_registry(&self) -> Result<Registry, ModelsError> {
        let records = |name: &str| self.sources.collections.join(&format!("{name}/records")).map_err(|_| ModelsError::Refused);
        let models = self.get(&records(MODELS_COLLECTION)?, MAX_REGISTRY_BYTES as u64, None).await?;
        let engine = self.get(&records(ENGINE_COLLECTION)?, MAX_REGISTRY_BYTES as u64, None).await?;
        Registry::from_records(&models, &engine, &self.sources.engine_sha256, now_secs()).map_err(ModelsError::Unavailable)
    }

    /// A GET of at most `limit` bytes from an allowed host.
    async fn get(&self, url: &url::Url, limit: u64, timeout: Option<Duration>) -> Result<Vec<u8>, ModelsError> {
        self.sources.check(url)?;
        let mut req = self.http.get(url.clone());
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        let mut res = req.send().await.map_err(|e| ModelsError::Unavailable(describe(&e)))?;
        if !res.status().is_success() {
            return Err(ModelsError::Unavailable(format!("status {}", res.status().as_u16())));
        }
        if res.content_length().is_some_and(|n| n > limit) {
            return Err(ModelsError::Integrity);
        }
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| ModelsError::Unavailable(describe(&e)))? {
            if body.len() as u64 + chunk.len() as u64 > limit {
                return Err(ModelsError::Integrity);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    /// The file with this uncompressed hash, downloaded and checked first
    /// when it is not kept yet. Returns its path and record.
    pub async fn file(&self, sha256: &str) -> Result<(PathBuf, FileRef), ModelsError> {
        if !is_sha256(sha256) {
            return Err(ModelsError::NotListed);
        }
        let registry = self.registry().await?;
        let file = registry.file(sha256).cloned().ok_or(ModelsError::NotListed)?;
        let path = self.files_dir().join(sha256);
        if let Some(p) = self.kept(&path, &file).await {
            return Ok((p, file));
        }
        if file.decompressed_size > self.cap {
            return Err(ModelsError::TooLarge);
        }
        let lock = {
            let mut downloads = self.downloads.lock().map_err(|_| ModelsError::Io("lock".into()))?;
            Arc::clone(downloads.entry(sha256.to_string()).or_default())
        };
        let _one = lock.lock().await;
        // Another request may have fetched it meanwhile.
        if let Some(p) = self.kept(&path, &file).await {
            return Ok((p, file));
        }
        let url = self.sources.attachments.join(&file.location).map_err(|_| ModelsError::Refused)?;
        let compressed = self.get(&url, file.size, Some(FILE_TIMEOUT)).await?;
        let (dir, f, p) = (self.files_dir(), file.clone(), path.clone());
        tokio::task::spawn_blocking(move || {
            let plain = verify(&compressed, &f)?;
            std::fs::create_dir_all(&dir).map_err(|e| ModelsError::Io(e.to_string()))?;
            write_atomic(&p, &plain).map_err(|e| ModelsError::Io(e.to_string()))
        })
        .await
        .map_err(|e| ModelsError::Io(e.to_string()))??;
        tracing::info!(file = %file.name, bytes = file.decompressed_size, "Translation: model file downloaded from Mozilla");
        let (dir, cap, keep) = (self.files_dir(), self.cap, sha256.to_string());
        let _ = tokio::task::spawn_blocking(move || prune(&dir, cap, &keep)).await;
        Ok((path, file))
    }

    /// The kept file when it is whole (its size as listed), marked as just used.
    async fn kept(&self, path: &Path, file: &FileRef) -> Option<PathBuf> {
        let (p, size) = (path.to_path_buf(), file.decompressed_size);
        tokio::task::spawn_blocking(move || {
            let meta = std::fs::metadata(&p).ok()?;
            if meta.len() != size {
                return None;
            }
            // The last use, for the least recently used to go first.
            if let Ok(f) = std::fs::File::options().write(true).open(&p) {
                let _ = f.set_modified(SystemTime::now());
            }
            Some(p)
        })
        .await
        .ok()
        .flatten()
    }

    /// The files kept and their size.
    pub async fn usage(&self) -> Usage {
        let dir = self.files_dir();
        tokio::task::spawn_blocking(move || {
            entries(&dir).iter().fold(Usage::default(), |u, (_, len, _)| Usage { files: u.files + 1, bytes: u.bytes + len })
        })
        .await
        .unwrap_or_default()
    }

    /// Removes every kept file (they are downloaded again when needed).
    pub async fn clear(&self) -> Result<(), ModelsError> {
        let dir = self.files_dir();
        tokio::task::spawn_blocking(move || match std::fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(ModelsError::Io(e.to_string())),
        })
        .await
        .map_err(|e| ModelsError::Io(e.to_string()))?
    }

    /// The cache's limit in bytes.
    pub fn cap(&self) -> u64 {
        self.cap
    }
}

/// The uncompressed file when the download matches its record.
fn verify(compressed: &[u8], file: &FileRef) -> Result<Vec<u8>, ModelsError> {
    if compressed.len() as u64 != file.size || hex(&Sha256::digest(compressed)) != file.sha256 {
        return Err(ModelsError::Integrity);
    }
    use std::io::Read;
    let decoder = zstd::stream::read::Decoder::new(compressed).map_err(|_| ModelsError::Integrity)?;
    let mut plain = Vec::with_capacity(file.decompressed_size as usize);
    // One byte more than listed shows a file that is larger.
    decoder.take(file.decompressed_size + 1).read_to_end(&mut plain).map_err(|_| ModelsError::Integrity)?;
    if plain.len() as u64 != file.decompressed_size || hex(&Sha256::digest(&plain)) != file.decompressed_sha256 {
        return Err(ModelsError::Integrity);
    }
    Ok(plain)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Written beside it first, then renamed: never half a file under its name.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// The kept files: (path, size, last use).
fn entries(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.filter_map(Result::ok)
        .filter(|e| e.file_name().to_str().is_some_and(is_sha256))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            meta.is_file().then(|| (e.path(), meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)))
        })
        .collect()
}

/// Removes the least recently used files until the rest fit in `cap`; never `keep`.
fn prune(dir: &Path, cap: u64, keep: &str) {
    let mut files = entries(dir);
    let mut total: u64 = files.iter().map(|(_, len, _)| len).sum();
    files.sort_by_key(|(_, _, used)| *used);
    for (path, len, _) in files {
        if total <= cap {
            break;
        }
        if path.file_name().and_then(|n| n.to_str()) == Some(keep) {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

/// A reqwest error without its URL.
fn describe(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timeout".into()
    } else if e.is_connect() {
        "connect".into()
    } else if e.is_redirect() {
        "redirect".into()
    } else {
        "request failed".into()
    }
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
