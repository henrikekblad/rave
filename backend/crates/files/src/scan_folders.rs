//! *Scan folders* (Settings → Files): named places a scan goes to in one
//! tap, such as "Private" and "Company". Each is a folder of My files (or
//! the top) and, if wanted, a tag put on every file of the scan. The Save
//! the scan dialog shows them as chips; the Android app makes a launcher
//! shortcut of each ("Scan → Private").
//!
//! - **Stored** as JSON in the `user_meta` key [`SETTING_KEY`] (no table
//!   of its own, no migration): `[{id, name, folder_id, tag_id}]`, in the
//!   user's order.
//! - **Checked when saved**: at most [`MAX_SCAN_FOLDERS`], a name of 1 to
//!   [`MAX_NAME_CHARS`] characters (no two alike, whatever the case), a
//!   live folder, an existing tag. An entry kept as it was may keep a
//!   folder that has gone since (it shows as broken; the user fixes it or
//!   removes it), so one broken entry does not stop the others being
//!   edited.
//! - **Broken** when read: a folder deleted (or in the trash) since. The
//!   dialog skips such an entry; a tag deleted since is left off.
//! - The `id` is the entry's own (the app's shortcut carries it): kept
//!   across edits, made here for a new entry.

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::db as fdb;
use rave_db::tags::MessageTag;

/// `user_meta` key of the list (missing: none).
pub const SETTING_KEY: &str = "files_scan_folders";
/// Entries a user may have (the app's launcher takes a few of them).
pub const MAX_SCAN_FOLDERS: usize = 12;
/// Characters of a name (a launcher shortcut shows about 10–25).
pub const MAX_NAME_CHARS: usize = 40;
/// Characters of an id.
const MAX_ID_CHARS: usize = 32;

/// One entry as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub id: String,
    pub name: String,
    /// `None`: the top of My files.
    pub folder_id: Option<i64>,
    pub tag_id: Option<String>,
}

/// One entry as the user sent it (Settings → Files).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct ScanFolderInput {
    /// The entry's id when it is one already saved; none for a new one.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub id: Option<String>,
    pub name: String,
    /// `null`: the top of My files.
    pub folder_id: Option<i64>,
    pub tag_id: Option<String>,
}

/// One entry as Settings and the Save the scan dialog see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct ScanFolder {
    pub id: String,
    pub name: String,
    /// `null`: the top of My files.
    pub folder_id: Option<i64>,
    /// The folders down to it (`Documents/Private`); `null` at the top or
    /// when it is gone.
    pub folder_path: Option<String>,
    /// The tag put on the scan's files; `null` for none, or when the tag
    /// was deleted since.
    pub tag: Option<MessageTag>,
    /// The folder was deleted (or put in the trash) since: the dialog skips
    /// the entry until it is given another.
    pub broken: bool,
}

/// Why a list was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invalid {
    TooMany,
    Name(String),
    DuplicateName(String),
    Id,
    Folder(String),
    Tag(String),
}

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Invalid::TooMany => write!(f, "At most {MAX_SCAN_FOLDERS} scan folders"),
            Invalid::Name(n) => write!(f, "A scan folder needs a name of 1 to {MAX_NAME_CHARS} characters: \"{n}\""),
            Invalid::DuplicateName(n) => write!(f, "Two scan folders are named \"{n}\""),
            Invalid::Id => write!(f, "Unknown scan folder id"),
            Invalid::Folder(n) => write!(f, "The folder of \"{n}\" is not a folder in My files"),
            Invalid::Tag(n) => write!(f, "The tag of \"{n}\" does not exist"),
        }
    }
}

/// The list as stored (empty when none, or unreadable).
pub fn stored(c: &Connection) -> rusqlite::Result<Vec<Stored>> {
    let v: Option<String> = c.query_row("SELECT value FROM user_meta WHERE key = ?1", [SETTING_KEY], |r| r.get(0)).optional()?;
    Ok(v.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

/// The list as shown, folders and tags looked up.
pub fn list(c: &Connection) -> fdb::R<Vec<ScanFolder>> {
    let mut out = Vec::new();
    for s in stored(c)? {
        let (folder_path, broken) = match s.folder_id {
            None => (None, false),
            Some(id) => match fdb::live_folder(c, Some(id)) {
                Ok(_) => (Some(fdb::path_of(c, id)?.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join("/")), false),
                Err(fdb::FilesError::NotFound | fdb::FilesError::Trashed | fdb::FilesError::NotAFolder) => (None, true),
                Err(e) => return Err(e),
            },
        };
        let tag = match &s.tag_id {
            Some(id) => tag(c, id)?,
            None => None,
        };
        out.push(ScanFolder { id: s.id, name: s.name, folder_id: s.folder_id, folder_path, tag, broken });
    }
    Ok(out)
}

fn tag(c: &Connection, id: &str) -> rusqlite::Result<Option<MessageTag>> {
    c.query_row("SELECT id, name, color, COALESCE(keyword, '') FROM tags WHERE id = ?1", [id], |r| {
        Ok(MessageTag { id: r.get(0)?, name: r.get(1)?, color: r.get(2)?, keyword: r.get(3)? })
    })
    .optional()
}

/// A name as kept: trimmed, inner runs of white space as one space.
fn clean_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn safe_id(id: &str) -> bool {
    (1..=MAX_ID_CHARS).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Checks `input` against what is stored and the user's folders and tags,
/// and saves it. `Ok(Err(_))`: refused, nothing changed.
pub fn save(c: &Connection, input: Vec<ScanFolderInput>) -> fdb::R<Result<(), Invalid>> {
    if input.len() > MAX_SCAN_FOLDERS {
        return Ok(Err(Invalid::TooMany));
    }
    let before = stored(c)?;
    let mut out: Vec<Stored> = Vec::with_capacity(input.len());
    for e in input {
        let name = clean_name(&e.name);
        let chars = name.chars().count();
        if chars == 0 || chars > MAX_NAME_CHARS || name.chars().any(char::is_control) {
            return Ok(Err(Invalid::Name(e.name.chars().take(MAX_NAME_CHARS).collect())));
        }
        if out.iter().any(|o| o.name.to_lowercase() == name.to_lowercase()) {
            return Ok(Err(Invalid::DuplicateName(name)));
        }
        // An id names an entry saved before; anything else is refused (a
        // shortcut on a phone would point at nothing).
        let old = match &e.id {
            Some(id) => match before.iter().find(|b| &b.id == id) {
                Some(b) if safe_id(id) && !out.iter().any(|o| &o.id == id) => Some(b),
                _ => return Ok(Err(Invalid::Id)),
            },
            None => None,
        };
        let tag_id = e.tag_id.filter(|t| !t.is_empty());
        if e.folder_id != old.and_then(|o| o.folder_id) || old.is_none() {
            match fdb::live_folder(c, e.folder_id) {
                Ok(_) => {}
                Err(fdb::FilesError::NotFound | fdb::FilesError::Trashed | fdb::FilesError::NotAFolder) => return Ok(Err(Invalid::Folder(name))),
                Err(err) => return Err(err),
            }
        }
        if let Some(t) = &tag_id
            && old.and_then(|o| o.tag_id.as_ref()) != Some(t)
            && tag(c, t)?.is_none()
        {
            return Ok(Err(Invalid::Tag(name)));
        }
        let id = old.map(|o| o.id.clone()).unwrap_or_else(new_id);
        out.push(Stored { id, name, folder_id: e.folder_id, tag_id });
    }
    if out.is_empty() {
        c.execute("DELETE FROM user_meta WHERE key = ?1", [SETTING_KEY])?;
    } else {
        let json = serde_json::to_string(&out).map_err(|e| fdb::FilesError::Db(e.to_string()))?;
        c.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)", [SETTING_KEY, json.as_str()])?;
    }
    Ok(Ok(()))
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rave_db::pool::open_test_db;

    fn input(id: Option<&str>, name: &str, folder: Option<i64>, tag: Option<&str>) -> ScanFolderInput {
        ScanFolderInput { id: id.map(str::to_string), name: name.into(), folder_id: folder, tag_id: tag.map(str::to_string) }
    }

    fn content() -> fdb::NewContent {
        fdb::NewContent { sha256: "ab".repeat(32), size: 1, mime: "text/plain".into(), created_by: "web".into(), note: None, source: "upload".into() }
    }

    fn add_tag(c: &Connection, id: &str, name: &str) {
        c.execute("INSERT INTO tags (id, name, color, keyword) VALUES (?1, ?2, '#123456', ?2)", [id, name]).unwrap();
    }

    #[test]
    fn a_list_is_saved_in_order_with_ids_paths_and_tags() {
        let c = open_test_db();
        let docs = fdb::create_folder(&c, None, "Documents", 1).unwrap();
        let private = fdb::create_folder(&c, Some(docs.id), "Private", 1).unwrap();
        add_tag(&c, "t1", "Receipts");
        assert_eq!(save(&c, vec![input(None, "  Private  ", Some(private.id), Some("t1")), input(None, "Top", None, None)]).unwrap(), Ok(()));
        let l = list(&c).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].name, "Private");
        assert_eq!(l[0].folder_path.as_deref(), Some("Documents/Private"));
        assert_eq!(l[0].tag.as_ref().map(|t| t.name.as_str()), Some("Receipts"));
        assert!(!l[0].broken);
        assert_eq!(l[1].folder_id, None);
        assert_eq!(l[1].folder_path, None);
        assert!(l[0].id.len() == 12 && l[0].id != l[1].id);

        // Reordered and renamed: the ids stay with their entries.
        let (a, b) = (l[0].id.clone(), l[1].id.clone());
        assert_eq!(save(&c, vec![input(Some(&b), "Top", None, None), input(Some(&a), "Home", Some(private.id), None)]).unwrap(), Ok(()));
        let l = list(&c).unwrap();
        assert_eq!((l[0].id.as_str(), l[1].id.as_str(), l[1].name.as_str()), (b.as_str(), a.as_str(), "Home"));
        assert_eq!(l[1].tag, None);

        // Empty: the key goes.
        assert_eq!(save(&c, vec![]).unwrap(), Ok(()));
        assert!(list(&c).unwrap().is_empty());
        let n: i64 = c.query_row("SELECT COUNT(*) FROM user_meta WHERE key = ?1", [SETTING_KEY], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn bad_lists_are_refused_and_nothing_changes() {
        let c = open_test_db();
        let f = fdb::create_folder(&c, None, "Company", 1).unwrap();
        let (file, _) = fdb::add_file(&c, None, "a.txt", &content(), fdb::OnExisting::Rename, None, 1).unwrap();
        assert_eq!(save(&c, vec![input(None, "Company", Some(f.id), None)]).unwrap(), Ok(()));
        let kept = stored(&c).unwrap();

        let many = (0..=MAX_SCAN_FOLDERS).map(|i| input(None, &format!("F{i}"), None, None)).collect();
        assert_eq!(save(&c, many).unwrap(), Err(Invalid::TooMany));
        assert!(matches!(save(&c, vec![input(None, "   ", None, None)]).unwrap(), Err(Invalid::Name(_))));
        assert!(matches!(save(&c, vec![input(None, &"x".repeat(MAX_NAME_CHARS + 1), None, None)]).unwrap(), Err(Invalid::Name(_))));
        assert!(matches!(save(&c, vec![input(None, "A\u{7}", None, None)]).unwrap(), Err(Invalid::Name(_))));
        assert!(matches!(save(&c, vec![input(None, "Same", None, None), input(None, "SAME", None, None)]).unwrap(), Err(Invalid::DuplicateName(_))));
        assert_eq!(save(&c, vec![input(None, "Gone", Some(9999), None)]).unwrap(), Err(Invalid::Folder("Gone".into())));
        assert_eq!(save(&c, vec![input(None, "File", Some(file.id), None)]).unwrap(), Err(Invalid::Folder("File".into())));
        assert_eq!(save(&c, vec![input(None, "Tagged", None, Some("nope"))]).unwrap(), Err(Invalid::Tag("Tagged".into())));
        assert_eq!(save(&c, vec![input(Some("made-up"), "Id", None, None)]).unwrap(), Err(Invalid::Id));
        let id = kept[0].id.clone();
        assert_eq!(save(&c, vec![input(Some(&id), "One", None, None), input(Some(&id), "Two", None, None)]).unwrap(), Err(Invalid::Id));
        assert_eq!(stored(&c).unwrap(), kept);
    }

    #[test]
    fn a_folder_gone_since_shows_broken_and_may_stay_while_others_change() {
        let c = open_test_db();
        let f = fdb::create_folder(&c, None, "Private", 1).unwrap();
        add_tag(&c, "t1", "Home");
        assert_eq!(save(&c, vec![input(None, "Private", Some(f.id), Some("t1"))]).unwrap(), Ok(()));
        fdb::trash(&c, f.id, 2).unwrap();
        c.execute("DELETE FROM tags WHERE id = 't1'", []).unwrap();
        let l = list(&c).unwrap();
        assert!(l[0].broken);
        assert_eq!(l[0].folder_path, None);
        assert_eq!(l[0].tag, None);

        // Kept as it was, next to a new one: fine.
        let id = l[0].id.clone();
        assert_eq!(save(&c, vec![input(Some(&id), "Private", Some(f.id), Some("t1")), input(None, "Top", None, None)]).unwrap(), Ok(()));
        // A new entry cannot point at it.
        assert!(matches!(save(&c, vec![input(None, "Again", Some(f.id), None)]).unwrap(), Err(Invalid::Folder(_))));
        // Back from the trash: whole again.
        fdb::restore(&c, f.id, 3).unwrap();
        assert!(!list(&c).unwrap()[0].broken);
    }
}
