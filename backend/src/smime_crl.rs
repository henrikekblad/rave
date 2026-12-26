//! S/MIME revocation lists (CRLs) fetched from the distribution points that
//! signers' certificates name (`SMIME_CRL_FETCH`, off by default), for
//! `rave_smime` to tell a revoked certificate (`rave_smime::CrlSource`).
//!
//! Privacy: a fetch tells the authority that this server sees its
//! certificates, which is why it is the administrator's choice. Lists are
//! never fetched when a message is opened, so an authority does not learn
//! when a message is read: opening one only notes the lists its certificates
//! name ([`CrlStore::wanted`]). A background task fetches a newly noted list
//! after a random delay (`NEW_DELAY_SECS`), then again when it is due (its
//! nextUpdate, at least daily) whether or not anyone reads mail, and
//! forgets a list no certificate has named for [`FORGET_AFTER_SECS`]. A list
//! is per authority, not per certificate: nothing names a sender. OCSP,
//! which would name the certificate each time, is not asked.
//!
//! Fetches go through the guarded client (`calendar::http`, as for
//! calendar subscriptions): public hosts over http or https (the lists are
//! signed), private ones only as `SMIME_CRL_ALLOWED_PRIVATE_HOSTS` lists them,
//! never link-local or cloud metadata addresses; redirects checked again,
//! timeouts, at most `rave_smime::MAX_CRL_BYTES`. The lists are kept under
//! `DATA_DIR/smime-crls` (one file per list and `index.json`), so a restart
//! does not fetch them all again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rave_smime::{Crl, CrlSource};
use serde::{Deserialize, Serialize};

use crate::calendar::http::{CalendarHttp, Fetched, PrivateHosts, Validators};

/// How often the task looks for lists that are due.
const TICK: Duration = Duration::from_secs(10 * 60);
/// A newly noted list is fetched after a random delay up to this long, so
/// the fetch does not follow the opening of a message.
const NEW_DELAY_SECS: std::ops::RangeInclusive<i64> = 5 * 60..=60 * 60;
/// A list is fetched again at least this often.
const REFRESH_SECS: i64 = 24 * 3600;
/// Nor more often than this, whatever its nextUpdate says.
const MIN_REFRESH_SECS: i64 = 3600;
/// After a failed fetch: an hour, doubling to a day.
const RETRY_SECS: i64 = 3600;
/// A list no certificate named for this long is forgotten.
pub(crate) const FORGET_AFTER_SECS: i64 = 90 * 86_400;
/// The most lists kept.
const MAX_LISTS: usize = 500;
/// The most lists fetched in one tick.
const PER_TICK: usize = 20;
/// The largest index file read.
const MAX_INDEX_BYTES: u64 = 4 * 1024 * 1024;

static STORE: OnceLock<Arc<CrlStore>> = OnceLock::new();

/// The store, when `SMIME_CRL_FETCH` is on (`crate::smime` checks with it).
pub(crate) fn store() -> Option<Arc<CrlStore>> {
    STORE.get().cloned()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// What is known of one list (`index.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Record {
    url: String,
    /// Last named by a certificate being judged.
    wanted_at: i64,
    /// Last fetched (or found unchanged).
    #[serde(default)]
    fetched_at: Option<i64>,
    /// When it is to be fetched (again).
    due_at: i64,
    #[serde(default)]
    failures: u32,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
}

struct Entry {
    rec: Record,
    crl: Option<Arc<Crl>>,
}

/// The lists, in memory and under their directory.
pub(crate) struct CrlStore {
    dir: PathBuf,
    entries: Mutex<HashMap<String, Entry>>,
    /// The index needs writing.
    dirty: std::sync::atomic::AtomicBool,
}

impl CrlStore {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self { dir, entries: Mutex::new(HashMap::new()), dirty: Default::default() }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn file_of(&self, url: &str) -> PathBuf {
        use sha2::Digest;
        let hash = sha2::Sha256::digest(url.as_bytes());
        let name: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join(format!("{name}.crl"))
    }

    /// Notes `url` at `now`: a new one is due after a random delay.
    fn note(&self, url: &str, now: i64) {
        if url.len() > rave_smime::MAX_CRL_URL_LEN {
            return;
        }
        let mut entries = self.lock();
        if let Some(e) = entries.get_mut(url) {
            // Kept within the hour, not on every message.
            if now - e.rec.wanted_at > 3600 {
                e.rec.wanted_at = now;
                self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            return;
        }
        if entries.len() >= MAX_LISTS {
            return;
        }
        let delay = rand::random_range(NEW_DELAY_SECS);
        let rec = Record { url: url.to_string(), wanted_at: now, fetched_at: None, due_at: now + delay, failures: 0, etag: None, last_modified: None };
        entries.insert(url.to_string(), Entry { rec, crl: None });
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The lists due at `now`, fewest failures first, at most [`PER_TICK`];
    /// those named by no certificate for [`FORGET_AFTER_SECS`] forgotten.
    fn due(&self, now: i64) -> Vec<(String, Validators)> {
        let mut entries = self.lock();
        let gone: Vec<String> = entries.values().filter(|e| now - e.rec.wanted_at > FORGET_AFTER_SECS).map(|e| e.rec.url.clone()).collect();
        for url in &gone {
            entries.remove(url);
            let _ = std::fs::remove_file(self.file_of(url));
        }
        if !gone.is_empty() {
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let mut due: Vec<&Entry> = entries.values().filter(|e| e.rec.due_at <= now).collect();
        due.sort_by_key(|e| (e.rec.failures, e.rec.due_at));
        due.into_iter()
            .take(PER_TICK)
            .map(|e| {
                // Conditional only when the list is at hand to keep.
                let v = if e.crl.is_some() { Validators { etag: e.rec.etag.clone(), last_modified: e.rec.last_modified.clone() } } else { Validators::default() };
                (e.rec.url.clone(), v)
            })
            .collect()
    }

    /// When a list fetched at `now` is due again.
    fn next_due(crl: &Crl, now: i64) -> i64 {
        let by_list = crl.next_update().unwrap_or(now + REFRESH_SECS);
        by_list.clamp(now + MIN_REFRESH_SECS, now + REFRESH_SECS)
    }

    /// A list fetched from `url` at `now`, kept on disk and in memory.
    fn fetched(&self, url: &str, bytes: &[u8], crl: Crl, validators: Validators, now: i64) -> std::io::Result<()> {
        write_atomic(&self.file_of(url), bytes)?;
        let mut entries = self.lock();
        let Some(e) = entries.get_mut(url) else { return Ok(()) };
        e.rec.fetched_at = Some(now);
        e.rec.due_at = Self::next_due(&crl, now);
        e.rec.failures = 0;
        e.rec.etag = validators.etag;
        e.rec.last_modified = validators.last_modified;
        e.crl = Some(Arc::new(crl));
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    /// The server said the list kept is current.
    fn unchanged(&self, url: &str, now: i64) {
        let mut entries = self.lock();
        let Some(e) = entries.get_mut(url) else { return };
        e.rec.fetched_at = Some(now);
        e.rec.failures = 0;
        e.rec.due_at = match &e.crl {
            Some(crl) if crl.next_update().is_some_and(|n| n > now) => Self::next_due(crl, now),
            // Past its nextUpdate and still "not modified": ask again later.
            _ => now + MIN_REFRESH_SECS * 6,
        };
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// A fetch failed: tried again later, an hour doubling to a day. The
    /// list kept (if any) stays until it is out of date.
    fn failed(&self, url: &str, now: i64) {
        let mut entries = self.lock();
        let Some(e) = entries.get_mut(url) else { return };
        e.rec.failures = e.rec.failures.saturating_add(1);
        let wait = RETRY_SECS.saturating_mul(1 << e.rec.failures.min(5).saturating_sub(1)).min(REFRESH_SECS);
        e.rec.due_at = now + wait;
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The index written when it changed.
    fn save_index(&self) -> std::io::Result<()> {
        if !self.dirty.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        let records: Vec<Record> = self.lock().values().map(|e| e.rec.clone()).collect();
        let json = serde_json::to_vec(&records).map_err(std::io::Error::other)?;
        write_atomic(&self.dir.join("index.json"), &json).inspect_err(|_| self.dirty.store(true, std::sync::atomic::Ordering::Relaxed))
    }

    /// The index and the lists kept by an earlier run (a list that no
    /// longer reads is fetched again).
    fn load(&self) {
        let path = self.dir.join("index.json");
        let Ok(meta) = std::fs::metadata(&path) else { return };
        if meta.len() > MAX_INDEX_BYTES {
            tracing::warn!("The index of S/MIME revocation lists is too large; starting over");
            return;
        }
        let records: Vec<Record> = match std::fs::read(&path).map(|b| serde_json::from_slice(&b)) {
            Ok(Ok(r)) => r,
            _ => {
                tracing::warn!("The index of S/MIME revocation lists could not be read; starting over");
                return;
            }
        };
        let mut loaded = HashMap::new();
        for mut rec in records.into_iter().take(MAX_LISTS) {
            let crl = std::fs::read(self.file_of(&rec.url)).ok().and_then(|b| Crl::from_bytes(&b).ok()).map(Arc::new);
            if crl.is_none() {
                rec.fetched_at = None;
                rec.etag = None;
                rec.last_modified = None;
            }
            loaded.insert(rec.url.clone(), Entry { rec, crl });
        }
        *self.lock() = loaded;
    }
}

impl CrlSource for CrlStore {
    fn crl(&self, url: &str) -> Option<Arc<Crl>> {
        self.lock().get(url).and_then(|e| e.crl.clone())
    }

    fn wanted(&self, url: &str) {
        self.note(url, now());
    }
}

/// `bytes` written to `path` through a temporary file beside it.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Turns the fetching on (`SMIME_CRL_FETCH`): the store under
/// `DATA_DIR/smime-crls`, loaded from an earlier run, and the background
/// task. Call before the first message is opened. `Err` when the setting
/// cannot be used (a bad `SMIME_CRL_ALLOWED_PRIVATE_HOSTS`).
pub(crate) fn init(config: &crate::config::AppConfig) -> Result<(), String> {
    if !config.smime_crl_fetch {
        return Ok(());
    }
    let policy = PrivateHosts::parse_for(&config.smime_crl_allowed_private_hosts, "SMIME_CRL_ALLOWED_PRIVATE_HOSTS")?;
    let http = CalendarHttp::for_signed_files(
        policy,
        concat!("Rave/", env!("CARGO_PKG_VERSION"), " (S/MIME revocation lists)"),
        "application/pkix-crl, application/x-pkcs7-crl;q=0.9, */*;q=0.5",
        rave_smime::MAX_CRL_BYTES,
    )?;
    let dir = Path::new(&config.data_dir).join("smime-crls");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let store = Arc::new(CrlStore::new(dir));
    if STORE.set(Arc::clone(&store)).is_err() {
        return Ok(());
    }
    tokio::spawn(async move {
        let s = Arc::clone(&store);
        let _ = tokio::task::spawn_blocking(move || s.load()).await;
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            run_once(&store, &http).await;
        }
    });
    tracing::info!("S/MIME revocation lists are fetched in the background (SMIME_CRL_FETCH)");
    Ok(())
}

/// One round: the lists due fetched, one after another, and the index saved.
async fn run_once(store: &Arc<CrlStore>, http: &CalendarHttp) {
    for (url, validators) in store.due(now()) {
        match http.fetch(&url, &validators).await {
            Ok(Fetched::NotModified) => store.unchanged(&url, now()),
            Ok(Fetched::Body { bytes, validators }) => {
                let s = Arc::clone(store);
                let u = url.clone();
                // Reading a list of some megabytes is CPU work.
                let kept = tokio::task::spawn_blocking(move || match Crl::from_bytes(&bytes) {
                    Ok(crl) => s.fetched(&u, &bytes, crl, validators, now()).map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                })
                .await;
                if let Err(e) = kept.unwrap_or_else(|e| Err(e.to_string())) {
                    // The URL is a certificate's, public; it says which list.
                    tracing::info!(url = %url, error = %e, "An S/MIME revocation list could not be used");
                    store.failed(&url, now());
                }
            }
            Err(fail) => {
                tracing::info!(url = %url, error = ?fail, "An S/MIME revocation list could not be fetched");
                store.failed(&url, now());
            }
        }
    }
    let s = Arc::clone(store);
    if let Ok(Err(e)) = tokio::task::spawn_blocking(move || s.save_index()).await {
        tracing::warn!(error = %e, "Could not save the index of S/MIME revocation lists");
    }
}

#[cfg(test)]
#[path = "smime_crl_tests.rs"]
mod tests;
