//! Which folders hold junk or deleted mail. Such folders are left out of the
//! search index, the deep indexer, image prefetching, push notifications and
//! thread lookups, so spam bodies are never fetched and their images never
//! confirm the address to the sender.
//!
//! One place decides, from two signals:
//! - the server's special-use flags (`\Junk`, `\Trash`, RFC 6154), kept per
//!   user when the folder list is synced, and
//! - the folder's leaf name, for servers without special-use, in the common
//!   English and a few other languages, with `/` or `.` as hierarchy separator
//!   (`Junk`, `INBOX.Junk`, `[Gmail]/Spam`, `Junk E-mail`, `Papperskorg`).

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, RwLock};

use rusqlite::Connection;

const NAMES: &[&str] = &[
    "trash", "junk", "spam", "bin", "deleted", "deleted items", "deleted messages",
    "junk e-mail", "junk email", "junk mail", "bulk mail",
    // sv, de, fr, es, nl, da/no
    "papperskorg", "skräppost", "borttaget", "borttagna objekt",
    "papierkorb", "gelöschte elemente", "corbeille", "pourriel", "indésirables",
    "papelera", "correo no deseado", "prullenbak", "ongewenste e-mail",
    "papirkurv", "uønsket e-post", "søppelpost",
];

/// By name alone (no flags known).
pub fn is_junk_or_trash_name(folder: &str) -> bool {
    let leaf = folder.rsplit(['/', '.']).next().unwrap_or(folder).trim().to_lowercase();
    NAMES.contains(&leaf.as_str())
}

/// Leaf names of trash folders (a subset of `NAMES`).
const TRASH_NAMES: &[&str] = &[
    "trash", "bin", "deleted", "deleted items", "deleted messages", "papperskorg", "borttaget", "borttagna objekt",
    "papierkorb", "gelöschte elemente", "corbeille", "papelera", "prullenbak", "papirkurv",
];

/// Whether the folder holds deleted mail: `\Trash` in its flags, or a trash name.
pub fn is_trash(folder: &str, flags_csv: &str) -> bool {
    let leaf = folder.rsplit(['/', '.']).next().unwrap_or(folder).trim().to_lowercase();
    flags_csv.split([',', ' ']).any(|f| f.eq_ignore_ascii_case("\\Trash")) || TRASH_NAMES.contains(&leaf.as_str())
}

/// The trash or the spam folder, the only folders that can be emptied in one go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emptiable {
    Trash,
    Spam,
}

fn has_flag(flags_csv: &str, flag: &str) -> bool {
    flags_csv.split([',', ' ']).any(|f| f.eq_ignore_ascii_case(flag))
}

/// Whether `folder` may be emptied, and as which: it carries `\\Trash` or
/// `\\Junk`, or else its whole name is one the trash or the spam folder goes
/// by ([`crate::folders::SpecialFolder`]'s names: "Deleted Items",
/// `INBOX.Trash`) and none of the account's own folders (`folders`: name and
/// flags; a shared mailbox's do not count, as for
/// [`crate::folders::special_folder_in`]) carries that flag. Unlike
/// [`is_junk_or_trash_name`], a leaf name is not enough (`Work/Trash`). Every
/// such name counts; the web app offers to empty only the one the server
/// names (`role`), and automatic emptying takes that one of several.
pub fn emptiable(folder: &str, folders: &[(String, String)]) -> Option<Emptiable> {
    use crate::folders::SpecialFolder;
    let flags = folders.iter().find(|(name, _)| name == folder).map_or("", |(_, f)| f.as_str());
    if has_flag(flags, "\\Trash") {
        return Some(Emptiable::Trash);
    }
    if has_flag(flags, "\\Junk") {
        return Some(Emptiable::Spam);
    }
    let name = folder.to_lowercase();
    let (kind, flag) = if SpecialFolder::Trash.whole_names().contains(&name.as_str()) {
        (Emptiable::Trash, "\\Trash")
    } else if SpecialFolder::Spam.whole_names().contains(&name.as_str()) {
        (Emptiable::Spam, "\\Junk")
    } else {
        return None;
    };
    (!folders.iter().any(|(n, f)| has_flag(f, flag) && !crate::shared_mailbox_names::is_shared(n))).then_some(kind)
}

/// Whether a `\`-flag list marks a junk or trash folder.
pub fn flags_mark_junk_or_trash(flags_csv: &str) -> bool {
    flags_csv
        .split([',', ' '])
        .any(|f| f.eq_ignore_ascii_case("\\Junk") || f.eq_ignore_ascii_case("\\Trash"))
}

/// Special-use junk/trash folders per user, from the last folder list.
static FLAGGED: LazyLock<RwLock<HashMap<String, HashSet<String>>>> = LazyLock::new(Default::default);

/// Record the folder list's flags for a user (called when folders are synced).
pub fn remember_flags<'a>(user_hash: &str, folders: impl IntoIterator<Item = (&'a str, &'a str)>) {
    let set: HashSet<String> = folders
        .into_iter()
        .filter(|(_, flags)| flags_mark_junk_or_trash(flags))
        .map(|(name, _)| name.to_string())
        .collect();
    FLAGGED.write().unwrap_or_else(|e| e.into_inner()).insert(user_hash.to_string(), set);
}

/// Load the flags from the user's cached folder list if not known yet.
pub fn load_flags(user_hash: &str, conn: &Connection) {
    if FLAGGED.read().unwrap_or_else(|e| e.into_inner()).contains_key(user_hash) {
        return;
    }
    let Ok(mut stmt) = conn.prepare("SELECT name, flags FROM folders") else { return };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) else {
        return;
    };
    let rows: Vec<(String, String)> = rows.flatten().collect();
    remember_flags(user_hash, rows.iter().map(|(n, f)| (n.as_str(), f.as_str())));
}

/// Whether this user's folder holds junk or deleted mail.
pub fn is_excluded(user_hash: &str, folder: &str) -> bool {
    is_junk_or_trash_name(folder)
        || FLAGGED
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(user_hash)
            .is_some_and(|s| s.contains(folder))
}

/// SQL condition (for `column`) that leaves out the user's junk and trash
/// folders, from the cached folder list (flags and names). Names are quoted
/// as SQL literals.
pub fn sql_not_excluded(conn: &Connection, column: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT name, flags FROM folders")
        && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
    {
        for (name, flags) in rows.flatten() {
            if flags_mark_junk_or_trash(&flags) || is_junk_or_trash_name(&name) {
                names.push(format!("'{}'", name.replace('\'', "''")));
            }
        }
    }
    // Folders not in the list yet still fall under the basic names.
    let basic = format!("lower({column}) NOT IN ('trash', 'junk', 'spam')");
    if names.is_empty() {
        basic
    } else {
        format!("({basic} AND {column} NOT IN ({}))", names.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for f in ["Spam", "[Gmail]/Trash", "INBOX.Junk", "Junk E-mail", "Papperskorg", "Deleted Items"] {
            assert!(is_junk_or_trash_name(f), "{f}");
        }
        for f in ["INBOX", "Nyhetsbrev", "Archive", "Projects/Spamfilter"] {
            assert!(!is_junk_or_trash_name(f), "{f}");
        }
    }

    #[test]
    fn emptiable_by_flag_or_whole_name() {
        let list = |items: &[(&str, &str)]| items.iter().map(|(n, f)| (n.to_string(), f.to_string())).collect::<Vec<_>>();
        let plain = list(&[("INBOX", ""), ("Trash", ""), ("junk", ""), ("Work/Trash", ""), ("firmware.bin", "")]);
        assert_eq!(emptiable("Trash", &plain), Some(Emptiable::Trash));
        assert_eq!(emptiable("junk", &plain), Some(Emptiable::Spam));
        assert_eq!(emptiable("[Gmail]/Trash", &plain), Some(Emptiable::Trash));
        for f in ["INBOX", "Work/Trash", "Clients/Spam", "Projekt/Borttaget", "firmware.bin"] {
            assert_eq!(emptiable(f, &plain), None, "{f}");
        }
        // Every folder under INBOX, no special-use: where Delete and Spam move to.
        let prefixed = list(&[("INBOX", ""), ("INBOX.Trash", ""), ("INBOX.Spam", "")]);
        assert_eq!(emptiable("INBOX.Trash", &prefixed), Some(Emptiable::Trash));
        assert_eq!(emptiable("INBOX.Spam", &prefixed), Some(Emptiable::Spam));

        let flagged = list(&[("Trash", ""), ("Gelöscht", "\\HasNoChildren,\\Trash"), ("Spam", "")]);
        assert_eq!(emptiable("Gelöscht", &flagged), Some(Emptiable::Trash));
        assert_eq!(emptiable("Trash", &flagged), None, "a leftover Trash beside the flagged one");
        assert_eq!(emptiable("Spam", &flagged), Some(Emptiable::Spam), "no folder is flagged \\Junk");

        // A shared mailbox's trash is not the account's.
        crate::shared_mailbox_names::note_owner("kind-team@example.com", 9601, "Team");
        let shared = list(&[("INBOX", ""), ("Trash", ""), ("shared/kind-team@example.com/Trash", "\\Trash")]);
        assert_eq!(emptiable("Trash", &shared), Some(Emptiable::Trash));
        crate::shared_mailbox_names::forget_owner("kind-team@example.com");
    }

    #[test]
    fn flags_and_sql() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE folders (name TEXT, flags TEXT);
             INSERT INTO folders VALUES ('Skräp', '\\HasNoChildren,\\Junk'), ('INBOX', ''), ('O''Brien', '\\Trash');",
        )
        .unwrap();
        load_flags("u1", &conn);
        assert!(is_excluded("u1", "Skräp"));
        assert!(!is_excluded("u1", "INBOX"));
        let sql = sql_not_excluded(&conn, "folder");
        assert!(sql.contains("'Skräp'") && sql.contains("'O''Brien'"), "{sql}");
        conn.execute_batch("CREATE TABLE messages (folder TEXT); INSERT INTO messages VALUES ('Skräp'), ('INBOX'), ('Trash');").unwrap();
        let n: i64 = conn
            .query_row(&format!("SELECT count(*) FROM messages WHERE {sql}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }
}
