//! The server's side of the attachment readers of the rave-decode crate
//! (`rave_decode::search::builtin`, re-exported here): the worker process
//! they run in, their slots and their limits. See that module for what is
//! read and how, and docs/search.md.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Semaphore;

use crate::config::AppConfig;

pub use rave_decode::search::builtin::*;

/// Files read at the same time, at most (each in a blocking thread).
const SLOTS: usize = 2;

/// The process that reads PDF text layers and the doc/ppt files Rave's own
/// readers give up on: `<program> <args> ocr-worker --kind pdf-text|doc-text|ppt-text`,
/// run through `crate::ocr::run_limited`.
#[derive(Debug, Clone)]
pub struct Worker {
    program: PathBuf,
    program_args: Vec<String>,
    memory_bytes: u64,
}

impl Worker {
    pub fn new(program: PathBuf, program_args: Vec<String>, memory_bytes: u64) -> Self {
        Self { program, program_args, memory_bytes }
    }

    /// This binary (`/proc/self/exe`, which stays valid when an upgrade
    /// replaces the file), with `OCR_MEMORY_MB`. `None` where there is no
    /// such file to run.
    fn server(config: &AppConfig) -> Option<Self> {
        let exe = PathBuf::from("/proc/self/exe");
        exe.exists().then(|| Self::new(exe, Vec::new(), config.ocr_memory_mb.max(128) << 20))
    }

    /// The text of the file `data`, at most `limit` bytes, by `until`: the
    /// worker gets until then to read and is killed a moment after.
    async fn read(&self, kind: WorkerKind, data: &[u8], limit: usize, until: Instant) -> Result<String, WorkerFail> {
        use crate::ocr::{OcrError, WorkerLimits};
        let budget = until.saturating_duration_since(Instant::now());
        if budget.is_zero() {
            return Err(WorkerFail::Late);
        }
        let mut args: Vec<std::ffi::OsString> = self.program_args.iter().map(Into::into).collect();
        args.extend(["ocr-worker", "--kind", kind.arg()].map(Into::into));
        args.extend(["--limit".into(), limit.to_string().into(), "--budget-ms".into(), budget.as_millis().to_string().into()]);
        let limits = WorkerLimits { memory_bytes: self.memory_bytes, timeout: budget + Duration::from_millis(250) };
        let run = match crate::ocr::run_limited(&self.program, &args, data, &limits, limit).await {
            Ok(run) => run,
            // Killed at its wall time.
            Err(OcrError::Timeout) => return Err(WorkerFail::Late),
            Err(e) => return Err(WorkerFail::Limit(e.to_string())),
        };
        if run.code() == Some(crate::ocr::worker::EXIT_TIMEOUT) {
            return Err(WorkerFail::Late);
        }
        match run.outcome(limit) {
            Ok(()) => Ok(crate::search::mime::truncate_text(&String::from_utf8_lossy(&run.out), limit)),
            Err(OcrError::Unreadable(e)) => Err(WorkerFail::Unreadable(if e.is_empty() { "not readable".into() } else { e })),
            // Killed at its memory or CPU limit, or crashed.
            Err(e) => Err(WorkerFail::Limit(e.to_string())),
        }
    }
}

/// Why the worker gave no text.
enum WorkerFail {
    Unreadable(String),
    /// Out of time (stopped itself at the deadline, or killed).
    Late,
    /// Over its memory or CPU limit, or failed otherwise.
    Limit(String),
}

/// The built-in extractors and their limits.
pub struct Builtin {
    pub max_bytes: u64,
    pub timeout: Duration,
    slots: Arc<Semaphore>,
    /// Reads PDF text layers and gives doc/ppt a second try; `None`: no PDF
    /// text layers, no second try.
    worker: Option<Worker>,
}

impl Builtin {
    /// Without a worker: PDFs are not read (see [`Builtin::with_worker`]).
    pub fn new(max_bytes: u64, timeout: Duration) -> Self {
        Self { max_bytes, timeout, slots: Arc::new(Semaphore::new(SLOTS)), worker: None }
    }

    pub fn with_worker(mut self, worker: Option<Worker>) -> Self {
        self.worker = worker;
        self
    }

    pub fn from_config(config: &AppConfig) -> Self {
        let worker = Worker::server(config);
        if worker.is_none() {
            tracing::warn!("No /proc/self/exe to run the text reader as a worker: Rave does not read PDF text layers, nor Word 6/95 documents");
        }
        Self::new(config.extract_max_bytes(), Duration::from_secs(config.extract_timeout_secs.unwrap_or(30).max(1))).with_worker(worker)
    }

    /// Whether a file of this (effective) type and size is read here.
    pub fn allows(&self, content_type: &str, size: u64) -> bool {
        size > 0 && size <= self.max_bytes && kind_of(content_type).is_some_and(|k| k != Kind::Pdf || self.worker.is_some())
    }

    /// What decides which attachments give text (see `Extractor::extractor_key`).
    pub fn key(&self) -> String {
        let key = format!("builtin_text={VERSION};text_max={}", self.max_bytes);
        if self.worker.is_some() { key } else { format!("{key};worker=off") }
    }

    /// The text of one file, at most `limit` bytes of it. Waits for a free
    /// slot until `deadline` (`Busy` after it); once reading, the file has
    /// `timeout`, cut short by the deadline (`OutOfTime`).
    pub async fn extract(&self, data: &[u8], content_type: &str, limit: usize, deadline: Option<Instant>) -> Result<String, BuiltinError> {
        let Some(kind) = kind_of(content_type) else { return Err(BuiltinError::Unreadable(format!("type {content_type}"))) };
        let permit = match deadline {
            None => self.slots.clone().acquire_owned().await,
            Some(at) => match tokio::time::timeout_at(at.into(), self.slots.clone().acquire_owned()).await {
                Ok(p) => p,
                Err(_) => return Err(BuiltinError::Busy),
            },
        }
        .map_err(|_| BuiltinError::Unreadable("shutting down".into()))?;
        let own = Instant::now() + self.timeout;
        let (until, cut_by_deadline) = match deadline {
            Some(at) if at < own => (at, true),
            _ => (own, false),
        };
        let late = || if cut_by_deadline { BuiltinError::OutOfTime } else { BuiltinError::Timeout };
        if kind == Kind::Pdf {
            // In the worker process; the slot is held until it has ended
            // (or been killed).
            let _permit = permit;
            let Some(worker) = &self.worker else { return Err(BuiltinError::Unreadable("PDFs are not read here".into())) };
            return match worker.read(WorkerKind::Pdf, data, limit, until).await {
                Ok(text) => Ok(text),
                Err(WorkerFail::Unreadable(e)) => Err(BuiltinError::Unreadable(e)),
                Err(WorkerFail::Late) => {
                    tracing::info!(size = data.len(), "PDF text reader: out of time, stopped");
                    Err(late())
                }
                Err(WorkerFail::Limit(e)) => {
                    tracing::info!(size = data.len(), error = %e, "PDF text reader: stopped at its limits");
                    Err(BuiltinError::Failed(e))
                }
            };
        }
        let owned = data.to_vec();
        let job = tokio::task::spawn_blocking(move || {
            // The permit goes with the thread: a parser that runs past the
            // timeout still holds its slot until it notices.
            let _permit = permit;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(kind, &owned, limit, until, 0)))
        });
        let first = match tokio::time::timeout_at((until + Duration::from_millis(250)).into(), job).await {
            Err(_) => return Err(late()),
            Ok(Err(e)) => Err(BuiltinError::Unreadable(format!("the reader stopped: {e}"))),
            Ok(Ok(Err(_panic))) => Err(BuiltinError::Unreadable("the reader failed on this file".into())),
            Ok(Ok(Ok(Err(Fail::Timeout)))) => return Err(late()),
            Ok(Ok(Ok(Err(Fail::Unreadable(e))))) => Err(BuiltinError::Unreadable(e)),
            Ok(Ok(Ok(Ok(text)))) => Ok(text),
        };
        // Word and PowerPoint files Rave's readers gave up on (Word 6/95,
        // variants they do not know) or found no text in: craft-libs reads
        // them again, in the worker process.
        let second = match kind {
            Kind::Doc => WorkerKind::Doc,
            Kind::Ppt => WorkerKind::Ppt,
            _ => return first,
        };
        let worth = match &first {
            Ok(text) => text.trim().is_empty(),
            Err(BuiltinError::Unreadable(e)) => e != "encrypted",
            Err(_) => false,
        };
        let Some(worker) = self.worker.as_ref().filter(|_| worth) else { return first };
        let _slot = match deadline {
            None => self.slots.clone().acquire_owned().await,
            Some(at) => match tokio::time::timeout_at(at.into(), self.slots.clone().acquire_owned()).await {
                Ok(p) => p,
                Err(_) => return Err(BuiltinError::Busy),
            },
        };
        match worker.read(second, data, limit, until).await {
            Ok(text) if !text.trim().is_empty() => Ok(text),
            Ok(_) | Err(WorkerFail::Unreadable(_)) => first,
            Err(WorkerFail::Late) if cut_by_deadline => Err(BuiltinError::OutOfTime),
            Err(WorkerFail::Late) => {
                tracing::info!(size = data.len(), kind = second.arg(), "Office reader (second try): out of time, stopped");
                first
            }
            Err(WorkerFail::Limit(e)) => {
                tracing::info!(size = data.len(), kind = second.arg(), error = %e, "Office reader (second try): stopped at its limits");
                first
            }
        }
    }
}

impl Builtin {
    /// How many pages the PDF `data` has, read in the worker process (its
    /// page tree only) in one of the readers' slots, waiting for one until
    /// `deadline`. `Err(Busy)`: no slot, later; `Ok(None)`: not readable
    /// (or no worker to read it).
    pub async fn pdf_pages(&self, data: &[u8], deadline: Instant) -> Result<Option<u32>, BuiltinError> {
        let Some(worker) = &self.worker else { return Ok(None) };
        let _permit = match tokio::time::timeout_at(deadline.into(), self.slots.clone().acquire_owned()).await {
            Ok(Ok(p)) => p,
            _ => return Err(BuiltinError::Busy),
        };
        let until = Instant::now() + self.timeout.min(Duration::from_secs(10));
        match worker.read(WorkerKind::PdfPages, data, 32, until).await {
            Ok(text) => Ok(text.trim().parse().ok()),
            Err(WorkerFail::Unreadable(_)) => Ok(None),
            Err(WorkerFail::Late) | Err(WorkerFail::Limit(_)) => Ok(None),
        }
    }
}

/// Why the built-in extractors gave no text (see `ExtractError`).
#[derive(Debug, PartialEq, Eq)]
pub enum BuiltinError {
    Unreadable(String),
    Timeout,
    /// The deadline passed while reading.
    OutOfTime,
    /// No free slot before the deadline.
    Busy,
    /// The worker hit its memory or CPU limit, or failed: worth another
    /// try, up to the callers' attempts, then given up on.
    Failed(String),
}

// Also built with the feature `test-support`: the server's tests use the
// corpus helpers and the PDF worker here.
#[cfg(any(test, feature = "test-support"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
pub mod tests;
