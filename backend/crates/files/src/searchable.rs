//! *Make scans searchable*, its rows: the switch and what a look at a
//! content found (`user_meta` keys), and the versions made searchable
//! (`created_by` [`CREATED_BY`], the original's name as their note). The
//! server's `files::searchable` makes the PDFs (the OCR worker) and
//! re-exports these.

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::{self as fdb, FileRow, FilesError, NewContent, VersionRow};

/// The `created_by` of a version made searchable.
pub const CREATED_BY: &str = "searchable-pdf";
/// `user_meta` key of the switch (`1` on; off when missing).
const SETTING_KEY: &str = "files_searchable_pdf";

/// `user_meta` key prefix of what a look at a content found
/// (`files_searchable_look:<sha256>` → [`Look::as_str`]).
const LOOK_KEY: &str = "files_searchable_look:";

/// What a look at a content (its bytes) found, kept so it is not looked at
/// again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A PDF of scanned pages only (the worker's quick look).
    Scan,
    /// A PDF with a text layer of its own.
    Text,
    /// Signed, encrypted, damaged, no scanned pages, or no text found.
    NotReadable,
    /// More pages than the OCR reads, or the PDF would be too large.
    TooLarge,
}

impl Look {
    pub fn as_str(self) -> &'static str {
        match self {
            Look::Scan => "scan",
            Look::Text => "text",
            Look::NotReadable => "unreadable",
            Look::TooLarge => "too_large",
        }
    }

    pub fn parse(s: &str) -> Option<Look> {
        Some(match s {
            "scan" => Look::Scan,
            "text" => Look::Text,
            "unreadable" => Look::NotReadable,
            "too_large" => Look::TooLarge,
            _ => return None,
        })
    }

    /// What the worker's reason for making nothing (`EXIT_SKIP`, its last
    /// line on stderr) says about the content.
    pub fn of_skip(why: &str) -> Look {
        let why = why.lines().last().unwrap_or("").trim();
        if why == "HasText" {
            Look::Text
        } else if why == "TooManyPages" || why.starts_with("the PDF is over") {
            Look::TooLarge
        } else {
            Look::NotReadable
        }
    }
}

/// Keep what a look at the content `sha` found.
pub fn set_look(c: &Connection, sha: &str, look: Look) -> rusqlite::Result<()> {
    c.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1 || ?2, ?3)", params![LOOK_KEY, sha, look.as_str()])?;
    Ok(())
}

/// What a look at the content `sha` found, if it was looked at.
pub fn look(c: &Connection, sha: &str) -> rusqlite::Result<Option<Look>> {
    let v: Option<String> = c.query_row("SELECT value FROM user_meta WHERE key = ?1 || ?2", params![LOOK_KEY, sha], |r| r.get(0)).optional()?;
    Ok(v.as_deref().and_then(Look::parse))
}

/// Forget the look at the content `sha` (its text is read again).
pub fn forget_look(c: &Connection, sha: &str) -> rusqlite::Result<()> {
    c.execute("DELETE FROM user_meta WHERE key = ?1 || ?2", params![LOOK_KEY, sha])?;
    Ok(())
}

/// Forget the looks at contents no longer stored.
pub fn forget_gone_looks(c: &Connection) -> rusqlite::Result<usize> {
    c.execute(
        "DELETE FROM user_meta WHERE substr(key, 1, length(?1)) = ?1 AND substr(key, length(?1) + 1) NOT IN (SELECT sha256 FROM file_blobs)",
        [LOOK_KEY],
    )
}

/// Whether the user turned *Make scans searchable* on.
pub fn enabled(c: &Connection) -> rusqlite::Result<bool> {
    let v: Option<String> = c.query_row("SELECT value FROM user_meta WHERE key = ?1", [SETTING_KEY], |r| r.get(0)).optional()?;
    Ok(v.as_deref() == Some("1"))
}

pub fn set_enabled(c: &Connection, on: bool) -> rusqlite::Result<()> {
    if on {
        c.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, '1')", [SETTING_KEY])?;
    } else {
        c.execute("DELETE FROM user_meta WHERE key = ?1", [SETTING_KEY])?;
    }
    Ok(())
}

/// A live file whose current version has the bytes read, never made
/// searchable: its id, name and current version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: i64,
    pub name: String,
    pub version: i64,
}

pub fn candidates(c: &Connection, sha: &str) -> rusqlite::Result<Vec<Candidate>> {
    let mut st = c.prepare(
        "SELECT f.id, f.name, v.id FROM files f JOIN file_versions v ON v.id = f.current_version_id
         WHERE v.sha256 = ?1 AND f.kind = 'file' AND f.trashed_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM file_versions s WHERE s.file_id = f.id AND s.created_by = ?2)
         ORDER BY f.id",
    )?;
    st.query_map(params![sha, CREATED_BY], |r| Ok(Candidate { id: r.get(0)?, name: r.get(1)?, version: r.get(2)? }))?.collect()
}

/// The extension of `name` (none: empty).
pub fn ext_of(name: &str) -> &str {
    name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map_or("", |(_, e)| e)
}

/// `name` with the extension `ext` in place of its own (none: without one).
pub fn with_ext(name: &str, ext: &str) -> String {
    let stem = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map_or(name, |(stem, _)| stem);
    if ext.is_empty() { stem.to_string() } else { format!("{stem}.{ext}") }
}

/// Record the searchable PDF (`content`, `created_by` [`CREATED_BY`]) as
/// the new version of file `cand`, if its current version is still the one
/// read: the original pinned, a picture renamed to `.pdf`. Returns the
/// file, `None` when it changed meanwhile (or was made searchable).
pub fn record(c: &Connection, cand: &Candidate, sha: &str, size: u64, quota: Option<u64>, now: i64) -> fdb::R<Option<FileRow>> {
    fdb::tx(c, |c| {
        let f = match fdb::get_live(c, cand.id) {
            Ok(f) => f,
            Err(FilesError::NotFound | FilesError::Trashed) => return Ok(None),
            Err(e) => return Err(e),
        };
        let made: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM file_versions WHERE file_id = ?1 AND created_by = ?2)", params![f.id, CREATED_BY], |r| r.get(0))?;
        if f.current_version_id != Some(cand.version) || made {
            return Ok(None);
        }
        let content = NewContent {
            sha256: sha.to_string(),
            size,
            mime: "application/pdf".into(),
            created_by: CREATED_BY.into(),
            note: Some(f.name.clone()),
            source: String::new(),
        };
        fdb::add_version(c, f.id, &content, Some(cand.version), false, quota, now)?;
        fdb::pin_version(c, f.id, cand.version, true)?;
        if !ext_of(&f.name).eq_ignore_ascii_case("pdf") {
            let name = fdb::free_name(c, f.parent_id, &with_ext(&f.name, "pdf"))?;
            fdb::rename_move(c, f.id, Some(&name), None, now)?;
        }
        Ok(Some(fdb::get(c, f.id)?))
    })
}

/// The name file `f` should have with version `v`'s bytes, when that
/// differs from its name now: only for a file made searchable, where the
/// PDF (and versions with its bytes) end in `.pdf` and the versions from
/// before (and those with their bytes, a restore) in the original's
/// extension. `None`: the name as it is.
pub fn name_for_version(c: &Connection, f: &FileRow, v: &VersionRow) -> fdb::R<Option<String>> {
    let made: Option<(i64, String, Option<String>)> = c
        .query_row(
            "SELECT id, sha256, note FROM file_versions WHERE file_id = ?1 AND created_by = ?2 ORDER BY id LIMIT 1",
            params![f.id, CREATED_BY],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((made_id, made_sha, original)) = made else { return Ok(None) };
    let ext = if v.sha256 == made_sha {
        "pdf".to_string()
    } else {
        let before: bool = c.query_row(
            "SELECT EXISTS (SELECT 1 FROM file_versions WHERE file_id = ?1 AND id < ?2 AND sha256 = ?3)",
            params![f.id, made_id, v.sha256],
            |r| r.get(0),
        )?;
        match (before, original) {
            (true, Some(original)) => ext_of(&original).to_string(),
            _ => return Ok(None),
        }
    };
    if ext_of(&f.name).eq_ignore_ascii_case(&ext) {
        return Ok(None);
    }
    Ok(Some(with_ext(&f.name, &ext)))
}

/// `f` as version `v` of it is named and typed (a download of an older
/// version of a file made searchable).
pub fn as_version(c: &Connection, mut f: FileRow, v: &VersionRow) -> fdb::R<FileRow> {
    if let Some(name) = name_for_version(c, &f, v)? {
        f.mime = crate::kinds::mime_for(&name, None);
        f.name = name;
    }
    Ok(f)
}
