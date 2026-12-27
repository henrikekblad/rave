//! What a mail import reads: one [`MailSource`] per kind of file, each a
//! list of folders ([`Unit`]s) and, from a [`Position`] on, one [`Item`]
//! after another with where it came from, its flags and labels and its
//! arrival time. The job (`super::run`) does the rest the same way for all:
//! where each message goes here, duplicates, storing, progress, Stop and
//! Resume.
//!
//! - [`MboxSource`]: an mbox file, or the mbox files in a zip archive
//!   (Google Takeout's `Takeout/Mail/*.mbox`, a zipped Thunderbird or Apple
//!   Mail export). Each mbox is a folder; Takeout's carry Gmail's labels.
//! - `super::pst::PstSource`: an Outlook .pst file, its mail folders.
//!
//! Zip archives are read without unpacking anything to disk: the central
//! directory is checked first (`files_import::takeout::directory_of`: at
//! most [`MAX_ENTRIES`] entries and [`MAX_DIRECTORY`] bytes of it), an
//! entry is a folder only when its path is safe (no absolute path, drive
//! letter, `..`, NUL, nor deeper than Files allows) and it is not encrypted
//! or a link, the folders' declared sizes together stay within
//! [`MAX_TOTAL`] and [`MAX_TOTAL_RATIO`] times the archive, an entry over
//! 1 MB within [`MAX_ENTRY_RATIO`] times its compressed size, and reading an
//! entry stops where it gives more than it declared.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::mbox::{self, Marks, MboxReader, Skip};
pub use crate::files_import::takeout::{MAX_DIRECTORY, MAX_ENTRIES, MAX_ENTRY_RATIO, MAX_TOTAL, MAX_TOTAL_RATIO};

/// An entry over this is checked against [`MAX_ENTRY_RATIO`].
const RATIO_FROM: u64 = 1024 * 1024;
/// Longest entry name looked at.
const MAX_ENTRY_NAME: usize = 4096;
/// Bytes read at once from a file or an entry.
const BUF: usize = 256 * 1024;

/// Where reading stands: the folder (index into the units) and, in it, the
/// byte offset of the next message (mbox) or the index of the next item (pst).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub unit: u32,
    pub offset: u64,
}

/// One folder of the source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    /// Its path in the source, levels joined by `/` (shown, and mapped to a folder here).
    pub name: String,
    /// Zip: the entry's name in the archive; pst: the folder's node id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// The source's own marking of it (pst: `\Trash` for Deleted Items,
    /// `\Drafts` for the Outbox), as an IMAP SPECIAL-USE attribute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special: Option<String>,
    /// Its size in bytes (mbox: the file or the entry unpacked; pst: unknown).
    pub bytes: u64,
    /// Items in it, when the source says (pst).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messages: Option<u32>,
}

/// One message read from the source.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    /// Where it is in the source (its key: the same item has the same one in every run).
    pub at: Position,
    /// Where reading goes on after it.
    pub next: Position,
    /// The message (CRLF); only its header when `too_large`, empty when skipped.
    pub raw: Vec<u8>,
    pub size: u64,
    pub too_large: bool,
    pub marks: Marks,
    /// Tag names (Outlook's categories).
    pub tags: Vec<String>,
    /// When it arrived (the mbox separator's time, Outlook's delivery time,
    /// else its Date).
    pub date: Option<chrono::DateTime<chrono::FixedOffset>>,
    /// It could not be read (why): recorded as failed, the import goes on.
    pub unreadable: Option<String>,
}

impl Item {
    pub fn skip(&self) -> Option<Skip> {
        self.marks.skip
    }
}

/// Why a source cannot be read at all.
#[derive(Debug, Clone, PartialEq)]
pub enum SourceError {
    /// The file is gone (an upload removed, a file deleted from Files).
    Gone,
    /// Not a file this import reads, or a damaged or hostile one (why).
    Bad(String),
    /// Reading failed (the disk): worth trying again.
    Io(String),
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SourceError::Gone => write!(f, "The file to import is gone; upload or pick it again"),
            SourceError::Bad(why) => write!(f, "{why}"),
            SourceError::Io(why) => write!(f, "Reading the file failed ({why})"),
        }
    }
}

impl From<io::Error> for SourceError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound => SourceError::Gone,
            io::ErrorKind::InvalidData => SourceError::Bad(e.to_string()),
            _ => SourceError::Io(e.to_string()),
        }
    }
}

/// What every kind of file gives the job. Runs on a blocking thread.
pub trait MailSource: Send {
    /// Its folders, in the order they are read.
    fn units(&self) -> &[Unit];
    /// Read from `from` on, handing each item to `emit` until it returns
    /// false (stopped) or the source ends; folders whose `wanted` is false
    /// are passed over. With `headers_only` only each message's header is
    /// kept (the dry run, which only counts).
    fn read(&mut self, from: Position, headers_only: bool, wanted: &[bool], emit: &mut dyn FnMut(Item) -> bool) -> Result<(), SourceError>;
}

/// What kind of file it is, by its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "MailImportFormat"))]
pub enum Format {
    /// One mbox file (or a single message, `.eml`).
    Mbox,
    /// A zip archive with mbox files (Google Takeout, a zipped export).
    Zip,
    /// An Outlook data file.
    Pst,
}

/// Look at the first bytes of a file.
pub fn sniff(path: &Path) -> Result<Format, SourceError> {
    let mut f = std::fs::File::open(path)?;
    let mut head = [0u8; 1024];
    let mut n = 0;
    while n < head.len() {
        match f.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    let head = &head[..n];
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Ok(Format::Zip);
    }
    if head.starts_with(b"!BDN") {
        return Ok(Format::Pst);
    }
    if looks_like_mail(head) {
        return Ok(Format::Mbox);
    }
    Err(SourceError::Bad("Not an mbox file, a zip archive or an Outlook .pst file".into()))
}

/// Whether bytes start an mbox (`From ` line) or a message (a header field).
fn looks_like_mail(head: &[u8]) -> bool {
    let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let start = head.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(head.len());
    let head = &head[start..];
    if head.starts_with(b"From ") {
        return true;
    }
    let line = head.split(|b| *b == b'\n').next().unwrap_or_default();
    match line.iter().position(|b| *b == b':') {
        Some(colon) if colon > 0 => craft_mime::is_field_name(&line[..colon]),
        _ => false,
    }
}

/// The folder an mbox file stands for, from its path (in an archive, or
/// the uploaded file's name): Takeout's `Takeout/Mail/` and the `.mbox`
/// ending go, Apple Mail's `Inbox.mbox/mbox` is `Inbox`, Thunderbird's
/// `Work.sbd/Clients` is `Work/Clients`. `None` when the path is unsafe.
pub fn unit_name(raw: &str) -> Option<String> {
    if raw.len() > MAX_ENTRY_NAME || raw.contains('\0') {
        return None;
    }
    let raw = raw.replace('\\', "/");
    let b = raw.as_bytes();
    if raw.starts_with('/') || (b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic()) {
        return None;
    }
    let mut levels: Vec<String> = Vec::new();
    for l in raw.split('/') {
        match l {
            "" | "." => {}
            ".." => return None,
            l => levels.push(l.to_string()),
        }
    }
    if levels.first().is_some_and(|l| l == "Takeout") {
        levels.remove(0);
        if levels.first().is_some_and(|l| l == "Mail") {
            levels.remove(0);
        }
    }
    // Apple Mail: `<folder>.mbox/mbox`.
    if levels.len() >= 2 && levels.last().is_some_and(|l| l == "mbox") && levels[levels.len() - 2].to_lowercase().ends_with(".mbox") {
        levels.pop();
    }
    let levels: Vec<String> = levels
        .into_iter()
        .map(|l| {
            let lower = l.to_lowercase();
            let cut = [".mbox", ".sbd", ".mbx"].iter().find(|e| lower.ends_with(*e)).map_or(l.len(), |e| l.len() - e.len());
            l[..cut].chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()
        })
        .filter(|l| !l.is_empty())
        .collect();
    if levels.is_empty() || levels.len() > crate::files::names::MAX_DEPTH {
        return None;
    }
    Some(levels.join("/"))
}

/// Whether a zip entry may be an mbox file by its name: `*.mbox`, `*.mbx`,
/// Apple Mail's `mbox`, or a file without an extension (Thunderbird's
/// folder files; their `.msf` indexes are not).
fn mbox_name(name: &str) -> bool {
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase();
    last.ends_with(".mbox") || last.ends_with(".mbx") || last == "mbox" || (!last.contains('.') && !last.is_empty())
}

/// An mbox file, or the mbox files of a zip archive.
pub struct MboxSource {
    path: PathBuf,
    zip: bool,
    units: Vec<Unit>,
    max: usize,
}

impl MboxSource {
    /// One mbox file; `name` is the uploaded file's name (its folder).
    pub fn file(path: &Path, name: &str, max: usize) -> Result<Self, SourceError> {
        let bytes = std::fs::metadata(path)?.len();
        let unit = unit_name(name).filter(|n| !n.eq_ignore_ascii_case("mbox")).unwrap_or_else(|| "Imported".into());
        Ok(MboxSource { path: path.to_path_buf(), zip: false, units: vec![Unit { name: unit, entry: None, special: None, bytes, messages: None }], max })
    }

    /// The mbox files of a zip archive (checked against the limits above).
    pub fn zip(path: &Path, max: usize) -> Result<Self, SourceError> {
        let mut file = std::fs::File::open(path)?;
        let archive_size = file.metadata()?.len();
        let (entries, dir) = crate::files_import::takeout::directory_of(&mut file).map_err(|e| SourceError::Bad(format!("Not a zip archive ({e})")))?;
        if entries > MAX_ENTRIES {
            return Err(SourceError::Bad(format!("The archive has more than {MAX_ENTRIES} entries")));
        }
        if dir > MAX_DIRECTORY {
            return Err(SourceError::Bad("The archive's directory is too large".into()));
        }
        file.seek(SeekFrom::Start(0))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| SourceError::Bad(format!("Not a zip archive ({e})")))?;
        let mut candidates: Vec<(String, u64, u64)> = Vec::new();
        for i in 0..zip.len() {
            let e = zip.by_index_raw(i).map_err(|e| SourceError::Bad(format!("A broken entry ({e})")))?;
            let Ok(name) = e.name().map(|n| n.into_owned()) else { continue };
            if e.is_dir() || e.is_symlink() || e.encrypted() || !mbox_name(&name) {
                continue;
            }
            candidates.push((name, e.size(), e.compressed_size()));
        }
        let mut units = Vec::new();
        let mut total = 0u64;
        for (name, size, packed) in candidates {
            let Some(unit) = unit_name(&name) else { continue };
            if size > RATIO_FROM && size / packed.max(1) > MAX_ENTRY_RATIO {
                return Err(SourceError::Bad("An entry unpacks to far more than its size (a zip bomb?)".into()));
            }
            // Only what holds mail: its first bytes.
            let mut head = [0u8; 512];
            let n = {
                let mut entry = match zip.by_name(&name) {
                    Ok(e) => e,
                    Err(_) => continue,
                };
                read_some(&mut entry, &mut head)
            };
            if !looks_like_mail(&head[..n]) {
                continue;
            }
            total = total.saturating_add(size);
            if total > MAX_TOTAL || total > archive_size.saturating_mul(MAX_TOTAL_RATIO).max(RATIO_FROM) {
                return Err(SourceError::Bad("The archive unpacks to far more than its size (a zip bomb?)".into()));
            }
            units.push(Unit { name: unit, entry: Some(name), special: None, bytes: size, messages: None });
        }
        if units.is_empty() {
            return Err(SourceError::Bad("The archive has no mbox files (Google Takeout: Mail is in Takeout/Mail)".into()));
        }
        // Folders of the same name (two archives' parts, Apple and Thunderbird alike): read one after the other.
        units.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.entry.cmp(&b.entry)));
        Ok(MboxSource { path: path.to_path_buf(), zip: true, units, max })
    }

    /// Read one mbox stream from byte `offset` on.
    fn read_stream(&self, unit: u32, r: impl BufRead, offset: u64, headers_only: bool, emit: &mut dyn FnMut(Item) -> bool) -> Result<bool, SourceError> {
        let mut reader = MboxReader::new(r, offset, self.max, headers_only);
        loop {
            let Some(m) = reader.next_message()? else { return Ok(true) };
            let h = mbox::headers(&m.raw);
            let marks = Marks::of(&h);
            let date = mbox::separator_time(&m.from_line).or_else(|| h.get("Date").and_then(mbox::header_time));
            let item = Item {
                at: Position { unit, offset: m.start },
                next: Position { unit, offset: m.next },
                size: m.size,
                too_large: m.too_large,
                raw: if marks.skip.is_some() { Vec::new() } else { m.raw },
                marks,
                tags: Vec::new(),
                date,
                unreadable: None,
            };
            if !emit(item) {
                return Ok(false);
            }
        }
    }
}

/// Read into `buf` until it is full or the reader ends: how many bytes.
fn read_some(r: &mut impl Read, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    n
}

/// A reader that fails when it gives more than `left` bytes (a zip entry
/// larger than it declared).
struct Capped<R> {
    r: R,
    left: u64,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.r.read(buf)?;
        if n as u64 > self.left {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "an entry of the archive is larger than it says"));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// Skip `n` bytes of a stream that cannot seek (an entry being unpacked).
fn skip(r: &mut impl Read, n: u64) -> io::Result<()> {
    let copied = io::copy(&mut r.take(n), &mut io::sink())?;
    if copied < n {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the file is shorter than where the import stood"));
    }
    Ok(())
}

impl MailSource for MboxSource {
    fn units(&self) -> &[Unit] {
        &self.units
    }

    fn read(&mut self, from: Position, headers_only: bool, wanted: &[bool], emit: &mut dyn FnMut(Item) -> bool) -> Result<(), SourceError> {
        if !self.zip {
            if from.unit > 0 || !wanted.first().copied().unwrap_or(true) {
                return Ok(());
            }
            let mut f = std::fs::File::open(&self.path)?;
            f.seek(SeekFrom::Start(from.offset))?;
            self.read_stream(0, BufReader::with_capacity(BUF, f), from.offset, headers_only, emit)?;
            return Ok(());
        }
        let file = std::fs::File::open(&self.path)?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| SourceError::Bad(format!("Not a zip archive ({e})")))?;
        for (i, unit) in self.units.iter().enumerate().skip(from.unit as usize) {
            let i = i as u32;
            if !wanted.get(i as usize).copied().unwrap_or(true) {
                continue;
            }
            let Some(name) = unit.entry.clone() else { continue };
            let entry = zip.by_name(&name).map_err(|e| SourceError::Bad(format!("A broken entry ({e})")))?;
            let mut capped = Capped { r: entry, left: unit.bytes };
            let offset = if i == from.unit { from.offset } else { 0 };
            skip(&mut capped, offset)?;
            if !self.read_stream(i, BufReader::with_capacity(BUF, capped), offset, headers_only, emit)? {
                return Ok(());
            }
        }
        Ok(())
    }
}
