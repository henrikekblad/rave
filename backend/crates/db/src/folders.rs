use rusqlite::{Connection, OptionalExtension, params};
use crate::{DbContext, DbError};
use serde::Serialize;

/// A cached IMAP folder, mirroring the `folders` table schema.
#[derive(Debug, Clone, Serialize)]
pub struct CachedFolder {
    pub name: String,
    pub delimiter: Option<String>,
    pub parent: Option<String>,
    pub flags: String,
    pub is_subscribed: bool,
    pub total_count: u32,
    pub unread_count: u32,
    pub uid_validity: u32,
    pub highest_modseq: u64,
}

/// Parameters for [`upsert_folder`].
pub struct UpsertFolderParams<'a> {
    pub name: &'a str,
    pub delimiter: Option<&'a str>,
    pub parent: Option<&'a str>,
    pub flags_csv: &'a str,
    pub is_subscribed: bool,
    pub total_count: u32,
    pub unread_count: u32,
    pub uid_validity: u32,
    pub highest_modseq: u64,
}

/// Insert or replace a folder row in the `folders` table.
pub fn upsert_folder(conn: &Connection, p: UpsertFolderParams) -> Result<(), DbError> {
    conn.execute(
        "INSERT OR REPLACE INTO folders
            (name, delimiter, parent, flags, is_subscribed,
             total_count, unread_count, uid_validity, highest_modseq, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
        params![
            p.name,
            p.delimiter,
            p.parent,
            p.flags_csv,
            p.is_subscribed as i32,
            p.total_count,
            p.unread_count,
            p.uid_validity,
            p.highest_modseq as i64,
        ],
    )
    .context("Failed to upsert folder")?;
    Ok(())
}

/// Insert a folder only if it doesn't already exist.
///
/// Uses `INSERT OR IGNORE` to avoid triggering `ON DELETE CASCADE` on the
/// messages table (which `INSERT OR REPLACE` would do since it is internally
/// a DELETE + INSERT).
pub fn insert_folder_if_new(
    conn: &Connection,
    folder_name: &str,
    delimiter: Option<&str>,
    flags_csv: &str,
) -> Result<(), DbError> {
    conn.execute(
        "INSERT OR IGNORE INTO folders
            (name, delimiter, flags, is_subscribed, updated_at)
         VALUES (?1, ?2, ?3, 1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
        params![folder_name, delimiter, flags_csv],
    )
    .context("Failed to insert folder")?;
    Ok(())
}

/// Return all cached folders, sorted alphabetically by name.
pub fn get_all_folders(conn: &Connection) -> Result<Vec<CachedFolder>, DbError> {
    let mut stmt = conn
        .prepare(
            "SELECT name, delimiter, parent, flags, is_subscribed,
                    total_count, unread_count, uid_validity, highest_modseq
             FROM folders
             ORDER BY name",
        )
        .context("Failed to prepare get_all_folders")?;

    let rows = stmt
        .query_map([], |row| {
            let is_subscribed_int: i32 = row.get(4)?;
            let highest_modseq_int: i64 = row.get(8)?;
            Ok(CachedFolder {
                name: row.get(0)?,
                delimiter: row.get(1)?,
                parent: row.get(2)?,
                flags: row.get(3)?,
                is_subscribed: is_subscribed_int != 0,
                total_count: row.get(5)?,
                unread_count: row.get(6)?,
                uid_validity: row.get(7)?,
                highest_modseq: highest_modseq_int as u64,
            })
        })
        .context("Failed to query folders")?;

    let mut folders = Vec::new();
    for row in rows {
        folders.push(row.context("Failed to read folder row")?);
    }
    Ok(folders)
}

/// Delete folders whose names are NOT in the provided `current_names` list.
/// Returns the number of deleted rows.
pub fn remove_stale_folders(
    conn: &Connection,
    current_names: &[String],
) -> Result<usize, DbError> {
    if current_names.is_empty() {
        // Delete all folders when the current list is empty.
        let deleted = conn
            .execute("DELETE FROM folders", [])
            .context("Failed to delete all folders")?;
        return Ok(deleted);
    }

    // Build a parameterized WHERE NOT IN clause.
    let placeholders: Vec<String> = (1..=current_names.len())
        .map(|i| format!("?{i}"))
        .collect();
    let sql = format!(
        "DELETE FROM folders WHERE name NOT IN ({})",
        placeholders.join(", ")
    );

    let params: Vec<&dyn rusqlite::types::ToSql> = current_names
        .iter()
        .map(|n| n as &dyn rusqlite::types::ToSql)
        .collect();

    let deleted = conn
        .execute(&sql, params.as_slice())
        .context("Failed to remove stale folders")?;

    Ok(deleted)
}

/// Touch `updated_at` on all folders so the folder-list cache TTL resets.
pub fn touch_all_folders(conn: &Connection) -> Result<(), DbError> {
    conn.execute(
        "UPDATE folders SET updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
        [],
    )
    .context("Failed to touch folders")?;
    Ok(())
}

/// Update only the uid_validity and total_count for a folder (without CASCADE side-effects).
/// Also touches `messages_updated_at` to mark when this folder's messages were last synced.
pub fn update_folder_status(
    conn: &Connection,
    name: &str,
    uid_validity: u32,
    total_count: u32,
) -> Result<(), DbError> {
    conn.execute(
        "UPDATE folders SET uid_validity = ?1, total_count = ?2, messages_updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE name = ?3",
        params![uid_validity, total_count, name],
    )
    .context("Failed to update folder status")?;
    Ok(())
}

/// Update folder sync metadata after a CONDSTORE or STATUS-based sync.
/// Sets highest_modseq, total_count, uid_validity, and touches messages_updated_at.
pub fn update_folder_sync_status(
    conn: &Connection,
    name: &str,
    uid_validity: u32,
    total_count: u32,
    highest_modseq: u64,
) -> Result<(), DbError> {
    conn.execute(
        "UPDATE folders SET uid_validity = ?1, total_count = ?2, highest_modseq = ?3,
                messages_updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE name = ?4",
        params![uid_validity, total_count, highest_modseq as i64, name],
    )
    .context("Failed to update folder sync status")?;
    Ok(())
}

/// Record a folder's UIDVALIDITY and message count from the server without
/// touching its messages cache state. Unlike `update_folder_sync_status`,
/// this neither marks the cache fresh nor stores `highest_modseq`: use it
/// when the folder's messages were not reconciled. A stored modseq would make
/// the next sync take the CONDSTORE path, which fetches everything above the
/// cached maximum UID.
pub fn update_folder_server_counts(
    conn: &Connection,
    name: &str,
    uid_validity: u32,
    total_count: u32,
) -> Result<(), DbError> {
    conn.execute(
        "UPDATE folders SET uid_validity = ?1, total_count = ?2 WHERE name = ?3",
        params![uid_validity, total_count, name],
    )
    .context("Failed to update folder server counts")?;
    Ok(())
}

/// Recompute and store the unread count for a folder from the messages table.
pub fn refresh_unread_count(conn: &Connection, folder_name: &str) -> Result<(), DbError> {
    let unread: u32 = conn
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE folder = ?1 AND flags NOT LIKE '%\\Seen%'",
            params![folder_name],
            |row| row.get(0),
        )
        .context("Failed to count unread messages")?;

    conn.execute(
        "UPDATE folders SET unread_count = ?1 WHERE name = ?2",
        params![unread, folder_name],
    )
    .context("Failed to update unread_count")?;

    Ok(())
}

/// Recompute the unread counts of every folder from the cached messages, as
/// the folder list and the app badge show them: except folders whose messages
/// cache was invalidated (`messages_updated_at IS NULL`), whose count was
/// adjusted by hand (`adjust_unread_count`) and is kept until the folder's
/// messages are synced from IMAP again.
pub fn refresh_unread_counts(conn: &Connection) -> Result<(), DbError> {
    for f in get_all_folders(conn)? {
        if !is_folder_messages_invalidated(conn, &f.name)? {
            refresh_unread_count(conn, &f.name)?;
        }
    }
    Ok(())
}

/// Overwrite a folder's total_count directly.
/// Used for Drafts where total_count should reflect thread count, not raw IMAP EXISTS.
pub fn set_folder_total_count(conn: &Connection, folder_name: &str, count: u32) -> Result<(), DbError> {
    conn.execute(
        "UPDATE folders SET total_count = ?1 WHERE name = ?2",
        params![count, folder_name],
    )
    .context("Failed to set total_count")?;
    Ok(())
}

/// Adjust a folder's unread count by a signed delta (positive to increase, negative to decrease).
/// Clamps to zero to avoid negative counts.
pub fn adjust_unread_count(conn: &Connection, folder_name: &str, delta: i32) -> Result<(), DbError> {
    conn.execute(
        "UPDATE folders SET unread_count = MAX(0, CAST(unread_count AS INTEGER) + ?1) WHERE name = ?2",
        params![delta, folder_name],
    )
    .context("Failed to adjust unread_count")?;
    Ok(())
}

/// Check whether any folder was updated within the last `max_age_secs` seconds.
/// Returns `true` if the cache is still fresh, `false` if stale or empty.
pub fn is_folder_cache_fresh(conn: &Connection, max_age_secs: u32) -> Result<bool, DbError> {
    let fresh: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM folders
                WHERE updated_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)
            )",
            params![format!("-{max_age_secs} seconds")],
            |row| row.get(0),
        )
        .context("Failed to check folder cache freshness")?;
    Ok(fresh)
}

/// Check whether a specific folder's messages were synced within the last `max_age_secs` seconds.
/// Uses `messages_updated_at` which is set by `update_folder_status` (message sync),
/// independent of `updated_at` which tracks folder-list sync.
pub fn is_folder_fresh(conn: &Connection, folder_name: &str, max_age_secs: u32) -> Result<bool, DbError> {
    let fresh: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM folders
                WHERE name = ?1 AND messages_updated_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?2)
            )",
            params![folder_name, format!("-{max_age_secs} seconds")],
            |row| row.get(0),
        )
        .context("Failed to check folder freshness")?;
    Ok(fresh)
}

/// Check whether a folder's messages cache has been invalidated
/// (i.e., `messages_updated_at IS NULL`), meaning its unread count was
/// manually adjusted and should not be recomputed from the messages table.
pub fn is_folder_messages_invalidated(conn: &Connection, folder_name: &str) -> Result<bool, DbError> {
    let invalidated: bool = conn
        .query_row(
            "SELECT messages_updated_at IS NULL FROM folders WHERE name = ?1",
            params![folder_name],
            |row| row.get(0),
        )
        .unwrap_or(false);
    Ok(invalidated)
}

/// Clear a folder's `messages_updated_at` so the next `is_folder_fresh` check
/// returns `false` and forces an IMAP resync.
pub fn invalidate_folder_freshness(conn: &Connection, folder_name: &str) -> Result<(), DbError> {
    conn.execute(
        "UPDATE folders SET messages_updated_at = NULL WHERE name = ?1",
        params![folder_name],
    )
    .context("Failed to invalidate folder freshness")?;
    Ok(())
}

/// Return a single folder by name, or `None` if not found.
pub fn get_folder(conn: &Connection, name: &str) -> Result<Option<CachedFolder>, DbError> {
    let result = conn.query_row(
        "SELECT name, delimiter, parent, flags, is_subscribed,
                total_count, unread_count, uid_validity, highest_modseq
         FROM folders
         WHERE name = ?1",
        params![name],
        |row| {
            let is_subscribed_int: i32 = row.get(4)?;
            let highest_modseq_int: i64 = row.get(8)?;
            Ok(CachedFolder {
                name: row.get(0)?,
                delimiter: row.get(1)?,
                parent: row.get(2)?,
                flags: row.get(3)?,
                is_subscribed: is_subscribed_int != 0,
                total_count: row.get(5)?,
                unread_count: row.get(6)?,
                uid_validity: row.get(7)?,
                highest_modseq: highest_modseq_int as u64,
            })
        },
    );

    match result {
        Ok(folder) => Ok(Some(folder)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(DbError::from(e).context("Failed to get folder")),
    }
}

/// Delete a folder and all its cached messages.
pub fn delete_folder_and_messages(conn: &Connection, folder_name: &str) -> Result<(), DbError> {
    super::write_atomic(conn, |conn| {
        conn.execute("DELETE FROM messages WHERE folder = ?1", params![folder_name])
            .context("Failed to delete folder messages")?;
        conn.execute("DELETE FROM folders WHERE name = ?1", params![folder_name])
            .context("Failed to delete folder")?;
        super::display_preferences::delete_folder_pin(conn, folder_name)
    })
}

/// Rename a folder in the cache, updating both folders and messages tables.
pub fn rename_folder_in_cache(conn: &Connection, old_name: &str, new_name: &str) -> Result<(), DbError> {
    super::write_atomic(conn, |conn| {
        let delimiter = get_folder(conn, old_name)?.and_then(|f| f.delimiter).filter(|d| !d.is_empty());
        let prefix = delimiter.as_ref().map(|d| format!("{old_name}{d}"));
        // Folder names are foreign keys of messages, and message keys of tags.
        // Check those relationships after all three tables have their new names.
        conn.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        for folder in get_all_folders(conn)? {
            if folder.name != old_name && !prefix.as_ref().is_some_and(|p| folder.name.starts_with(p)) {
                continue;
            }
            let path = format!("{new_name}{}", &folder.name[old_name.len()..]);
            let parent = delimiter.as_deref().and_then(|d| path.rsplit_once(d)).map(|(p, _)| p);
            conn.execute("UPDATE folders SET name = ?1, parent = ?3 WHERE name = ?2",
                params![path, folder.name, parent]).context("Failed to rename folder")?;
            conn.execute("UPDATE messages SET folder = ?1 WHERE folder = ?2",
                params![path, folder.name]).context("Failed to rename messages folder")?;
            conn.execute("UPDATE message_tags SET message_folder = ?1 WHERE message_folder = ?2",
                params![path, folder.name]).context("Failed to rename tagged folder")?;
        }
        super::display_preferences::rename_folder_pins(conn, old_name, new_name, delimiter.as_deref())
    })
}

/// Find a folder whose `flags` column contains the given attribute (e.g. `\Drafts`, `\Sent`).
/// Returns the folder name if found.
pub fn find_folder_by_attribute(conn: &Connection, attribute: &str) -> Result<Option<String>, DbError> {
    conn.query_row(
        "SELECT name FROM folders WHERE flags LIKE '%' || ?1 || '%' LIMIT 1",
        [attribute],
        |row| row.get(0),
    )
    .optional().map_err(DbError::from)
    
}

/// A folder with a role, as Gmail-style searches name it (`label:sent`,
/// `in:trash`): whatever the account calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialFolder {
    Inbox,
    Sent,
    Drafts,
    Spam,
    Trash,
}

impl SpecialFolder {
    /// The role a search word names (any case, `draft` or `drafts`, `spam`
    /// or `junk`), if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_lowercase().as_str() {
            "inbox" => Self::Inbox,
            "sent" => Self::Sent,
            "draft" | "drafts" => Self::Drafts,
            "spam" | "junk" => Self::Spam,
            "trash" => Self::Trash,
            _ => return None,
        })
    }

    /// The special-use flag (RFC 6154) of the role.
    fn flag(self) -> &'static str {
        match self {
            Self::Inbox => "",
            Self::Sent => "\\Sent",
            Self::Drafts => "\\Drafts",
            Self::Spam => "\\Junk",
            Self::Trash => "\\Trash",
        }
    }

    /// Whole names (lower case) the folder goes by on servers without
    /// special-use ([`crate::folder_kind::emptiable`] goes by them too).
    pub fn whole_names(self) -> &'static [&'static str] {
        self.names().0
    }

    /// Whole names (lower case) the folder goes by on servers without
    /// special-use, and the name used when the account has none of them.
    fn names(self) -> (&'static [&'static str], &'static str) {
        match self {
            Self::Inbox => (&["inbox"], "INBOX"),
            Self::Sent => (&["sent", "sent items", "sent messages", "sent mail", "[gmail]/sent mail", "inbox.sent"], "Sent"),
            Self::Drafts => (&["drafts", "draft", "[gmail]/drafts", "inbox.drafts"], "Drafts"),
            // "junk mail": Stalwart's, unflagged in its group folders.
            Self::Spam => (&["spam", "junk", "[gmail]/spam", "junk e-mail", "junk mail", "inbox.junk", "inbox.spam"], "Spam"),
            Self::Trash => (&["trash", "[gmail]/trash", "deleted items", "deleted messages", "inbox.trash"], "Trash"),
        }
    }
}

/// The account's folder for a role: the inbox is INBOX; any other the
/// folder carrying its special-use flag (so it is found in any language),
/// else one with a common name, else the plain English name (which then
/// holds nothing). A shared mailbox's folders, and any the mail server
/// shares (its stored namespaces), are never it.
pub fn special_folder(conn: &Connection, kind: SpecialFolder) -> Result<String, DbError> {
    let folders: Vec<(String, String)> = get_all_folders(conn)?.into_iter().map(|f| (f.name, f.flags)).collect();
    let ns = crate::namespaces::Namespaces::stored(conn);
    Ok(special_folder_in(&folders, kind, &ns).unwrap_or_else(|| kind.names().1.to_string()))
}

/// [`special_folder`] in a folder list (name and flags), without the plain
/// name: None when the account has no folder for the role. The one rule for
/// the trash and the spam folder: what Delete and Spam move to and what the
/// web app is told (`role` in `GET /api/folders`). Only the user's own
/// folders count: not a Rave shared mailbox's, nor one outside the personal
/// namespace (`ns`; another user's flagged Trash, a Stalwart group's).
pub fn special_folder_in(folders: &[(String, String)], kind: SpecialFolder, ns: &crate::namespaces::Namespaces) -> Option<String> {
    let names = kind.names().0;
    let own = || folders.iter().filter(|(n, _)| !crate::shared_mailbox_names::is_shared(n) && ns.personal(n));
    let flagged = (kind != SpecialFolder::Inbox)
        .then(|| own().find(|(_, flags)| flags.split([',', ' ']).any(|f| f.eq_ignore_ascii_case(kind.flag()))))
        .flatten();
    let named = || names.iter().find_map(|want| own().find(|(n, _)| n.to_lowercase() == *want));
    flagged.or_else(named).map(|(n, _)| n.clone())
}

/// `user_meta`: "1" when the user's mail server takes moves into its folder
/// flagged `\All` (Gmail's All Mail), "0" when it has such a folder that
/// does not (Dovecot's virtual plugin, a search over every folder that
/// refuses mail). Written when the folder list is read from the server.
const META_ALL_MAIL_MOVES: &str = "imap_all_mail_moves";

/// Whether the folder flagged `\All` can be an archive: the mail server is
/// Gmail (X-GM-EXT-1), where a move there only drops the Inbox label. Until
/// the folder list was read from the server once, yes, as before this was
/// asked (0.29.0): an Archive from a notification right after an update must
/// not make an Archive label on Gmail.
pub fn all_mail_takes_moves(conn: &Connection) -> bool {
    conn.query_row("SELECT value FROM user_meta WHERE key = ?1", [META_ALL_MAIL_MOVES], |r| r.get::<_, String>(0))
        .map_or(true, |v| v == "1")
}

/// Record [`all_mail_takes_moves`].
pub fn set_all_mail_takes_moves(conn: &Connection, takes: bool) -> Result<(), DbError> {
    conn.execute(
        "INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)",
        params![META_ALL_MAIL_MOVES, if takes { "1" } else { "0" }],
    )
    .context("Failed to save the mail server's All Mail")?;
    Ok(())
}

/// `user_meta`: the mail server's namespaces (NAMESPACE, RFC 2342) as
/// rave-mail stores them (`imap::namespace::Namespaces::to_stored`), written
/// when the folder list is read from the server; none for a server without
/// NAMESPACE.
const META_NAMESPACES: &str = "imap_namespaces";

/// The namespaces stored by [`set_namespaces_json`], if any.
pub fn namespaces_json(conn: &Connection) -> Option<String> {
    conn.query_row("SELECT value FROM user_meta WHERE key = ?1", [META_NAMESPACES], |r| r.get::<_, String>(0)).ok()
}

/// Store the server's namespaces, or forget them (`None`: the server has no NAMESPACE).
pub fn set_namespaces_json(conn: &Connection, json: Option<&str>) -> Result<(), DbError> {
    match json {
        Some(v) => conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)", params![META_NAMESPACES, v]),
        None => conn.execute("DELETE FROM user_meta WHERE key = ?1", [META_NAMESPACES]),
    }
    .context("Failed to save the mail server's namespaces")?;
    Ok(())
}

/// Whether mail in this folder was sent by the user, received, or is junk/trash
/// (special-use flags from the cached folder list, else the folder's name).
/// A shared mailbox's mail is neither: its correspondents are not the
/// member's own (nor for agents' contact lookups, nor kept after removal).
pub fn mail_direction(conn: &Connection, folder: &str) -> crate::contacts::MailDirection {
    use crate::contacts::MailDirection;
    if crate::shared_mailbox_names::is_shared(folder) {
        return MailDirection::Ignored;
    }
    let flags: String = conn
        .query_row("SELECT flags FROM folders WHERE name = ?1", [folder], |r| r.get(0))
        .unwrap_or_default();
    if crate::folder_kind::flags_mark_junk_or_trash(&flags) || crate::folder_kind::is_junk_or_trash_name(folder) {
        return MailDirection::Ignored;
    }
    let leaf = folder.rsplit(['/', '.']).next().unwrap_or(folder).to_lowercase();
    let sent_name = matches!(leaf.as_str(), "sent" | "sent items" | "sent messages" | "sent mail" | "skickat" | "skickade objekt");
    if flags.split([',', ' ']).any(|f| f.eq_ignore_ascii_case("\\Sent")) || sent_name {
        MailDirection::Sent
    } else {
        MailDirection::Received
    }
}

/// The account's trash folder (its IMAP name): where Delete files mail. As
/// [`special_folder`] finds it: the folder flagged `\Trash` (`[Gmail]/Trash`,
/// in any language), else a common name ("Deleted Items" on a server without
/// special-use), else "Trash"; never a shared mailbox's (issue #55).
pub fn trash_folder(conn: &rusqlite::Connection) -> String {
    special_folder(conn, SpecialFolder::Trash).unwrap_or_else(|_| "Trash".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::open_test_db;

    #[test]
    fn test_upsert_and_get_folders() {
        let conn = open_test_db();

        upsert_folder(&conn, UpsertFolderParams { name: "INBOX", delimiter: Some("/"), parent: None, flags_csv: "\\HasNoChildren", is_subscribed: true, total_count: 42, unread_count: 5, uid_validity: 100, highest_modseq: 200 })
            .unwrap();
        upsert_folder(&conn, UpsertFolderParams { name: "Sent", delimiter: Some("/"), parent: None, flags_csv: "\\Sent", is_subscribed: true, total_count: 10, unread_count: 0, uid_validity: 101, highest_modseq: 300 })
            .unwrap();

        let folders = get_all_folders(&conn).unwrap();
        assert_eq!(folders.len(), 2);

        // Sorted alphabetically: INBOX < Sent
        assert_eq!(folders[0].name, "INBOX");
        assert_eq!(folders[0].total_count, 42);
        assert_eq!(folders[0].unread_count, 5);
        assert!(folders[0].is_subscribed);

        assert_eq!(folders[1].name, "Sent");
        assert_eq!(folders[1].highest_modseq, 300);
    }

    #[test]
    fn a_shared_mailbox_teaches_no_addresses() {
        use crate::contacts::MailDirection;
        let conn = open_test_db();
        crate::shared_mailbox_names::note_owner("dir-team@example.com", 9701, "Team");
        assert!(mail_direction(&conn, "INBOX") == MailDirection::Received, "INBOX");
        assert!(mail_direction(&conn, "Sent") == MailDirection::Sent, "Sent");
        assert!(mail_direction(&conn, "shared/dir-team@example.com") == MailDirection::Ignored, "shared/dir-team@example.com");
        assert!(mail_direction(&conn, "shared/dir-team@example.com/Sent") == MailDirection::Ignored, "shared/dir-team@example.com/Sent");
        crate::shared_mailbox_names::forget_owner("dir-team@example.com");
    }

    #[test]
    fn test_upsert_updates_existing_folder() {
        let conn = open_test_db();

        upsert_folder(&conn, UpsertFolderParams { name: "INBOX", delimiter: Some("/"), parent: None, flags_csv: "\\HasNoChildren", is_subscribed: true, total_count: 10, unread_count: 2, uid_validity: 100, highest_modseq: 50 })
            .unwrap();

        // Upsert again with different counts.
        upsert_folder(&conn, UpsertFolderParams { name: "INBOX", delimiter: Some("/"), parent: None, flags_csv: "\\HasNoChildren", is_subscribed: true, total_count: 99, unread_count: 33, uid_validity: 100, highest_modseq: 75 })
            .unwrap();

        let folders = get_all_folders(&conn).unwrap();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].total_count, 99);
        assert_eq!(folders[0].unread_count, 33);
        assert_eq!(folders[0].highest_modseq, 75);
    }

    #[test]
    fn test_remove_stale_folders() {
        let conn = open_test_db();

        upsert_folder(&conn, UpsertFolderParams { name: "INBOX", delimiter: None, parent: None, flags_csv: "", is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 0, highest_modseq: 0 }).unwrap();
        upsert_folder(&conn, UpsertFolderParams { name: "Sent", delimiter: None, parent: None, flags_csv: "", is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 0, highest_modseq: 0 }).unwrap();
        upsert_folder(&conn, UpsertFolderParams { name: "Trash", delimiter: None, parent: None, flags_csv: "", is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 0, highest_modseq: 0 }).unwrap();

        // Keep only INBOX and Sent; Trash should be removed.
        let current = vec!["INBOX".to_string(), "Sent".to_string()];
        let deleted = remove_stale_folders(&conn, &current).unwrap();
        assert_eq!(deleted, 1);

        let folders = get_all_folders(&conn).unwrap();
        let names: Vec<&str> = folders.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"INBOX"));
        assert!(names.contains(&"Sent"));
        assert!(!names.contains(&"Trash"));
    }

    #[test]
    fn special_folders_by_flag_then_name() {
        let conn = open_test_db();
        // Nothing cached yet: the plain names.
        assert_eq!(special_folder(&conn, SpecialFolder::Sent).unwrap(), "Sent");
        assert_eq!(special_folder(&conn, SpecialFolder::Inbox).unwrap(), "INBOX");
        for (name, flags) in [
            ("INBOX", ""),
            ("Sent", ""),
            ("Skickat", "\\Sent"),
            ("[Gmail]/Drafts", ""),
            ("Junk E-mail", ""),
            ("Papperskorg", "\\HasNoChildren,\\Trash"),
        ] {
            insert_folder_if_new(&conn, name, Some("/"), flags).unwrap();
        }
        // The flag wins over a plain name; names are found in any case.
        assert_eq!(special_folder(&conn, SpecialFolder::Sent).unwrap(), "Skickat");
        assert_eq!(special_folder(&conn, SpecialFolder::Drafts).unwrap(), "[Gmail]/Drafts");
        assert_eq!(special_folder(&conn, SpecialFolder::Spam).unwrap(), "Junk E-mail");
        assert_eq!(special_folder(&conn, SpecialFolder::Trash).unwrap(), "Papperskorg");
        assert_eq!(SpecialFolder::from_name("DRAFT"), Some(SpecialFolder::Drafts));
        assert_eq!(SpecialFolder::from_name("junk"), Some(SpecialFolder::Spam));
        assert_eq!(SpecialFolder::from_name("archive"), None);
    }

    #[test]
    fn trash_folder_is_gmails_flagged_one_or_a_common_name() {
        let conn = open_test_db();
        assert_eq!(trash_folder(&conn), "Trash", "nothing cached: the plain name");
        // Gmail as the mail server (issue #55): its trash in any language.
        for (name, flags) in [
            ("INBOX", ""),
            ("[Gmail]/All Mail", "\\All"),
            ("[Gmail]/Sent Mail", "\\Sent"),
            ("[Gmail]/Spam", "\\Junk"),
            ("[Gmail]/Papperskorgen", "\\HasNoChildren,\\Trash"),
            ("Trash", ""),
        ] {
            insert_folder_if_new(&conn, name, Some("/"), flags).unwrap();
        }
        assert_eq!(trash_folder(&conn), "[Gmail]/Papperskorgen", "the flag wins over a leftover label");
        // A server without special-use: the common name.
        let plain = open_test_db();
        for name in ["INBOX", "Deleted Items"] {
            insert_folder_if_new(&plain, name, Some("/"), "").unwrap();
        }
        assert_eq!(trash_folder(&plain), "Deleted Items");
        // Courier, Cyrus and others put every folder under INBOX.
        let prefixed = open_test_db();
        for name in ["INBOX", "INBOX.Trash", "INBOX.Junk"] {
            insert_folder_if_new(&prefixed, name, Some("."), "").unwrap();
        }
        assert_eq!(trash_folder(&prefixed), "INBOX.Trash");
        assert_eq!(special_folder(&prefixed, SpecialFolder::Spam).unwrap(), "INBOX.Junk");
    }

    #[test]
    fn special_folder_in_has_no_plain_fallback() {
        let guess = crate::namespaces::Namespaces::guessed();
        let list = |items: &[(&str, &str)]| items.iter().map(|(n, f)| (n.to_string(), f.to_string())).collect::<Vec<_>>();
        assert_eq!(special_folder_in(&list(&[("INBOX", ""), ("Sent", "")]), SpecialFolder::Trash, &guess), None);
        let both = list(&[("Deleted Items", ""), ("Trash", "")]);
        // Not another user's flagged trash (Dovecot ACL share), wherever it sorts.
        let shared = list(&[("INBOX", ""), ("Bin", "\\Trash"), ("Shared Folders/family@example.com/Deleted Items", ""), ("shared/bob@example.com/Trash", "\\Trash")]);
        assert_eq!(special_folder_in(&shared[2..], SpecialFolder::Trash, &guess), None);
        assert_eq!(special_folder_in(&shared, SpecialFolder::Trash, &guess).as_deref(), Some("Bin"));
        assert_eq!(special_folder_in(&both, SpecialFolder::Trash, &guess).as_deref(), Some("Trash"), "in the order of the names");
    }

    #[test]
    fn namespaces_are_kept_until_forgotten() {
        let conn = open_test_db();
        assert_eq!(namespaces_json(&conn), None);
        set_namespaces_json(&conn, Some("{}")).unwrap();
        assert_eq!(namespaces_json(&conn).as_deref(), Some("{}"));
        set_namespaces_json(&conn, None).unwrap();
        assert_eq!(namespaces_json(&conn), None);
    }

    #[test]
    fn all_mail_takes_moves_until_told_otherwise() {
        let conn = open_test_db();
        assert!(all_mail_takes_moves(&conn), "not asked yet: as 0.29.0 did");
        set_all_mail_takes_moves(&conn, true).unwrap();
        assert!(all_mail_takes_moves(&conn));
        set_all_mail_takes_moves(&conn, false).unwrap();
        assert!(!all_mail_takes_moves(&conn));
    }
}
