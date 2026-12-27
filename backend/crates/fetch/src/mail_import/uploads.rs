//! Where a mail import's file comes from, and the resumable upload of large
//! ones (a Takeout archive or a .pst file is easily tens of gigabytes).
//!
//! - **Upload** (`POST /api/mail-import/uploads` with the name and size,
//!   then `PATCH …/uploads/{id}` with `Upload-Offset` and the next chunk as
//!   the raw body, as many times as needed; `GET` says how much arrived, so
//!   a broken connection or a reload goes on from there). Kept in
//!   `DATA_DIR/<user>/mail-import/uploads/` (`<id>.part` until complete,
//!   then `<id>`, with `<id>.json` describing it), outside every quota; the
//!   size must fit on the disk with [`DISK_MARGIN`] to spare. An upload is
//!   removed when the import that used it is done or removed, or with
//!   [`sweep`] (for every user, hourly): unfinished ones idle for
//!   [`IDLE_PART`], finished ones no import uses after [`KEEP_UNUSED`] (an
//!   import not done keeps its upload while it was active in the last
//!   [`KEEP_PINNED`]).
//! - **A file in Files**: read in place (its stored content), never copied.
//! - **A file on the server**: one the administrator put into
//!   `DATA_DIR/<user>/mail-import/server/` (for files too large to upload
//!   through a browser); only names in that directory, no paths.

use std::path::{Path, PathBuf};

use axum::body::Bytes;
use futures::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

/// The directory below the user's data directory.
pub const DIR: &str = "mail-import";
/// Largest file one upload may bring.
pub const MAX_UPLOAD: u64 = 200 * 1024 * 1024 * 1024;
/// Largest chunk one request may bring.
pub const MAX_CHUNK: u64 = 256 * 1024 * 1024;
/// Free disk space left over after an upload, at least.
pub const DISK_MARGIN: u64 = 2 * 1024 * 1024 * 1024;
/// An unfinished upload nobody wrote to this long is removed.
pub const IDLE_PART: i64 = 24 * 3600;
/// A finished upload no import uses is removed after this.
pub const KEEP_UNUSED: i64 = 7 * 24 * 3600;
/// An upload an import that is not done (failed, stopped, a dry run) still
/// keeps is let go once that import has been left this long.
pub const KEEP_PINNED: i64 = 7 * 24 * 3600;
/// A chunk that sends nothing this long is given up.
const IDLE: std::time::Duration = std::time::Duration::from_secs(120);

/// Where a mail import's file is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceRef {
    /// An upload (`uploads/<id>`).
    Upload { id: String },
    /// A file in Files: its content as it was picked.
    Files { file_id: i64, sha256: String },
    /// A file the administrator put into `server/`.
    Server { name: String },
}

/// The user's mail-import directory.
pub fn user_dir(data_dir: &Path, user: &str) -> Option<PathBuf> {
    crate::db::pool::valid_user_hash(user).then(|| data_dir.join(user).join(DIR))
}

/// Whether `id` is an upload id this module made (32 hex digits).
pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Whether `name` is a plain file name (for the server directory).
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && !name.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

/// Where a source's bytes are (whether they are there or not).
pub fn path_of(data_dir: &Path, files_dir: Option<&str>, user: &str, source: &SourceRef) -> Option<PathBuf> {
    let dir = user_dir(data_dir, user)?;
    match source {
        SourceRef::Upload { id } => valid_id(id).then(|| dir.join("uploads").join(id)),
        SourceRef::Server { name } => valid_name(name).then(|| dir.join("server").join(name)),
        SourceRef::Files { sha256, .. } => {
            if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let store = crate::files::store::Store::for_user(data_dir.to_str()?, files_dir, user)?;
            Some(store.blob_path(sha256))
        }
    }
}

/// An upload as the browser sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "MailImportUpload"))]
pub struct Upload {
    pub id: String,
    /// The file's name, as the browser gave it.
    pub name: String,
    /// Its size, as announced.
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub size: u64,
    /// Bytes that arrived so far (the next chunk starts here).
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub received: u64,
    pub complete: bool,
    pub created_at: i64,
}

fn meta_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("uploads").join(format!("{id}.json"))
}

fn part_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("uploads").join(format!("{id}.part"))
}

/// Why an upload request failed.
#[derive(Debug, PartialEq)]
pub enum UploadError {
    NotFound,
    /// Larger than allowed, or more than announced.
    TooLarge,
    /// Not enough room on the disk (bytes free).
    NoRoom(u64),
    /// The chunk does not start where the upload stands (bytes received).
    Offset(u64),
    Body(String),
    Io(String),
    /// Another chunk of this upload is being written (bytes received so far).
    Busy(u64),
}

/// Uploads a chunk is being written to (by their `.part` path): one writer at a time.
static WRITING: std::sync::LazyLock<dashmap::DashSet<PathBuf>> = std::sync::LazyLock::new(dashmap::DashSet::new);

/// Holds an upload for one writer; let go when dropped.
struct Writing(PathBuf);

impl Writing {
    fn take(part: PathBuf) -> Option<Writing> {
        // Made only when claimed: a guard made for nothing would let go of the holder's claim when dropped.
        if WRITING.insert(part.clone()) { Some(Writing(part)) } else { None }
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        WRITING.remove(&self.0);
    }
}

fn io(e: std::io::Error) -> UploadError {
    UploadError::Io(e.to_string())
}

/// The uploads of the user (unfinished and finished).
pub async fn list(dir: &Path) -> Vec<Upload> {
    let mut out = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(dir.join("uploads")).await else { return out };
    while let Ok(Some(e)) = entries.next_entry().await {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_suffix(".json").filter(|id| valid_id(id))
            && let Some(u) = get(dir, id).await
        {
            out.push(u);
        }
    }
    out.sort_by_key(|u| std::cmp::Reverse(u.created_at));
    out
}

/// One upload, with what arrived so far.
pub async fn get(dir: &Path, id: &str) -> Option<Upload> {
    if !valid_id(id) {
        return None;
    }
    let mut u: Upload = serde_json::from_slice(&tokio::fs::read(meta_path(dir, id)).await.ok()?).ok()?;
    if let Ok(m) = tokio::fs::metadata(dir.join("uploads").join(id)).await {
        (u.received, u.complete) = (m.len(), m.len() == u.size);
    } else {
        u.received = tokio::fs::metadata(part_path(dir, id)).await.map(|m| m.len()).unwrap_or(0);
        u.complete = false;
    }
    Some(u)
}

/// Begin an upload of `size` bytes. It must fit on the disk next to what
/// the user's unfinished uploads still have to bring, with [`DISK_MARGIN`] to spare.
pub async fn create(dir: &Path, name: &str, size: u64, now: i64) -> Result<Upload, UploadError> {
    create_with(dir, name, size, now, crate::body_cache::free_bytes).await
}

pub(super) async fn create_with(dir: &Path, name: &str, size: u64, now: i64, free: impl Fn(&Path) -> Option<u64>) -> Result<Upload, UploadError> {
    if size == 0 || size > MAX_UPLOAD {
        return Err(UploadError::TooLarge);
    }
    let up = dir.join("uploads");
    tokio::fs::create_dir_all(&up).await.map_err(io)?;
    let free = free(&up).unwrap_or(u64::MAX);
    let outstanding: u64 = list(dir).await.iter().filter(|u| !u.complete).map(|u| u.size.saturating_sub(u.received)).sum();
    if free < size.saturating_add(outstanding).saturating_add(DISK_MARGIN) {
        return Err(UploadError::NoRoom(free.saturating_sub(outstanding)));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let name: String = name.chars().filter(|c| !c.is_control()).take(255).collect();
    let u = Upload { id: id.clone(), name: if name.trim().is_empty() { "import".into() } else { name.trim().to_string() }, size, received: 0, complete: false, created_at: now };
    tokio::fs::write(meta_path(dir, &id), serde_json::to_vec(&u).map_err(|e| UploadError::Io(e.to_string()))?).await.map_err(io)?;
    tokio::fs::File::create(part_path(dir, &id)).await.map_err(io)?;
    Ok(u)
}

/// Write the next chunk, which must start at `offset` (what arrived so far).
/// The upload is complete once `size` bytes are there. One chunk of an
/// upload at a time: a second one meanwhile is refused with
/// [`UploadError::Busy`] (a stalled request still holds it).
pub async fn append<S, E>(dir: &Path, id: &str, offset: u64, body: S) -> Result<Upload, UploadError>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
    E: std::fmt::Display,
{
    append_with(dir, id, offset, body, crate::body_cache::free_bytes).await
}

pub(super) async fn append_with<S, E>(dir: &Path, id: &str, offset: u64, mut body: S, free: impl Fn(&Path) -> Option<u64>) -> Result<Upload, UploadError>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
    E: std::fmt::Display,
{
    if !valid_id(id) {
        return Err(UploadError::NotFound);
    }
    let part = part_path(dir, id);
    let Some(_writing) = Writing::take(part.clone()) else {
        let at = get(dir, id).await.ok_or(UploadError::NotFound)?.received;
        return Err(UploadError::Busy(at));
    };
    let u = get(dir, id).await.ok_or(UploadError::NotFound)?;
    if u.complete || offset != u.received {
        return Err(UploadError::Offset(u.received));
    }
    // The disk may have filled since the upload began (other uploads, mail).
    let room = free(&part).unwrap_or(u64::MAX);
    if room < DISK_MARGIN {
        return Err(UploadError::NoRoom(room));
    }
    let mut file = tokio::fs::OpenOptions::new().append(true).open(&part).await.map_err(io)?;
    let mut got = 0u64;
    let result = async {
        loop {
            let chunk = match tokio::time::timeout(IDLE, body.next()).await {
                Ok(Some(c)) => c.map_err(|e| UploadError::Body(e.to_string()))?,
                Ok(None) => break,
                Err(_) => return Err(UploadError::Body("no data for too long".into())),
            };
            got += chunk.len() as u64;
            if got > MAX_CHUNK || offset + got > u.size {
                return Err(UploadError::TooLarge);
            }
            file.write_all(&chunk).await.map_err(io)?;
        }
        file.sync_data().await.map_err(io)?;
        // What is on the disk, not what was counted, says where it stands.
        let len = file.metadata().await.map_err(io)?.len();
        if len != offset + got {
            return Err(UploadError::Io(format!("the upload has {len} bytes, {} expected", offset + got)));
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        // What arrived of a broken chunk is not kept: the next one starts where
        // the last whole one ended (only this writer has the file).
        drop(file);
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&part) {
            let _ = f.set_len(offset);
        }
        return Err(e);
    }
    drop(file);
    if offset + got == u.size {
        tokio::fs::rename(&part, dir.join("uploads").join(id)).await.map_err(io)?;
    }
    get(dir, id).await.ok_or(UploadError::NotFound)
}

/// Remove an upload (finished or not).
pub async fn remove(dir: &Path, id: &str) -> bool {
    if !valid_id(id) {
        return false;
    }
    let mut any = false;
    for p in [meta_path(dir, id), part_path(dir, id), dir.join("uploads").join(id)] {
        any |= tokio::fs::remove_file(p).await.is_ok();
    }
    any
}

/// Remove uploads nobody needs: unfinished ones idle for [`IDLE_PART`],
/// finished ones older than [`KEEP_UNUSED`] that no import in `used` refers to.
pub async fn sweep(dir: &Path, used: &std::collections::HashSet<String>, now: i64) -> usize {
    let mut removed = 0;
    for u in list(dir).await {
        let idle = tokio::fs::metadata(if u.complete { dir.join("uploads").join(&u.id) } else { part_path(dir, &u.id) })
            .await
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .map_or(i64::MAX, |d| d.as_secs() as i64);
        let goes = if u.complete { !used.contains(&u.id) && now - u.created_at >= KEEP_UNUSED } else { idle >= IDLE_PART };
        if goes && remove(dir, &u.id).await {
            tracing::info!("Mail import: removed an upload no import needs");
            removed += 1;
        }
    }
    removed
}

/// The files the administrator put into the user's `server/` directory.
pub async fn server_files(dir: &Path) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(dir.join("server")).await else { return out };
    while let Ok(Some(e)) = entries.next_entry().await {
        let name = e.file_name().to_string_lossy().into_owned();
        if valid_name(&name)
            && let Ok(m) = e.metadata().await
            && m.is_file()
        {
            out.push((name, m.len()));
        }
    }
    out.sort();
    out
}
