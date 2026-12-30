//! Other accounts (see `crate::fetch`): the accounts, where fetching stands in
//! each of their folders, and the ledger of fetched messages.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};

use crate::{DbContext, DbError};

/// One connected account as stored (the password still encrypted).
#[derive(Debug, Clone)]
pub struct FetchAccount {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub port: u16,
    /// "tls", "starttls" or "plain".
    pub security: String,
    pub username: String,
    /// "password", "google" or "microsoft".
    pub auth: String,
    /// The password or OAuth refresh token, encrypted.
    pub password_enc: Vec<u8>,
    pub fetch_spam: bool,
    pub enabled: bool,
    pub apply_filters: bool,
    pub cleanup_days: Option<u32>,
    pub backfill_days: Option<u32>,
    pub local_login: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_ok_at: Option<i64>,
    pub last_error: Option<String>,
    pub last_error_code: Option<String>,
    pub last_error_at: Option<i64>,
    pub last_cleanup_at: Option<i64>,
    pub last_cleanup_moved: Option<u32>,
    /// Local folder fetched mail goes into instead of INBOX (APPEND; with
    /// LMTP and filters the Sieve script decides).
    pub deliver_folder: Option<String>,
    /// Mirror deletions here to the source on the next run (see `mirror`).
    pub mirror_deletes: String,
    /// When mirroring was turned on: deletions for good before stay.
    pub mirror_since: Option<i64>,
    /// Why mirroring could not go on at its last run with something to do
    /// (`mirror::blocked`), V123; `None`: nothing in the way.
    pub mirror_blocked: Option<String>,
    /// The folder at the source picked as its trash, for a server that
    /// marks none `\Trash` (V127); `None`: none picked.
    pub trash_folder: Option<String>,
    /// Send read, starred and answered back to the source after each fetch
    /// run (see `crate::fetch_flags`), V169; off by default.
    pub flags_to_source: bool,
    /// When that was turned on.
    pub flags_since: Option<i64>,
    /// Folders at the source that refused those changes: refusals in a row
    /// by folder name (V173). Empty: none.
    pub flags_refused: std::collections::BTreeMap<String, u32>,
    /// Bring read, starred and answered changed at the source here (see
    /// `crate::fetch_flags`, the other way), V174; off by default.
    pub flags_from_source: bool,
    /// The colour of the account's dot in the inbox (kept in user_meta, see
    /// `colour`): one of `colour::NAMED` or `colour::NONE`; `None`: automatic.
    pub colour: Option<String>,
    /// Scan its fetched inbox mail for spam when the server scans (kept in
    /// user_meta, see `spam_scan`); on unless the user turned it off.
    pub spam_scan: bool,
    /// "imap", or "jmap" for an account on a JMAP server (V178).
    pub protocol: String,
    /// A JMAP account's session resource URL (V178).
    pub jmap_url: Option<String>,
    /// The public client a Microsoft account signed in with (the device code
    /// flow, V180), renewed with it and no secret; `None`: the admin's app.
    pub oauth_client_id: Option<String>,
    /// The tenant that public client signed in at (renewals go there), V180.
    pub oauth_tenant: Option<String>,
}

/// Which accounts' fetched mail is left unscanned when the server scans for
/// spam (RSPAMD_SCAN, see `crate::fetch::spam_scan`). Kept in `user_meta`, no
/// column: one key, `fetch.spam_scan_off`, holds a JSON list of the ids of
/// the accounts the user turned it off for, so every account, a new one
/// too, is scanned until then.
pub mod spam_scan {
    use std::collections::HashSet;

    use rusqlite::{Connection, OptionalExtension};

    const META_KEY: &str = "fetch.spam_scan_off";

    /// The accounts not scanned. A broken value reads as none (all scanned).
    pub fn off(conn: &Connection) -> Result<HashSet<i64>, rusqlite::Error> {
        let raw: Option<String> = conn.query_row("SELECT value FROM user_meta WHERE key = ?1", [META_KEY], |r| r.get(0)).optional()?;
        Ok(raw.and_then(|r| serde_json::from_str::<Vec<i64>>(&r).ok()).unwrap_or_default().into_iter().collect())
    }

    fn save(conn: &Connection, ids: &HashSet<i64>) -> Result<(), rusqlite::Error> {
        if ids.is_empty() {
            conn.execute("DELETE FROM user_meta WHERE key = ?1", [META_KEY])?;
            return Ok(());
        }
        let mut sorted: Vec<i64> = ids.iter().copied().collect();
        sorted.sort_unstable();
        let json = serde_json::to_string(&sorted).unwrap_or_else(|_| "[]".into());
        conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)", [META_KEY, json.as_str()])?;
        Ok(())
    }

    /// Turn scanning of an account's mail on or off.
    pub fn set(conn: &Connection, id: i64, scan: bool) -> Result<(), rusqlite::Error> {
        let mut ids = off(conn)?;
        let changed = if scan { ids.remove(&id) } else { ids.insert(id) };
        if changed {
            save(conn, &ids)?;
        }
        Ok(())
    }

    /// Forgets a removed account, so an account that gets its id later is scanned.
    pub fn forget(conn: &Connection, id: i64) -> Result<(), rusqlite::Error> {
        set(conn, id, true)
    }
}

/// The colour of an account's dot on message rows. Kept in `user_meta`, no
/// column: one key, `display.account_colours`, holds a JSON map from account
/// id to its setting ("none" or a name; automatic accounts are left out).
/// The mailbox's own colour is `display.mailbox_colour` (display settings).
/// The names are the calendar's colours (frontend calendarUtils `EVENT_COLORS`).
pub mod colour {
    use std::collections::HashMap;

    use rusqlite::{Connection, OptionalExtension};

    use crate::{DbContext, DbError};

    const META_KEY: &str = "display.account_colours";

    /// Picked by the browser: one no other account has.
    pub const AUTO: &str = "auto";
    /// No dot for this account.
    pub const NONE: &str = "none";
    pub const NAMED: &[&str] = &["blue", "green", "purple", "teal", "pink", "yellow", "red", "orange"];

    /// Whether `value` is a setting the API takes ("auto", "none" or a name).
    pub fn valid(value: &str) -> bool {
        value == AUTO || value == NONE || NAMED.contains(&value)
    }

    /// The colours picked, by account id. A broken or unknown value reads
    /// as automatic.
    pub fn all(conn: &Connection) -> Result<HashMap<i64, String>, DbError> {
        let raw: Option<String> = conn
            .query_row("SELECT value FROM user_meta WHERE key = ?1", [META_KEY], |r| r.get(0))
            .optional()
            .context("read account colours")?;
        let map: HashMap<String, String> = raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
        Ok(map
            .into_iter()
            .filter_map(|(id, c)| Some((id.parse().ok()?, c)))
            .filter(|(_, c): &(i64, String)| valid(c) && c != AUTO)
            .collect())
    }

    fn save(conn: &Connection, map: &HashMap<i64, String>) -> Result<(), DbError> {
        let json = serde_json::to_string(&map.iter().map(|(k, v)| (k.to_string(), v)).collect::<HashMap<_, _>>())
            .context("write account colours")?;
        conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)", [META_KEY, json.as_str()])
            .map(|_| ())
            .context("write account colours")
    }

    /// Sets an account's colour (a setting checked by the caller; "auto"
    /// removes it from the map).
    pub(super) fn set(conn: &Connection, id: i64, value: &str) -> Result<(), DbError> {
        let mut map = all(conn)?;
        if value == AUTO {
            map.remove(&id);
        } else {
            map.insert(id, value.to_string());
        }
        save(conn, &map)
    }

    /// Forgets a removed account's colour, so an account that gets its id later starts automatic.
    pub(super) fn forget(conn: &Connection, id: i64) -> Result<(), DbError> {
        let mut map = all(conn)?;
        if map.remove(&id).is_some() {
            save(conn, &map)?;
        }
        Ok(())
    }
}

/// Levels of "delete at the source too" (`fetch_accounts.mirror_deletes`, V119).
pub mod mirror {
    /// Nothing is mirrored (the default).
    pub const OFF: &str = "off";
    /// Deleted for good here (Delete forever, the Trash emptied).
    pub const DELETED: &str = "deleted";
    /// Also moved to the Trash here.
    pub const TRASH: &str = "trash";

    pub fn valid(level: &str) -> bool {
        [OFF, DELETED, TRASH].contains(&level)
    }

    /// Why nothing is mirrored (`fetch_accounts.mirror_blocked`, V123).
    pub mod blocked {
        /// The other account marks no folder `\Trash`.
        pub const NO_TRASH: &str = "no_trash";
        /// The server offers neither MOVE nor UIDPLUS.
        pub const NO_MOVE: &str = "no_move";
        /// The folder picked as the trash (`trash_folder`) is gone at the source.
        pub const TRASH_MISSING: &str = "trash_missing";
    }
}

/// Settled ledger results (`fetch_ledger.mirror_result`, V123) that neither
/// mirroring nor removing imported mail at the source act on.
pub mod settled {
    /// In the Trash here when mirroring (or its Trash level) was turned on.
    pub const TRASHED_BEFORE: &str = "trashed_before";
    /// Fetched from the account's old server or login.
    pub const STALE: &str = "stale";
}

impl FetchAccount {
    /// Signed in with a provider's OAuth (Google, Microsoft), not a password
    /// or an API token: its access token is fetched before each connection.
    pub fn is_oauth(&self) -> bool {
        !matches!(self.auth.as_str(), "password" | "token")
    }

    /// Whether its mail is delivered into `folder`: the per-account entries
    /// of a folder. That is its "deliver to folder", else the inbox. With
    /// filters on (LMTP), the Sieve script decides where fetched mail goes
    /// and the folder is where the account's mail is filed: mail no rule
    /// files stays in the inbox, so such an account delivers into both.
    pub fn delivers_into(&self, folder: &str) -> bool {
        let inbox = folder.eq_ignore_ascii_case("INBOX");
        match self.deliver_folder.as_deref().filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case("INBOX")) {
            Some(own) => own == folder || (inbox && self.apply_filters),
            None => inbox,
        }
    }
}

/// The settings of an account, as saved from Settings.
#[derive(Debug, Clone)]
pub struct AccountFields {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub security: String,
    pub username: String,
    pub auth: String,
    pub fetch_spam: bool,
    pub enabled: bool,
    pub apply_filters: bool,
    pub cleanup_days: Option<u32>,
    pub backfill_days: Option<u32>,
    pub local_login: String,
    pub deliver_folder: Option<String>,
    /// A `mirror` level; `None` keeps the saved one (off for a new account).
    pub mirror_deletes: Option<String>,
    /// Send read, starred and answered back to the source; `None` keeps the
    /// saved setting (off for a new account).
    pub flags_to_source: Option<bool>,
    /// Bring read, starred and answered changed at the source here; `None`
    /// keeps the saved setting (off for a new account).
    pub flags_from_source: Option<bool>,
}

const COLUMNS: &str = "id, name, host, port, security, username, auth, password_enc, fetch_spam, enabled, apply_filters,
     cleanup_days, backfill_days, local_login, created_at, updated_at, last_ok_at, last_error, last_error_code,
     last_error_at, last_cleanup_at, last_cleanup_moved, deliver_folder, mirror_deletes, mirror_since, mirror_blocked, trash_folder,
     flags_to_source, flags_since, flags_refused, flags_from_source, protocol, jmap_url, oauth_client_id, oauth_tenant";

fn row_to_account(row: &rusqlite::Row<'_>) -> rusqlite::Result<FetchAccount> {
    Ok(FetchAccount {
        id: row.get(0)?,
        name: row.get(1)?,
        host: row.get(2)?,
        port: row.get(3)?,
        security: row.get(4)?,
        username: row.get(5)?,
        auth: row.get(6)?,
        password_enc: row.get(7)?,
        fetch_spam: row.get::<_, i64>(8)? != 0,
        enabled: row.get::<_, i64>(9)? != 0,
        apply_filters: row.get::<_, i64>(10)? != 0,
        cleanup_days: row.get(11)?,
        backfill_days: row.get(12)?,
        local_login: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        last_ok_at: row.get(16)?,
        last_error: row.get(17)?,
        last_error_code: row.get(18)?,
        last_error_at: row.get(19)?,
        last_cleanup_at: row.get(20)?,
        last_cleanup_moved: row.get(21)?,
        deliver_folder: row.get(22)?,
        mirror_deletes: row.get(23)?,
        mirror_since: row.get(24)?,
        mirror_blocked: row.get(25)?,
        trash_folder: row.get(26)?,
        flags_to_source: row.get::<_, i64>(27)? != 0,
        flags_since: row.get(28)?,
        flags_refused: row.get::<_, Option<String>>(29)?.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default(),
        flags_from_source: row.get::<_, i64>(30)? != 0,
        protocol: row.get(31)?,
        jmap_url: row.get(32)?,
        oauth_client_id: row.get(33)?,
        oauth_tenant: row.get(34)?,
        // Filled in from user_meta by the callers (`with_colours`).
        colour: None,
        spam_scan: true,
    })
}

/// The accounts with their dot colours and spam scanning from user_meta
/// (see `colour` and `spam_scan`).
fn with_colours(conn: &Connection, mut accounts: Vec<FetchAccount>) -> Result<Vec<FetchAccount>, DbError> {
    if accounts.is_empty() {
        return Ok(accounts);
    }
    let mut colours = colour::all(conn)?;
    let unscanned = spam_scan::off(conn).context("read spam scanning")?;
    for a in &mut accounts {
        a.colour = colours.remove(&a.id);
        a.spam_scan = !unscanned.contains(&a.id);
    }
    Ok(accounts)
}

pub fn list_accounts(conn: &Connection) -> Result<Vec<FetchAccount>, DbError> {
    let mut stmt = conn
        .prepare(&format!("SELECT {COLUMNS} FROM fetch_accounts ORDER BY id"))
        .context("list fetch accounts")?;
    let rows = stmt.query_map([], row_to_account).context("list fetch accounts")?;
    with_colours(conn, rows.collect::<Result<Vec<_>, _>>().context("list fetch accounts")?)
}

pub fn get_account(conn: &Connection, id: i64) -> Result<Option<FetchAccount>, DbError> {
    let account = conn
        .query_row(&format!("SELECT {COLUMNS} FROM fetch_accounts WHERE id = ?1"), [id], row_to_account)
        .optional()
        .context("get fetch account")?;
    Ok(with_colours(conn, account.into_iter().collect())?.pop())
}

pub fn insert_account(conn: &Connection, f: &AccountFields, password_enc: &[u8], now: i64) -> Result<i64, DbError> {
    let level = f.mirror_deletes.as_deref().unwrap_or(mirror::OFF);
    let since = (level != mirror::OFF).then_some(now);
    let flags = f.flags_to_source.unwrap_or(false);
    let flags_in = f.flags_from_source.unwrap_or(false);
    conn.execute(
        "INSERT INTO fetch_accounts (name, host, port, security, username, password_enc, fetch_spam, enabled,
             apply_filters, cleanup_days, backfill_days, local_login, created_at, updated_at, auth, deliver_folder,
             mirror_deletes, mirror_since, flags_to_source, flags_since, flags_from_source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
        params![
            f.name, f.host, f.port, f.security, f.username, password_enc, f.fetch_spam, f.enabled,
            f.apply_filters, f.cleanup_days, f.backfill_days, f.local_login, now, f.auth, f.deliver_folder,
            level, since, flags, flags.then_some(now), flags_in
        ],
    )
    .context("insert fetch account")?;
    Ok(conn.last_insert_rowid())
}

/// Save an account's settings; `password_enc` only when a new password was
/// given. A changed server or login starts the account over (only new mail
/// from now on), since the folder state belongs to the old one; the ledger
/// rows of the old one are settled as `stale`, so neither mirroring nor
/// removing imported mail at the source looks for them on the new one, and
/// the trash folder picked on the old one is forgotten.
/// Turning mirroring on notes the time (deletions for good before it stay at
/// the source) and settles what is in the Trash here then
/// ([`settle_trashed_before`]), as does turning its Trash level on.
/// Turning on sending read, starred and answered back takes the state here
/// as the starting point ([`crate::fetch_flags::start`]); turning it off,
/// or a changed server or login, forgets the folders that refused it.
/// Turning bringing them here off, or a changed server or login, forgets
/// where looking at the source stood ([`crate::fetch_flags_in::forget_marks`]):
/// on again, only what changes from then on comes.
/// Returns whether the account exists.
pub fn update_account(
    conn: &Connection,
    id: i64,
    f: &AccountFields,
    password_enc: Option<&[u8]>,
    now: i64,
) -> Result<bool, DbError> {
    crate::write_atomic(conn, |conn| update_account_in(conn, id, f, password_enc, now))
}

fn update_account_in(
    conn: &Connection,
    id: i64,
    f: &AccountFields,
    password_enc: Option<&[u8]>,
    now: i64,
) -> Result<bool, DbError> {
    let Some(old) = get_account(conn, id)? else { return Ok(false) };
    let level = f.mirror_deletes.clone().unwrap_or_else(|| old.mirror_deletes.clone());
    let since = match (old.mirror_deletes.as_str(), level.as_str()) {
        (_, mirror::OFF) => None,
        (mirror::OFF, _) => Some(now),
        _ => old.mirror_since.or(Some(now)),
    };
    let flags = f.flags_to_source.unwrap_or(old.flags_to_source);
    let flags_since = match (old.flags_to_source, flags) {
        (_, false) => None,
        (false, true) => Some(now),
        (true, true) => old.flags_since.or(Some(now)),
    };
    let flags_in = f.flags_from_source.unwrap_or(old.flags_from_source);
    conn.execute(
        "UPDATE fetch_accounts SET name = ?2, host = ?3, port = ?4, security = ?5, username = ?6,
             fetch_spam = ?7, enabled = ?8, apply_filters = ?9, cleanup_days = ?10,
             backfill_days = COALESCE(?11, backfill_days), local_login = ?12, updated_at = ?13,
             password_enc = COALESCE(?14, password_enc), auth = ?15, deliver_folder = ?16,
             mirror_deletes = ?17, mirror_since = ?18, flags_to_source = ?19, flags_since = ?20,
             flags_from_source = ?21
         WHERE id = ?1",
        params![
            id, f.name, f.host, f.port, f.security, f.username, f.fetch_spam, f.enabled, f.apply_filters,
            f.cleanup_days, f.backfill_days, f.local_login, now, password_enc, f.auth, f.deliver_folder,
            level, since, flags, flags_since, flags_in
        ],
    )
    .context("update fetch account")?;
    let repointed = !old.host.eq_ignore_ascii_case(&f.host) || old.username != f.username;
    if repointed || old.port != f.port {
        conn.execute("DELETE FROM fetch_folders WHERE account_id = ?1", [id])
            .context("reset fetch folders")?;
        // A JMAP account's numbering belongs to the mailboxes of the old one.
        crate::jmap_uids::forget(conn, id)?;
    }
    if repointed {
        settle_stale(conn, id, now)?;
        set_trash_folder(conn, id, None)?;
    }
    if level == mirror::OFF || repointed {
        set_mirror_blocked(conn, id, None)?;
    }
    if !flags || !old.flags_to_source || repointed {
        set_flags_refused(conn, id, &std::collections::BTreeMap::new())?;
    }
    let was_trash = old.mirror_deletes == mirror::TRASH;
    if (old.mirror_deletes == mirror::OFF && level != mirror::OFF) || (!was_trash && level == mirror::TRASH) {
        settle_trashed_before(conn, id, now)?;
    }
    if flags && !old.flags_to_source {
        crate::fetch_flags::start(conn, id)?;
    }
    if !flags_in || repointed || old.port != f.port {
        crate::fetch_flags_in::forget_marks(conn, id)?;
    }
    Ok(true)
}

/// The account's server or login changed: its ledger rows describe messages
/// of the old one. Every row not settled yet is settled as `stale` (also
/// import rows, `gmuid:` keys included, and a queued batch's), so nothing is
/// looked for by Message-ID or UID on the new server; a running batch of
/// removing imported mail at the source stops.
pub fn settle_stale(conn: &Connection, account_id: i64, now: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE fetch_ledger SET mirrored_at = ?2, mirror_result = ?3, cleanup_queued = NULL
         WHERE account_id = ?1 AND (mirrored_at IS NULL OR mirror_result LIKE 'skipped:%' OR cleanup_queued IS NOT NULL)",
        params![account_id, now, settled::STALE],
    )
    .context("settle old server")?;
    conn.execute(
        "UPDATE import_cleanups SET state = 'error', last_error = 'The account was pointed at another server or login', finished_at = ?2,
             updated_at = ?2, wait_until = NULL
         WHERE account_id = ?1 AND state = 'running'",
        params![account_id, now],
    )
    .map(|_| ())
    .context("settle old server")
}

/// Mirroring (or its Trash level) was turned on: what is in the Trash here
/// now was put there before, when moving to the Trash was not meant to reach
/// the source. Its ledger rows are settled as `trashed_before`, so neither
/// the Trash level nor its later removal from the Trash (an emptied Trash, a
/// deletion record dated after `mirror_since`) mirrors it. Read from Rave's
/// cache; when a Trash folder is not fully cached, every row without a copy
/// cached outside the Trash is settled too (the Trash may hold it), copies
/// that are another account's (`MirrorOwners`) not counting.
pub fn settle_trashed_before(conn: &Connection, account_id: i64, now: i64) -> Result<usize, DbError> {
    let folders = crate::folders::get_all_folders(conn)?;
    let trash: Vec<String> = folders.iter().filter(|f| crate::folder_kind::is_trash(&f.name, &f.flags)).map(|f| f.name.clone()).collect();
    if trash.is_empty() {
        return Ok(0);
    }
    let incomplete: HashSet<String> = incompletely_cached_folders(conn)?.into_iter().collect();
    let partial = trash.iter().any(|t| incomplete.contains(t));
    let marks = (0..trash.len()).map(|i| format!("?{}", i + 4)).collect::<Vec<_>>().join(", ");
    let rule = if partial {
        format!("NOT EXISTS (SELECT 1 FROM messages m WHERE m.message_id = l.message_key AND m.folder NOT IN ({marks}))")
    } else {
        format!("EXISTS (SELECT 1 FROM messages m WHERE m.message_id = l.message_key AND m.folder IN ({marks}))")
    };
    let sql = format!(
        "UPDATE fetch_ledger AS l SET mirrored_at = ?2, mirror_result = ?3
         WHERE l.account_id = ?1 AND l.mirrored_at IS NULL AND l.gm_msgid IS NULL AND l.message_key NOT LIKE 'gmuid:%' AND l.message_key NOT LIKE 'imp:%' AND {rule}"
    );
    let mut args: Vec<&dyn rusqlite::ToSql> = vec![&account_id, &now, &settled::TRASHED_BEFORE];
    args.extend(trash.iter().map(|t| t as &dyn rusqlite::ToSql));
    let mut n = conn.execute(&sql, args.as_slice()).context("settle trashed before")?;
    if !partial {
        return Ok(n);
    }
    // Copies left outside the Trash that may all be other accounts' (in Sent,
    // or in a folder another account delivers into): asked one by one.
    let owners = MirrorOwners::load(conn, account_id)?;
    let theirs: Vec<String> = folders
        .iter()
        .filter(|f| is_sent_folder(&f.name, &f.flags) || owners.other_accounts.values().any(|a| a.delivers_into(&f.name)))
        .map(|f| f.name.clone())
        .collect();
    let list = |from: usize, n: usize| (from..from + n).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
    let (trash_marks, their_marks) = (list(2, trash.len()), list(2 + trash.len(), theirs.len().max(1)));
    let outside = format!("SELECT 1 FROM messages m WHERE m.message_id = l.message_key AND m.folder NOT IN ({trash_marks})");
    let sql = format!(
        "SELECT l.id, l.message_key, l.result, l.remote_folder FROM fetch_ledger l
         WHERE l.account_id = ?1 AND l.mirrored_at IS NULL AND l.gm_msgid IS NULL AND l.message_key NOT LIKE 'gmuid:%' AND l.message_key NOT LIKE 'imp:%'
           AND EXISTS ({outside}) AND NOT EXISTS ({outside} AND m.folder NOT IN ({their_marks}))"
    );
    let none = String::new();
    let mut args: Vec<&dyn rusqlite::ToSql> = vec![&account_id];
    args.extend(trash.iter().map(|t| t as &dyn rusqlite::ToSql));
    if theirs.is_empty() {
        args.push(&none);
    } else {
        args.extend(theirs.iter().map(|t| t as &dyn rusqlite::ToSql));
    }
    let rows: Vec<(i64, String, String, String)> = conn
        .prepare(&sql)
        .and_then(|mut stmt| stmt.query_map(args.as_slice(), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect())
        .context("settle trashed before")?;
    for (id, key, result, remote_folder) in rows {
        if owners.blocking_copy(conn, &key, &trash, MirrorOwners::waives_sent(&result, &remote_folder))?.is_none() {
            n += conn
                .execute("UPDATE fetch_ledger SET mirrored_at = ?2, mirror_result = ?3 WHERE id = ?1", params![id, now, settled::TRASHED_BEFORE])
                .context("settle trashed before")?;
        }
    }
    Ok(n)
}

/// Note why mirroring cannot go on (`mirror::blocked`), or `None`.
pub fn set_mirror_blocked(conn: &Connection, account_id: i64, why: Option<&str>) -> Result<(), DbError> {
    conn.execute("UPDATE fetch_accounts SET mirror_blocked = ?2 WHERE id = ?1", params![account_id, why])
        .map(|_| ())
        .context("mirror status")
}

/// Note the folders at the source that refused read, starred and answered
/// (refusals in a row by folder, see `FetchAccount::flags_refused`); empty
/// clears it.
pub fn set_flags_refused(conn: &Connection, account_id: i64, refused: &std::collections::BTreeMap<String, u32>) -> Result<(), DbError> {
    let json = (!refused.is_empty()).then(|| serde_json::to_string(refused).unwrap_or_default());
    conn.execute("UPDATE fetch_accounts SET flags_refused = ?2 WHERE id = ?1", params![account_id, json])
        .map(|_| ())
        .context("flags refused")
}

/// Sets the colour of an account's dot (a `colour` setting, checked by the
/// caller); returns whether the account exists.
pub fn set_colour(conn: &Connection, account_id: i64, value: &str) -> Result<bool, DbError> {
    let exists: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM fetch_accounts WHERE id = ?1)", [account_id], |r| r.get(0))
        .context("set account colour")?;
    if exists {
        colour::set(conn, account_id, value)?;
    }
    Ok(exists)
}

/// Note the folder at the source picked as its trash, or `None`.
pub fn set_trash_folder(conn: &Connection, account_id: i64, folder: Option<&str>) -> Result<(), DbError> {
    conn.execute("UPDATE fetch_accounts SET trash_folder = ?2 WHERE id = ?1", params![account_id, folder])
        .map(|_| ())
        .context("trash folder")
}

/// Insert an account whose secret is sealed for its id (known only after the
/// insert), in one transaction.
pub fn insert_account_sealed(
    conn: &Connection,
    f: &AccountFields,
    seal: impl Fn(i64) -> Vec<u8>,
    now: i64,
) -> Result<i64, DbError> {
    insert_sealed(conn, f, None, seal, now)
}

/// [`insert_account_sealed`] for an account on a JMAP server, whose session
/// resource is at `jmap_url` (`f.auth`: "password" or "token").
pub fn insert_jmap_account_sealed(
    conn: &Connection,
    f: &AccountFields,
    jmap_url: &str,
    seal: impl Fn(i64) -> Vec<u8>,
    now: i64,
) -> Result<i64, DbError> {
    insert_sealed(conn, f, Some(jmap_url), seal, now)
}

fn insert_sealed(conn: &Connection, f: &AccountFields, jmap_url: Option<&str>, seal: impl Fn(i64) -> Vec<u8>, now: i64) -> Result<i64, DbError> {
    let tx = crate::write_tx(conn).context("insert fetch account")?;
    let id = insert_account(&tx, f, &[], now)?;
    tx.execute("UPDATE fetch_accounts SET password_enc = ?2 WHERE id = ?1", params![id, seal(id)])
        .context("insert fetch account")?;
    if let Some(url) = jmap_url {
        tx.execute("UPDATE fetch_accounts SET protocol = 'jmap', jmap_url = ?2 WHERE id = ?1", params![id, url])
            .context("insert fetch account")?;
    }
    tx.commit().context("insert fetch account")?;
    Ok(id)
}

/// Point a JMAP account at another session resource (its sign-in settings
/// changed); the caller saved the host it is on with [`update_account`],
/// which starts the account over when that changed.
pub fn set_jmap_url(conn: &Connection, id: i64, url: &str) -> Result<(), DbError> {
    conn.execute("UPDATE fetch_accounts SET jmap_url = ?2 WHERE id = ?1 AND protocol = 'jmap'", params![id, url])
        .map(|_| ())
        .context("jmap url")
}

/// Which client an OAuth account signed in with: a public client's id and
/// its tenant (the device code flow), or `None` for the admin's app. Set
/// with each sign-in, so signing in again the other way renews with the
/// right client.
pub fn set_oauth_client(conn: &Connection, id: i64, client: Option<(&str, &str)>) -> Result<(), DbError> {
    let (client_id, tenant) = client.map_or((None, None), |(c, t)| (Some(c), Some(t)));
    conn.execute("UPDATE fetch_accounts SET oauth_client_id = ?2, oauth_tenant = ?3 WHERE id = ?1", params![id, client_id, tenant])
        .map(|_| ())
        .context("oauth client")
}

/// Replace an account's stored secret, only if it is still `old`
/// (compare-and-set: a concurrent change wins). Returns whether it was replaced.
pub fn replace_secret(conn: &Connection, id: i64, old: &[u8], new: &[u8]) -> Result<bool, DbError> {
    let n = conn
        .execute("UPDATE fetch_accounts SET password_enc = ?3 WHERE id = ?1 AND password_enc = ?2", params![id, old, new])
        .context("replace secret")?;
    Ok(n == 1)
}

pub fn delete_account(conn: &Connection, id: i64) -> Result<bool, DbError> {
    // The ledger and folder state go with it (ON DELETE CASCADE).
    let n = conn.execute("DELETE FROM fetch_accounts WHERE id = ?1", [id]).context("delete fetch account")?;
    colour::forget(conn, id)?;
    spam_scan::forget(conn, id).context("delete fetch account")?;
    // Its Activity log goes too.
    crate::activity_log::clear_source(conn, crate::activity_log::source::ACCOUNT, &id.to_string())?;
    Ok(n > 0)
}

/// What happens to the rest of a connected account when it is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdentityChoice {
    /// It stays as an address of the user's own mailbox (default server).
    #[default]
    Keep,
    /// It is removed too (the default identity is always kept).
    Delete,
}

/// Remove a connected account with its fetch state and ledger. Its
/// identities are kept (unlinked) or removed, and identities that sent
/// through it go back to the default server. A linked Google calendar
/// connection is unlinked here (the caller disconnects it first when asked).
/// Local mail is never touched.
pub fn delete_account_with(conn: &Connection, id: i64, identities: IdentityChoice) -> Result<bool, DbError> {
    let tx = crate::write_tx(conn).context("delete fetch account")?;
    tx.execute("DELETE FROM identity_smtp WHERE mode = 'account' AND account_id = ?1", [id])
        .context("delete fetch account")?;
    if identities == IdentityChoice::Delete {
        tx.execute("DELETE FROM identities WHERE account_id = ?1 AND is_default = 0", [id])
            .context("delete fetch account")?;
    }
    tx.execute("UPDATE identities SET account_id = NULL WHERE account_id = ?1", [id])
        .context("delete fetch account")?;
    tx.execute("UPDATE google_accounts SET fetch_account_id = NULL WHERE fetch_account_id = ?1", [id])
        .context("delete fetch account")?;
    let deleted = delete_account(&tx, id)?;
    tx.commit().context("delete fetch account")?;
    Ok(deleted)
}

/// Link Google calendar connections to the connected account with the same
/// address (a Google sign-in preferred), where not linked yet.
pub fn link_calendars(conn: &Connection) -> Result<(), DbError> {
    conn.execute(
        "UPDATE google_accounts SET fetch_account_id = (
             SELECT f.id FROM fetch_accounts f WHERE lower(f.username) = lower(google_accounts.email)
             ORDER BY (f.auth = 'google') DESC, f.id LIMIT 1)
         WHERE fetch_account_id IS NULL
           AND EXISTS (SELECT 1 FROM fetch_accounts f WHERE lower(f.username) = lower(google_accounts.email))",
        [],
    )
    .map(|_| ())
    .context("link calendars")
}

/// Whether the user has an account to fetch from.
pub fn has_enabled(conn: &Connection) -> bool {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM fetch_accounts WHERE enabled = 1)", [], |r| r.get::<_, bool>(0))
        .unwrap_or(false)
}

pub fn set_ok(conn: &Connection, id: i64, at: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE fetch_accounts SET last_ok_at = ?2, last_error = NULL, last_error_code = NULL, last_error_at = NULL
         WHERE id = ?1",
        params![id, at],
    )
    .map(|_| ())
    .context("fetch status")
}

pub fn set_error(conn: &Connection, id: i64, code: &str, message: &str, at: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE fetch_accounts SET last_error = ?2, last_error_code = ?3, last_error_at = ?4 WHERE id = ?1",
        params![id, message, code, at],
    )
    .map(|_| ())
    .context("fetch status")
}

pub fn clear_backfill(conn: &Connection, id: i64) -> Result<(), DbError> {
    conn.execute("UPDATE fetch_accounts SET backfill_days = NULL WHERE id = ?1", [id])
        .map(|_| ())
        .context("clear backfill")
}

pub fn set_cleanup_result(conn: &Connection, id: i64, at: i64, moved: u32) -> Result<(), DbError> {
    conn.execute(
        "UPDATE fetch_accounts SET last_cleanup_at = ?2, last_cleanup_moved = ?3 WHERE id = ?1",
        params![id, at, moved],
    )
    .map(|_| ())
    .context("cleanup status")
}

// ---------------------------------------------------------------------------
// Folder state
// ---------------------------------------------------------------------------

/// Where fetching stands in one remote folder.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderState {
    pub remote_name: String,
    pub uid_validity: u32,
    pub last_uid: u32,
}

pub fn get_folder_state(conn: &Connection, account_id: i64, role: &str) -> Result<Option<FolderState>, DbError> {
    conn.query_row(
        "SELECT remote_name, uid_validity, last_uid FROM fetch_folders WHERE account_id = ?1 AND role = ?2",
        params![account_id, role],
        |r| Ok(FolderState { remote_name: r.get(0)?, uid_validity: r.get(1)?, last_uid: r.get(2)? }),
    )
    .optional()
    .context("get fetch folder")
}

pub fn set_folder_state(conn: &Connection, account_id: i64, role: &str, state: &FolderState) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO fetch_folders (account_id, role, remote_name, uid_validity, last_uid) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(account_id, role) DO UPDATE SET remote_name = ?3, uid_validity = ?4, last_uid = ?5",
        params![account_id, role, state.remote_name, state.uid_validity, state.last_uid],
    )
    .map(|_| ())
    .context("set fetch folder")
}

// ---------------------------------------------------------------------------
// Ledger
// ---------------------------------------------------------------------------

/// One row of the ledger.
#[derive(Debug, Clone)]
pub struct LedgerEntry {
    pub account_id: i64,
    pub remote_folder: String,
    pub remote_uid: u32,
    pub uid_validity: u32,
    pub message_key: String,
    pub size: u32,
    pub fetched_at: i64,
    pub result: String,
}

/// Record a message; false when its key was already recorded for the account.
/// A key is a hash or a Message-ID safe to search for (see `safe_message_id`).
pub fn ledger_insert(conn: &Connection, e: &LedgerEntry) -> Result<bool, DbError> {
    if !e.message_key.starts_with("hash:") && !safe_message_id(&e.message_key) {
        return Err(DbError::invalid("ledger: Message-ID with unsafe characters"));
    }
    let n = conn
        .execute(
            "INSERT OR IGNORE INTO fetch_ledger
                 (account_id, remote_folder, remote_uid, uid_validity, message_key, size, fetched_at, result)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![e.account_id, e.remote_folder, e.remote_uid, e.uid_validity, e.message_key, e.size, e.fetched_at, e.result],
        )
        .context("ledger insert")?;
    Ok(n > 0)
}

/// Which of these Message-IDs were fetched in the last `within` seconds into
/// this mailbox by IMAP APPEND for an account that applies the user's
/// filters: the server's Sieve never saw them, so Rave runs the rules it
/// pushed there itself. `pending` rows (delivery not confirmed yet, the new
/// mail may be seen first) count when `no_lmtp`: then every delivery is an APPEND.
pub fn appended_for_filters(conn: &Connection, message_ids: &[String], now: i64, within: i64, no_lmtp: bool) -> Result<HashSet<String>, DbError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT 1 FROM fetch_ledger l JOIN fetch_accounts a ON a.id = l.account_id
              WHERE l.message_key = ?1 AND l.fetched_at >= ?2 AND a.apply_filters != 0
                AND (l.result = 'append' OR (?3 AND l.result = 'pending'))",
        )
        .context("ledger lookup")?;
    let mut out = HashSet::new();
    for id in message_ids {
        if stmt.exists(params![id, now - within, no_lmtp]).context("ledger lookup")? {
            out.insert(id.clone());
        }
    }
    Ok(out)
}

/// The ledger result of a message whose delivery has begun but is not
/// confirmed yet (written before delivering, see `fetch::cycle`).
pub const PENDING: &str = "pending";

/// Note that a message is about to be delivered (result `pending`), before
/// delivering it. A crash before [`ledger_record`] leaves this row: the next
/// run then checks whether the message did arrive here instead of
/// delivering it blindly again, and cleanup never counts it as delivered.
///
/// Returns the delivery's trust token (V134): `fresh` for a new row, else the
/// one a `pending` row from an earlier try already holds, so every copy that
/// may have arrived carries the token the ledger keeps (see
/// `crate::sender_trust`).
pub fn ledger_begin(conn: &Connection, e: &LedgerEntry, fresh: &str) -> Result<String, DbError> {
    ledger_insert(conn, &LedgerEntry { result: PENDING.into(), ..e.clone() })?;
    conn.execute(
        "UPDATE fetch_ledger SET trust_token = ?3 WHERE account_id = ?1 AND message_key = ?2 AND trust_token IS NULL",
        params![e.account_id, e.message_key, fresh],
    )
    .context("ledger token")?;
    conn.query_row(
        "SELECT trust_token FROM fetch_ledger WHERE account_id = ?1 AND message_key = ?2",
        params![e.account_id, e.message_key],
        |r| r.get::<_, Option<String>>(0),
    )
    .context("ledger token")
    .map(|t| t.unwrap_or_else(|| fresh.to_string()))
}

/// A new trust token for a delivery: 128 random bits, hex.
pub fn new_trust_token() -> String {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Record a message's result: a new row, or the result of a `pending` one
/// (marked `flags_dirty` again: a run passed it over while pending, and its
/// copy here may be cached already). A settled row is left as it is (false).
pub fn ledger_record(conn: &Connection, e: &LedgerEntry) -> Result<bool, DbError> {
    if !e.message_key.starts_with("hash:") && !safe_message_id(&e.message_key) {
        return Err(DbError::invalid("ledger: Message-ID with unsafe characters"));
    }
    let n = conn
        .execute(
            "INSERT INTO fetch_ledger
                 (account_id, remote_folder, remote_uid, uid_validity, message_key, size, fetched_at, result)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (account_id, message_key) DO UPDATE SET
                 remote_folder = excluded.remote_folder, remote_uid = excluded.remote_uid,
                 uid_validity = excluded.uid_validity, size = excluded.size,
                 fetched_at = excluded.fetched_at, result = excluded.result,
                 flags_dirty = 1
             WHERE fetch_ledger.result = 'pending'",
            params![e.account_id, e.remote_folder, e.remote_uid, e.uid_validity, e.message_key, e.size, e.fetched_at, e.result],
        )
        .context("ledger record")?;
    Ok(n > 0)
}

/// Drop the `pending` row of a message that was certainly not delivered.
pub fn ledger_forget_pending(conn: &Connection, account_id: i64, key: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM fetch_ledger WHERE account_id = ?1 AND message_key = ?2 AND result = 'pending'", params![account_id, key])
        .map(|_| ())
        .context("ledger")
}

/// Which of `keys` have a `pending` ledger row (delivery begun, not confirmed).
pub fn ledger_pending(conn: &Connection, account_id: i64, keys: &[String]) -> Result<HashSet<String>, DbError> {
    let mut stmt = conn
        .prepare_cached("SELECT 1 FROM fetch_ledger WHERE account_id = ?1 AND message_key = ?2 AND result = 'pending'")
        .context("ledger lookup")?;
    let mut out = HashSet::new();
    for k in keys {
        if stmt.exists(params![account_id, k]).context("ledger lookup")? {
            out.insert(k.clone());
        }
    }
    Ok(out)
}

/// Which of `keys` the ledger has settled for the account (not `pending`),
/// also by the Message-ID of a message the account's import brought or found
/// here (so the ongoing fetch does not deliver it again).
pub fn ledger_known(conn: &Connection, account_id: i64, keys: &[String]) -> Result<HashSet<String>, DbError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT 1 FROM fetch_ledger WHERE account_id = ?1 AND result != 'pending'
                 AND (message_key = ?2 OR (message_id = ?2 AND result IN ('import', 'local')))",
        )
        .context("ledger lookup")?;
    let mut out = HashSet::new();
    for k in keys {
        if stmt.exists(params![account_id, k]).context("ledger lookup")? {
            out.insert(k.clone());
        }
    }
    Ok(out)
}

/// Ledger results that mean the message is in the mailbox here: delivered
/// over LMTP or APPEND, or found already here. Anything else ("rejected: …",
/// "skipped: …") stayed at the source and must stay there.
pub const DELIVERED: [&str; 3] = ["lmtp", "append", "local"];

pub fn is_delivered(result: &str) -> bool {
    DELIVERED.contains(&result)
}

/// The ledger's rows for these keys of the account: key → (result, size).
pub fn ledger_rows(conn: &Connection, account_id: i64, keys: &[String]) -> Result<HashMap<String, (String, u32)>, DbError> {
    let mut stmt = conn
        .prepare_cached("SELECT result, size FROM fetch_ledger WHERE account_id = ?1 AND message_key = ?2")
        .context("ledger lookup")?;
    let mut out = HashMap::new();
    for k in keys {
        if let Some(row) = stmt
            .query_row(params![account_id, k], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))
            .optional()
            .context("ledger lookup")?
        {
            out.insert(k.clone(), row);
        }
    }
    Ok(out)
}

/// Messages of the account that were not delivered here (refused by the
/// server here, or too large), and the most recent reason. The import's own
/// (see `fetch_import`) are in its summary instead.
pub fn not_delivered(conn: &Connection, account_id: i64) -> (u32, Option<String>) {
    let count = conn
        .query_row(
            "SELECT COUNT(*) FROM fetch_ledger WHERE account_id = ?1 AND result NOT IN ('lmtp', 'append', 'local', 'pending')
                 AND gm_msgid IS NULL AND message_key NOT LIKE 'gmuid:%' AND message_key NOT LIKE 'imp:%'",
            [account_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let last = conn
        .query_row(
            "SELECT result FROM fetch_ledger WHERE account_id = ?1 AND result NOT IN ('lmtp', 'append', 'local', 'pending')
                 AND gm_msgid IS NULL AND message_key NOT LIKE 'gmuid:%' AND message_key NOT LIKE 'imp:%'
             ORDER BY fetched_at DESC, id DESC LIMIT 1",
            [account_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    (count, last)
}

/// When the account's last message that was not delivered here was fetched
/// (Unix seconds), as counted by [`not_delivered`]; None when none.
pub fn last_not_delivered_at(conn: &Connection, account_id: i64) -> Option<i64> {
    conn.query_row(
        "SELECT MAX(fetched_at) FROM fetch_ledger WHERE account_id = ?1 AND result NOT IN ('lmtp', 'append', 'local', 'pending')
             AND gm_msgid IS NULL AND message_key NOT LIKE 'gmuid:%' AND message_key NOT LIKE 'imp:%'",
        [account_id],
        |r| r.get(0),
    )
    .ok()
    .flatten()
}

/// Messages fetched for the account since `since` (Unix seconds), not
/// counting ones that were already here.
pub fn fetched_since(conn: &Connection, account_id: i64, since: i64) -> u32 {
    conn.query_row(
        "SELECT COUNT(*) FROM fetch_ledger WHERE account_id = ?1 AND fetched_at >= ?2 AND result IN ('lmtp', 'append')",
        params![account_id, since],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

/// A fetched message that moved into or out of Junk here.
#[derive(Debug, Clone, PartialEq)]
pub struct SpamChange {
    pub ledger_id: i64,
    pub account_id: i64,
    pub remote_folder: String,
    pub message_id: String,
    /// Moved into Junk (true) or out of it (false).
    pub to_spam: bool,
}

/// Fetched messages (of the last `days`) whose place here changed between
/// Junk and the other folders since last looked at. A message seen for the
/// first time only sets where it is (mail the server's own filter put in
/// Junk is not reported); one with copies in and out of Junk, or only in
/// Trash, is left as it is.
pub fn spam_changes(conn: &Connection, since: i64) -> Result<Vec<SpamChange>, DbError> {
    let junk = local_junk_folder(conn);
    let trash: HashSet<String> = crate::folders::get_all_folders(conn)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| {
            f.flags.split(',').any(|fl| fl.trim().eq_ignore_ascii_case("\\Trash"))
                || ["trash", "deleted items", "deleted messages"].contains(&f.name.to_lowercase().as_str())
        })
        .map(|f| f.name)
        .collect();
    let mut stmt = conn
        .prepare(
            "SELECT l.id, l.account_id, l.remote_folder, l.message_key, l.local_state, group_concat(m.folder, char(31))
             FROM fetch_ledger l JOIN messages m ON m.message_id = l.message_key
             WHERE l.fetched_at >= ?1 AND l.message_key NOT LIKE 'hash:%'
             GROUP BY l.id",
        )
        .context("spam changes")?;
    let rows: Vec<(i64, i64, String, String, Option<String>, String)> = stmt
        .query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
        .context("spam changes")?
        .collect::<Result<_, _>>()
        .context("spam changes")?;
    let mut out = Vec::new();
    for (id, account_id, remote_folder, message_id, state, folders) in rows {
        let folders: Vec<&str> = folders.split('\u{1f}').collect();
        let in_junk = folders.iter().any(|f| *f == junk);
        let elsewhere = folders.iter().any(|f| *f != junk && !trash.contains(*f));
        let now_state = match (in_junk, elsewhere) {
            (true, false) => "spam",
            (false, true) => "ham",
            _ => continue,
        };
        match state.as_deref() {
            None => set_local_state(conn, id, now_state)?,
            Some(s) if s != now_state => {
                out.push(SpamChange { ledger_id: id, account_id, remote_folder, message_id, to_spam: now_state == "spam" })
            }
            _ => {}
        }
    }
    Ok(out)
}

pub fn set_local_state(conn: &Connection, ledger_id: i64, state: &str) -> Result<(), DbError> {
    conn.execute("UPDATE fetch_ledger SET local_state = ?2 WHERE id = ?1", params![ledger_id, state])
        .map(|_| ())
        .context("set local state")
}

/// A reported message is now in `folder` at the source (UID 0: unknown).
pub fn set_remote_place(conn: &Connection, ledger_id: i64, folder: &str, uid: u32, uid_validity: u32, state: &str) -> Result<(), DbError> {
    conn.execute(
        "UPDATE fetch_ledger SET remote_folder = ?2, remote_uid = ?3, uid_validity = ?4, local_state = ?5 WHERE id = ?1",
        params![ledger_id, folder, uid, uid_validity, state],
    )
    .map(|_| ())
    .context("set remote place")
}

/// A copy of a message in the mailbox here, as far as matching needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalCopy {
    pub folder: String,
    /// The sender's address, lower case.
    pub from: String,
    /// The time it is listed at here (Unix seconds): its arrival time here,
    /// or its Date header (`crate::messages::effective_date_epoch`).
    pub date_epoch: i64,
    pub size: u32,
    /// In the Sent folder.
    pub sent: bool,
}

/// Whether a folder is the Sent folder (`\Sent`, else named Sent).
pub fn is_sent_folder(name: &str, flags: &str) -> bool {
    flags.split(',').any(|f| f.trim().eq_ignore_ascii_case("\\Sent"))
        || ["sent", "sent items", "sent messages", "skickat"].contains(&name.to_lowercase().as_str())
}

/// The copies Rave's cache has of these Message-IDs (any folder).
pub fn local_copies(conn: &Connection, message_ids: &[String]) -> Result<HashMap<String, Vec<LocalCopy>>, DbError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT m.folder, m.from_address, m.date_epoch, m.size, COALESCE(f.flags, '')
             FROM messages m LEFT JOIN folders f ON f.name = m.folder
             WHERE m.message_id = ?1",
        )
        .context("message-id lookup")?;
    let mut out: HashMap<String, Vec<LocalCopy>> = HashMap::new();
    for id in message_ids {
        let rows = stmt
            .query_map([id], |r| {
                let folder: String = r.get(0)?;
                let flags: String = r.get(4)?;
                Ok(LocalCopy {
                    sent: is_sent_folder(&folder, &flags),
                    folder,
                    from: r.get::<_, String>(1)?.to_lowercase(),
                    date_epoch: r.get(2)?,
                    size: r.get(3)?,
                })
            })
            .context("message-id lookup")?;
        for row in rows {
            out.entry(id.clone()).or_default().push(row.context("message-id lookup")?);
        }
    }
    Ok(out)
}

/// Cached folders whose cache does not hold every message the server has
/// (still loading, or never opened): Message-IDs not found in the cache are
/// looked up on the server in these.
pub fn incompletely_cached_folders(conn: &Connection) -> Result<Vec<String>, DbError> {
    let mut stmt = conn
        .prepare(
            "SELECT f.name FROM folders f
             WHERE f.total_count > (SELECT COUNT(*) FROM messages m WHERE m.folder = f.name)
             ORDER BY f.name",
        )
        .context("cache coverage")?;
    let rows = stmt.query_map([], |r| r.get(0)).context("cache coverage")?;
    rows.collect::<Result<Vec<_>, _>>().context("cache coverage")
}

// ---------------------------------------------------------------------------
// Deletion records (tombstones, V071)
// ---------------------------------------------------------------------------

/// Who deleted a fetched message here (see V071).
pub mod origin {
    /// Deleted for good in Rave: deliberate.
    pub const USER: &str = "user";
    /// Vanished from the Trash folder here: deliberate.
    pub const TRASH: &str = "trash";
    /// Vanished from another folder (another mail program): not deliberate
    /// as far as cleanup knows.
    pub const SERVER: &str = "server";

    pub fn deliberate(origin: &str) -> bool {
        origin == USER || origin == TRASH
    }
}

/// Record the deletion of these cached messages of `folder` (`None`: all of
/// the folder's), for the ones the fetch ledger has (fetched, or imported).
/// Call before the rows go.
pub fn record_deleted(conn: &Connection, folder: &str, uids: Option<&[u32]>, origin: &str, now: i64) -> Result<usize, DbError> {
    let insert = "INSERT INTO fetch_tombstones (message_key, folder, from_address, date_epoch, size, origin, deleted_at)
         SELECT m.message_id, m.folder, lower(m.from_address), m.date_epoch, m.size, ?2, ?3 FROM messages m
         WHERE m.folder = ?1 AND m.message_id IS NOT NULL
           AND EXISTS (SELECT 1 FROM fetch_ledger l WHERE l.message_key = m.message_id OR l.message_id = m.message_id)";
    match uids {
        None => conn.execute(insert, params![folder, origin, now]).context("record deletions"),
        Some(uids) => {
            let mut stmt = conn.prepare_cached(&format!("{insert} AND m.uid = ?4")).context("record deletions")?;
            let mut n = 0;
            for uid in uids {
                n += stmt.execute(params![folder, origin, now, uid]).context("record deletions")?;
            }
            Ok(n)
        }
    }
}

/// Messages that vanished from `folder` on the server (seen by the sync):
/// deliberate when the folder is the Trash, not otherwise.
pub fn record_vanished(conn: &Connection, folder: &str, uids: &[u32], now: i64) -> Result<usize, DbError> {
    let flags: String = conn
        .query_row("SELECT flags FROM folders WHERE name = ?1", [folder], |r| r.get(0))
        .optional()
        .context("folder flags")?
        .unwrap_or_default();
    let origin = if crate::folder_kind::is_trash(folder, &flags) { origin::TRASH } else { origin::SERVER };
    record_deleted(conn, folder, Some(uids), origin, now)
}

/// The deletion records of these Message-IDs (as [`LocalCopy`], with `folder`
/// where it was), and whether each was deliberate.
pub fn tombstones(conn: &Connection, message_ids: &[String]) -> Result<HashMap<String, Vec<(LocalCopy, bool)>>, DbError> {
    let mut stmt = conn
        .prepare_cached("SELECT folder, from_address, date_epoch, size, origin FROM fetch_tombstones WHERE message_key = ?1")
        .context("deletion records")?;
    let mut out: HashMap<String, Vec<(LocalCopy, bool)>> = HashMap::new();
    for id in message_ids {
        let rows = stmt
            .query_map([id], |r| {
                let origin: String = r.get(4)?;
                Ok((
                    LocalCopy { folder: r.get(0)?, from: r.get(1)?, date_epoch: r.get(2)?, size: r.get(3)?, sent: false },
                    origin::deliberate(&origin),
                ))
            })
            .context("deletion records")?;
        for row in rows {
            out.entry(id.clone()).or_default().push(row.context("deletion records")?);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Mirrored deletions (V119, see `crate::fetch::mirror`)
// ---------------------------------------------------------------------------

/// Why a fetched message is to go at the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorReason {
    /// Deleted for good here (a deliberate deletion record since `mirror_since`).
    Deleted,
    /// In the Trash here, and nowhere else.
    Trash,
}

/// A fetched message whose deletion here is to be mirrored.
#[derive(Debug, Clone)]
pub struct MirrorCandidate {
    pub ledger_id: i64,
    /// Its Message-ID (rows without one are never candidates).
    pub message_key: String,
    /// Where it was fetched from (or last moved to by a spam report).
    pub remote_folder: String,
    /// Its UID there when fetched, and that folder's UIDVALIDITY then: when
    /// the folder still has them, that very message is the one to move.
    pub remote_uid: u32,
    pub uid_validity: u32,
    /// RFC822.SIZE when fetched (0: unknown).
    pub size: u32,
    pub reason: MirrorReason,
    /// What the message here was: the deletion records, or the copies in the
    /// Trash. The message at the source must be the same (sender, Date, size).
    pub proof: Vec<LocalCopy>,
    /// Whether another account's Sent copies here are left out for it
    /// (`MirrorOwners::waives_sent`): its ledger row is a delivery from a
    /// folder of received mail.
    pub waive_sent: bool,
}

/// Ledger rows of mail the ongoing fetch delivered here: not `pending`, not
/// refused, never an import's row (`gm_msgid` / `gmuid:` / `imp:` keys), and with a
/// Message-ID to look the message up by at the source.
const MIRRORABLE: &str = "l.account_id = ?1 AND l.mirrored_at IS NULL AND l.result IN ('lmtp', 'append', 'local')
     AND l.gm_msgid IS NULL AND l.message_key NOT LIKE 'gmuid:%' AND l.message_key NOT LIKE 'imp:%' AND l.message_key NOT LIKE 'hash:%'";

/// (ledger id, message key, remote folder, size, remote UID, UIDVALIDITY, result).
type CandidateRow = (i64, String, String, u32, u32, u32, String);

fn candidate_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CandidateRow> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
}

/// A folder at the source that holds mail the account sent: its Sent folder
/// or Gmail's All Mail (any of Gmail's own folders, as their names are
/// localised). Rave fetches from the inbox and the spam folder; a ledger row
/// from elsewhere (a spam report moved it back to All Mail) may be the
/// account's own sent message.
fn sent_or_all_mail_at_source(remote_folder: &str) -> bool {
    let lower = remote_folder.to_lowercase();
    if lower.starts_with("[gmail]") || lower.starts_with("[google mail]") {
        return true;
    }
    let leaf = lower.rsplit(['/', '.']).next().unwrap_or(&lower);
    is_sent_folder(leaf, "") || ["sent mail", "all mail", "sent e-mail", "sent email"].contains(&leaf)
}

/// Whose the copies of a fetched message here are, for mirroring one
/// account's deletions (#157). The Message-ID alone does not say: a message
/// sent from one connected account to another has the sender's copy in Sent
/// here with the same ID as the copy the other account fetched, and mail to
/// two connected accounts is fetched by both. A copy here keeps the account's
/// message at the source (`blocking_copy`) unless it is shown to be another
/// account's:
///
/// - in a Sent folder (`is_sent_folder`) with a sender that is one of another
///   connected account's addresses (its login or an identity of its own) and
///   not one of this account's: what the user sent from that account, never
///   this account's received message. Mail this account sent (to itself, to
///   a list it is on) keeps blocking, since at Gmail the copy it sent and
///   the one it received are one message in All Mail. The sender alone does
///   not settle it: this account may send as that address too (a Gmail
///   "send mail as" alias Rave does not know). So such a copy is only left
///   out when this account's own ledger row is a delivery (`lmtp`/`append`,
///   not one that found the message here, `local`) from a folder of
///   received mail, not its Sent folder or All Mail (`waives_sent`);
/// - in a folder another account delivers into (its inbox), classified as
///   that account's mail (`messages.fetched_from`, see `crate::fetch::source`),
///   when that account fetched a copy of its own (a delivered ledger row, not
///   one that only found the message here); at most one copy per account.
///
/// Anything else blocks: a copy in any other folder (moved to an archive, a
/// second copy), one whose source is not known (yet), a Sent copy from an
/// address Rave cannot tie to another account.
pub struct MirrorOwners {
    account_id: i64,
    /// This account's addresses (`fetch::source::normalize_address`).
    own: HashSet<String>,
    /// The other accounts' addresses (none of this account's).
    others: HashSet<String>,
    /// The other accounts, by the name `messages.fetched_from` stores (none
    /// with this account's name, should two share it).
    other_accounts: HashMap<String, FetchAccount>,
}

impl MirrorOwners {
    pub fn load(conn: &Connection, account_id: i64) -> Result<Self, DbError> {
        let accounts = list_accounts(conn)?;
        let mut addresses: HashMap<i64, Vec<String>> = HashMap::new();
        for a in &accounts {
            addresses.entry(a.id).or_default().push(a.username.clone());
        }
        let mut stmt = conn
            .prepare_cached("SELECT account_id, email FROM identities WHERE account_id IS NOT NULL")
            .context("account addresses")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .context("account addresses")?;
        for row in rows {
            let (id, email) = row.context("account addresses")?;
            addresses.entry(id).or_default().push(email);
        }
        let name = accounts.iter().find(|a| a.id == account_id).map(|a| fetched_from_value(&a.name));
        let mut owners = MirrorOwners { account_id, own: HashSet::new(), others: HashSet::new(), other_accounts: HashMap::new() };
        for a in accounts {
            let list = addresses
                .remove(&a.id)
                .unwrap_or_default()
                .into_iter()
                .filter(|address| address.contains('@'))
                .map(|address| normalize_address(&address));
            if a.id == account_id {
                owners.own.extend(list);
                continue;
            }
            owners.others.extend(list);
            let other = fetched_from_value(&a.name);
            if !other.is_empty() && Some(&other) != name.as_ref() {
                owners.other_accounts.entry(other).or_insert(a);
            }
        }
        let own = &owners.own;
        owners.others.retain(|a| !own.contains(a));
        Ok(owners)
    }

    /// A copy in Sent of mail another account sent (see the type's docs).
    /// Only for a ledger row that `waives_sent`.
    pub fn sent_by_other(&self, copy: &LocalCopy) -> bool {
        copy.sent && self.others.contains(&normalize_address(&copy.from))
    }

    /// Whether this account's ledger row (its `result` and the remote folder
    /// it was fetched from) lets another account's Sent copy be left out
    /// (see the type's docs): a delivery from a folder of received mail. A
    /// row that only found the message here, or one from the source's Sent
    /// folder or All Mail, may be this account's own sent message.
    pub fn waives_sent(result: &str, remote_folder: &str) -> bool {
        matches!(result, "lmtp" | "append") && !sent_or_all_mail_at_source(remote_folder)
    }

    /// The folder of the first copy here of `message_key` that keeps this
    /// account's message at the source (see the type's docs), leaving out
    /// the copies in `skip` (the Trash, for the Trash level). `waive_sent`:
    /// the account's ledger row `waives_sent`.
    pub fn blocking_copy(&self, conn: &Connection, message_key: &str, skip: &[String], waive_sent: bool) -> Result<Option<String>, DbError> {
        let mut stmt = conn
            .prepare_cached(
                "SELECT m.folder, COALESCE(f.flags, ''), m.from_address, COALESCE(m.fetched_from, '') FROM messages m
                 LEFT JOIN folders f ON f.name = m.folder
                 WHERE m.message_id = ?1 ORDER BY m.folder, m.uid",
            )
            .context("copies here")?;
        let copies: Vec<(String, String, String, String)> = stmt
            .query_map([message_key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .context("copies here")?
            .filter(|c| !c.as_ref().is_ok_and(|c| skip.contains(&c.0)))
            .collect::<Result<_, _>>()
            .context("copies here")?;
        if copies.is_empty() {
            return Ok(None);
        }
        // The other accounts that delivered a copy of their own.
        let mut stmt = conn
            .prepare_cached(
                "SELECT DISTINCT a.name FROM fetch_ledger l JOIN fetch_accounts a ON a.id = l.account_id
                 WHERE l.account_id != ?1 AND (l.message_key = ?2 OR l.message_id = ?2) AND l.result IN ('lmtp', 'append', 'import')",
            )
            .context("copies here")?;
        let fetched_by: HashSet<String> = stmt
            .query_map(params![self.account_id, message_key], |r| r.get::<_, String>(0))
            .context("copies here")?
            .map(|n| n.map(|n| fetched_from_value(&n)))
            .collect::<Result<_, _>>()
            .context("copies here")?;
        let mut claimed: HashSet<&str> = HashSet::new();
        for (folder, flags, from, source) in &copies {
            let copy = LocalCopy { folder: folder.clone(), from: from.to_lowercase(), date_epoch: 0, size: 0, sent: is_sent_folder(folder, flags) };
            if waive_sent && self.sent_by_other(&copy) {
                continue;
            }
            let theirs = fetched_by.contains(source) && self.other_accounts.get(source).is_some_and(|a| a.delivers_into(folder));
            if theirs && claimed.insert(source.as_str()) {
                continue;
            }
            return Ok(Some(folder.clone()));
        }
        Ok(None)
    }
}

/// The ledger rows looked at per run for each kind of candidate, newest
/// deletion first: rows kept by a copy here only the Rust checks can judge
/// (`MirrorOwners::blocking_copy`) are read again each run, so a long tail
/// of them is not; the oldest wait until the newer ones are settled.
const MIRROR_SCAN_ROWS: usize = 1000;

/// The account's fetched messages whose deletion here is still to be mirrored
/// (at most `limit`, latest deleted first): deleted for good here since
/// `since` with no copy left in Rave's cache, and with `trash`, those whose
/// every copy here is in the Trash. Copies and deletions that are another
/// account's (`MirrorOwners`) do not count either way.
#[cfg(any(test, feature = "test-support"))]
pub fn mirror_candidates(conn: &Connection, account_id: i64, since: i64, trash: bool, limit: usize) -> Result<Vec<MirrorCandidate>, DbError> {
    let owners = MirrorOwners::load(conn, account_id)?;
    mirror_candidates_for(conn, &owners, since, trash, limit)
}

/// `mirror_candidates` with the account's `MirrorOwners` loaded already.
pub fn mirror_candidates_for(conn: &Connection, owners: &MirrorOwners, since: i64, trash: bool, limit: usize) -> Result<Vec<MirrorCandidate>, DbError> {
    use rusqlite::types::Value;
    let account_id = owners.account_id;
    let folders = crate::folders::get_all_folders(conn)?;
    let trash_folders: Vec<String> = folders.iter().filter(|f| crate::folder_kind::is_trash(&f.name, &f.flags)).map(|f| f.name.clone()).collect();
    // A copy here that keeps the message whatever the checks below say: in
    // no Sent folder, and not in a folder another account delivers into as
    // that account's mail (nor in the Trash, for the Trash level). Rows with
    // one are left out by the query, so they are not read again every run.
    let sent: Vec<Value> = folders.iter().filter(|f| is_sent_folder(&f.name, &f.flags)).map(|f| Value::Text(f.name.clone())).collect();
    let theirs: Vec<Value> = folders
        .iter()
        .flat_map(|f| owners.other_accounts.iter().filter(|(_, a)| a.delivers_into(&f.name)).map(|(name, _)| Value::Text(format!("{}\u{1f}{name}", f.name))))
        .collect();
    let marks = |from: usize, n: usize| (from..from + n.max(1)).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
    let or_none = |list: &[Value]| if list.is_empty() { vec![Value::Text(String::new())] } else { list.to_vec() };
    let kept = |skip_trash: bool, first: usize| {
        let (sent_n, theirs_n) = (sent.len().max(1), theirs.len().max(1));
        let trash_rule = if skip_trash { format!(" AND m.folder NOT IN ({})", marks(first + sent_n + theirs_n, trash_folders.len())) } else { String::new() };
        format!(
            "NOT EXISTS (SELECT 1 FROM messages m WHERE m.message_id = l.message_key AND m.folder NOT IN ({}) AND m.folder || char(31) || COALESCE(m.fetched_from, '') NOT IN ({}){trash_rule})",
            marks(first, sent.len()),
            marks(first + sent_n, theirs.len()),
        )
    };
    let scan = MIRROR_SCAN_ROWS.max(limit) as i64;

    let mut out: Vec<MirrorCandidate> = Vec::new();
    let mut args: Vec<Value> = vec![Value::Integer(account_id), Value::Integer(since), Value::Integer(scan)];
    args.extend(or_none(&sent));
    args.extend(or_none(&theirs));
    let mut stmt = conn
        .prepare(&format!(
            "SELECT l.id, l.message_key, l.remote_folder, l.size, l.remote_uid, l.uid_validity, l.result FROM fetch_tombstones t
             JOIN fetch_ledger l ON l.message_key = t.message_key
             WHERE {MIRRORABLE} AND t.origin IN ('{}', '{}') AND t.deleted_at >= ?2 AND {}
             GROUP BY l.id ORDER BY MAX(t.deleted_at) DESC, l.id LIMIT ?3",
            origin::USER,
            origin::TRASH,
            kept(false, 4),
        ))
        .context("mirror candidates")?;
    let rows: Vec<CandidateRow> = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), candidate_row)
        .context("mirror candidates")?
        .collect::<Result<_, _>>()
        .context("mirror candidates")?;
    let mut proof = conn
        .prepare_cached(
            "SELECT t.folder, t.from_address, t.date_epoch, t.size, COALESCE(f.flags, '') FROM fetch_tombstones t
             LEFT JOIN folders f ON f.name = t.folder
             WHERE t.message_key = ?1 AND t.origin IN ('user', 'trash') AND t.deleted_at >= ?2",
        )
        .context("mirror candidates")?;
    for (ledger_id, message_key, remote_folder, size, remote_uid, uid_validity, result) in rows {
        if out.len() >= limit {
            break;
        }
        let waive_sent = MirrorOwners::waives_sent(&result, &remote_folder);
        let mut copies = proof
            .query_map(params![message_key, since], |r| {
                let folder: String = r.get(0)?;
                let flags: String = r.get(4)?;
                Ok(LocalCopy { sent: is_sent_folder(&folder, &flags), folder, from: r.get(1)?, date_epoch: r.get(2)?, size: r.get(3)? })
            })
            .context("mirror candidates")?
            .collect::<Result<Vec<_>, _>>()
            .context("mirror candidates")?;
        // Deleting what another account sent is not deleting this one's mail.
        copies.retain(|c| !(waive_sent && owners.sent_by_other(c)));
        if copies.is_empty() {
            tracing::debug!(account = account_id, ledger = ledger_id, "Delete at the source: only another account's sent copy was deleted here, kept");
            continue;
        }
        if let Some(folder) = owners.blocking_copy(conn, &message_key, &[], waive_sent)? {
            tracing::debug!(account = account_id, ledger = ledger_id, folder = %folder, "Delete at the source: a copy is still here, kept");
            continue;
        }
        out.push(MirrorCandidate { ledger_id, message_key, remote_folder, remote_uid, uid_validity, size, reason: MirrorReason::Deleted, proof: copies, waive_sent });
    }
    if !trash || out.len() >= limit || trash_folders.is_empty() {
        return Ok(out);
    }
    let mut args: Vec<Value> = vec![Value::Integer(account_id), Value::Integer(scan)];
    args.extend(trash_folders.iter().map(|f| Value::Text(f.clone())));
    let first = 3 + trash_folders.len();
    args.extend(or_none(&sent));
    args.extend(or_none(&theirs));
    args.extend(trash_folders.iter().map(|f| Value::Text(f.clone())));
    let mut stmt = conn
        .prepare(&format!(
            "SELECT l.id, l.message_key, l.remote_folder, l.size, l.remote_uid, l.uid_validity, l.result FROM messages t
             JOIN fetch_ledger l ON l.message_key = t.message_id
             WHERE {MIRRORABLE} AND t.folder IN ({}) AND {}
             GROUP BY l.id ORDER BY MAX(t.uid) DESC, l.id LIMIT ?2",
            marks(3, trash_folders.len()),
            kept(true, first),
        ))
        .context("mirror candidates")?;
    let rows: Vec<CandidateRow> = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), candidate_row)
        .context("mirror candidates")?
        .collect::<Result<_, _>>()
        .context("mirror candidates")?;
    let rows: Vec<CandidateRow> = rows.into_iter().filter(|r| !out.iter().any(|c| c.ledger_id == r.0)).collect();
    let keys: Vec<String> = rows.iter().map(|r| r.1.clone()).collect();
    let copies = local_copies(conn, &keys)?;
    for (ledger_id, message_key, remote_folder, size, remote_uid, uid_validity, result) in rows {
        if out.len() >= limit {
            break;
        }
        let waive_sent = MirrorOwners::waives_sent(&result, &remote_folder);
        if let Some(folder) = owners.blocking_copy(conn, &message_key, &trash_folders, waive_sent)? {
            tracing::debug!(account = account_id, ledger = ledger_id, folder = %folder, "Delete at the source: a copy outside the Trash is still here, kept");
            continue;
        }
        // What is in the Trash here is what the message at the source must be.
        let proof = copies.get(&message_key).into_iter().flatten().filter(|c| trash_folders.contains(&c.folder)).cloned().collect();
        out.push(MirrorCandidate { ledger_id, message_key, remote_folder, remote_uid, uid_validity, size, reason: MirrorReason::Trash, proof, waive_sent });
    }
    Ok(out)
}

/// Note how mirroring a deletion went ('moved', 'gone' or 'different'): the
/// row is not looked at again.
pub fn set_mirrored(conn: &Connection, ledger_id: i64, result: &str, at: i64) -> Result<(), DbError> {
    conn.execute("UPDATE fetch_ledger SET mirrored_at = ?2, mirror_result = ?3 WHERE id = ?1", params![ledger_id, at, result])
        .map(|_| ())
        .context("mirrored")
}

/// The local folder that takes spam: the one marked `\Junk`, else a folder
/// named Junk or Spam, else "Junk".
pub fn local_junk_folder(conn: &Connection) -> String {
    let folders = crate::folders::get_all_folders(conn).unwrap_or_default();
    folders
        .iter()
        .find(|f| f.flags.split(',').any(|fl| fl.trim().eq_ignore_ascii_case("\\Junk")))
        .or_else(|| folders.iter().find(|f| f.name.eq_ignore_ascii_case("Junk")))
        .or_else(|| folders.iter().find(|f| f.name.eq_ignore_ascii_case("Spam")))
        .map(|f| f.name.clone())
        .unwrap_or_else(|| "Junk".to_string())
}

/// Whether a Message-ID may go into an IMAP command: printable ASCII without
/// spaces (0x21–0x7E), at most 998 bytes. IDs from mail can hold CR, LF or
/// tabs (folded headers); quoting does not make those safe, so such an ID is
/// never searched for.
pub fn safe_message_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 998 && id.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

/// An account's name as `X-Rave-Fetched-From` carries it (and the message
/// cache stores it, `messages.fetched_from`): printable ASCII only, other
/// characters as '?', at most 200 characters, trimmed.
pub fn fetched_from_value(account_name: &str) -> String {
    let name: String = account_name
        .chars()
        .map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' })
        .take(200)
        .collect();
    name.trim().to_string()
}

/// The source a message shows (lists, the reader: `messages.fetched_from` as
/// read into `CachedMessage`), as a column of `messages`: only in the source
/// folders (`source_folders`). Elsewhere a row keeps what it was classified
/// as when it arrived, against that folder's accounts (none, mostly), and is
/// not classified again when an account changes, so a message moved out of
/// the inbox could name another account there than it did in the inbox.
pub const SHOWN_SOURCE_SQL: &str =
    "CASE WHEN folder = 'INBOX' OR folder IN (SELECT deliver_folder FROM fetch_accounts) THEN fetched_from END";

/// An address as accounts are matched by: lower case, without angle
/// brackets; Gmail addresses without dots and `+suffix`, as gmail.com.
pub fn normalize_address(address: &str) -> String {
    let a = address.trim().trim_start_matches('<').trim_end_matches('>').trim().to_lowercase();
    match a.rsplit_once('@') {
        Some((local, "gmail.com" | "googlemail.com")) => {
            let local = local.split('+').next().unwrap_or_default().replace('.', "");
            format!("{local}@gmail.com")
        }
        _ => a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::open_test_db;

    fn fields() -> AccountFields {
        AccountFields {
            name: "Gmail".into(),
            host: "imap.gmail.com".into(),
            port: 993,
            security: "tls".into(),
            username: "me@gmail.com".into(),
            auth: "password".into(),
            fetch_spam: true,
            enabled: true,
            apply_filters: true,
            cleanup_days: Some(7),
            backfill_days: None,
            local_login: "me@example.com".into(),
            deliver_folder: None,
            mirror_deletes: None,
            flags_to_source: None,
            flags_from_source: None,
        }
    }

    #[test]
    fn an_account_changed_while_another_connection_writes() {
        // Read, then written (and its folder state reset) as one write that
        // waits for the other connection's.
        let p = crate::write_tx_tests::pair();
        let id = insert_account(&p.a, &fields(), b"sealed", 10).unwrap();
        set_folder_state(&p.a, id, "inbox", &FolderState { remote_name: "INBOX".into(), uid_validity: 1, last_uid: 9 }).unwrap();
        let mut f = fields();
        f.username = "other@gmail.com".into();
        let (r, b) = crate::write_tx_tests::while_writing(&p.a, p.b, move |b| update_account(b, id, &f, None, 20));
        assert!(r.unwrap());
        assert_eq!(get_account(&b, id).unwrap().unwrap().username, "other@gmail.com");
        assert!(get_folder_state(&b, id, "inbox").unwrap().is_none());
    }

    #[test]
    fn fetched_mail_appended_for_an_account_with_filters_is_found() {
        let conn = open_test_db();
        let a = insert_account(&conn, &fields(), b"x", 1).unwrap();
        let off = insert_account(&conn, &AccountFields { name: "Work".into(), username: "w@example.com".into(), apply_filters: false, ..fields() }, b"x", 1).unwrap();
        let row = |account_id, key: &str, result: &str, at| LedgerEntry {
            account_id,
            remote_folder: "INBOX".into(),
            remote_uid: 1,
            uid_validity: 1,
            message_key: key.into(),
            size: 10,
            fetched_at: at,
            result: result.into(),
        };
        for e in [
            row(a, "<appended@x>", "append", 1000),
            row(a, "<lmtp@x>", "lmtp", 1000),
            row(a, "<pending@x>", "pending", 1000),
            row(a, "<old@x>", "append", 10),
            row(off, "<nofilters@x>", "append", 1000),
        ] {
            ledger_insert(&conn, &e).unwrap();
        }
        let ids: Vec<String> = ["<appended@x>", "<lmtp@x>", "<pending@x>", "<old@x>", "<nofilters@x>", "<direct@x>"].map(String::from).to_vec();
        let found = |no_lmtp| {
            let mut v: Vec<String> = appended_for_filters(&conn, &ids, 1100, 600, no_lmtp).unwrap().into_iter().collect();
            v.sort();
            v
        };
        assert_eq!(found(false), ["<appended@x>"]);
        assert_eq!(found(true), ["<appended@x>", "<pending@x>"]);
    }

    #[test]
    fn every_account_is_scanned_until_turned_off() {
        let conn = open_test_db();
        let a = insert_account(&conn, &fields(), b"x", 1).unwrap();
        let b = insert_account(&conn, &AccountFields { name: "Work".into(), username: "me@example.com".into(), ..fields() }, b"x", 1).unwrap();
        assert!(get_account(&conn, a).unwrap().unwrap().spam_scan, "on by default");
        spam_scan::set(&conn, a, false).unwrap();
        assert!(!get_account(&conn, a).unwrap().unwrap().spam_scan);
        assert!(get_account(&conn, b).unwrap().unwrap().spam_scan, "only that account");
        let listed: Vec<(i64, bool)> = list_accounts(&conn).unwrap().into_iter().map(|x| (x.id, x.spam_scan)).collect();
        assert_eq!(listed, vec![(a, false), (b, true)]);
        // Saving the other settings leaves it alone.
        update_account(&conn, a, &AccountFields { name: "Gmail 2".into(), ..fields() }, None, 2).unwrap();
        assert!(!get_account(&conn, a).unwrap().unwrap().spam_scan);
        spam_scan::set(&conn, a, true).unwrap();
        assert!(get_account(&conn, a).unwrap().unwrap().spam_scan);
        assert!(spam_scan::off(&conn).unwrap().is_empty());
        // A removed account is forgotten, so one that gets its id later is scanned.
        spam_scan::set(&conn, b, false).unwrap();
        delete_account(&conn, b).unwrap();
        assert!(spam_scan::off(&conn).unwrap().is_empty());
        // A broken value reads as every account scanned.
        conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES ('fetch.spam_scan_off', 'nonsense')", []).unwrap();
        assert!(get_account(&conn, a).unwrap().unwrap().spam_scan);
    }

    #[test]
    fn an_account_colour_is_automatic_until_one_is_picked() {
        let conn = open_test_db();
        let id = insert_account(&conn, &fields(), b"sealed", 10).unwrap();
        assert_eq!(get_account(&conn, id).unwrap().unwrap().colour, None, "automatic");
        assert!(set_colour(&conn, id, "teal").unwrap());
        assert_eq!(get_account(&conn, id).unwrap().unwrap().colour.as_deref(), Some("teal"));
        // Saving the other settings leaves the colour alone.
        update_account(&conn, id, &AccountFields { name: "Work".into(), ..fields() }, None, 20).unwrap();
        assert_eq!(get_account(&conn, id).unwrap().unwrap().colour.as_deref(), Some("teal"));
        assert!(set_colour(&conn, id, "none").unwrap());
        assert_eq!(get_account(&conn, id).unwrap().unwrap().colour.as_deref(), Some("none"), "no dot");
        assert!(set_colour(&conn, id, "auto").unwrap());
        assert_eq!(get_account(&conn, id).unwrap().unwrap().colour, None);
        assert!(!set_colour(&conn, id + 100, "red").unwrap(), "no such account");
        assert!(!colour::all(&conn).unwrap().contains_key(&(id + 100)));
        // A value this version does not know, or a broken map, reads as automatic.
        conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES ('display.account_colours', ?1)", [format!(r#"{{"{id}":"mauve"}}"#)]).unwrap();
        assert_eq!(get_account(&conn, id).unwrap().unwrap().colour, None);
        conn.execute("UPDATE user_meta SET value = 'not json' WHERE key = 'display.account_colours'", []).unwrap();
        assert_eq!(list_accounts(&conn).unwrap()[0].colour, None);
        // Removing the account forgets its colour; one that gets its id later starts automatic.
        let other = insert_account(&conn, &AccountFields { username: "two@example.com".into(), ..fields() }, b"s", 10).unwrap();
        assert!(set_colour(&conn, id, "green").unwrap() && set_colour(&conn, other, "pink").unwrap());
        assert!(delete_account(&conn, id).unwrap());
        assert_eq!(colour::all(&conn).unwrap(), std::collections::HashMap::from([(other, "pink".to_string())]));
        assert_eq!(list_accounts(&conn).unwrap()[0].colour.as_deref(), Some("pink"));
        assert!(colour::valid("orange") && colour::valid("auto") && colour::valid("none"));
        assert!(!colour::valid("") && !colour::valid("#ff0000") && !colour::valid("Blue"));
    }

    fn entry(account_id: i64, key: &str) -> LedgerEntry {
        LedgerEntry {
            account_id,
            remote_folder: "INBOX".into(),
            remote_uid: 5,
            uid_validity: 1,
            message_key: key.into(),
            size: 100,
            fetched_at: 1000,
            result: "append".into(),
        }
    }

    #[test]
    fn removing_an_account_keeps_or_removes_its_identity_and_unlinks_the_calendar() {
        let conn = open_test_db();
        let id = insert_account(&conn, &fields(), b"sealed", 10).unwrap();
        let other = insert_account(&conn, &AccountFields { username: "two@example.com".into(), ..fields() }, b"s", 10).unwrap();
        let own = crate::identities::ensure_account_identity(&conn, id, "me@gmail.com", "Me").unwrap();
        // An unlinked identity with the address is taken over, not doubled.
        let alias = crate::identities::create_identity(
            &conn,
            &crate::identities::CreateIdentity { display_name: String::new(), email: "two@example.com".into(), signature_html: String::new(), is_default: false },
        )
        .unwrap()
        .id;
        assert_eq!(crate::identities::ensure_account_identity(&conn, other, "TWO@example.com", "").unwrap(), alias);
        assert_eq!(crate::identities::account_identity_routes(&conn, id).unwrap().iter().map(|r| r.0).collect::<Vec<_>>(), vec![own]);
        conn.execute(
            "INSERT INTO identity_smtp (identity_id, mode, account_id, host, port, security, updated_at) VALUES (?1, 'account', ?2, 'smtp.gmail.com', 465, 'tls', 0)",
            params![own, id],
        )
        .unwrap();
        conn.execute("INSERT INTO google_accounts (email, refresh_token_enc) VALUES ('me@gmail.com', x'00')", []).unwrap();
        link_calendars(&conn).unwrap();
        let linked: Option<i64> = conn.query_row("SELECT fetch_account_id FROM google_accounts", [], |r| r.get(0)).unwrap();
        assert_eq!(linked, Some(id));
        // Mail already fetched stays here.
        conn.execute(
            "INSERT INTO messages (folder, uid, subject, from_address, from_name, to_addresses, date, flags, size, has_attachments, snippet, message_id)
             VALUES ('INBOX', 1, 'Fetched', 'x@y', '', '[]', '', '', 1, 0, '', '<m@x>')",
            [],
        )
        .ok();
        let before: i64 = conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).unwrap();

        assert!(delete_account_with(&conn, id, IdentityChoice::Keep).unwrap());
        let (account, smtp): (Option<i64>, i64) = conn
            .query_row(
                "SELECT account_id, (SELECT COUNT(*) FROM identity_smtp WHERE identity_id = ?1) FROM identities WHERE id = ?1",
                [own],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((account, smtp), (None, 0), "kept as a mailbox address, back on the default server");
        let linked: Option<i64> = conn.query_row("SELECT fetch_account_id FROM google_accounts", [], |r| r.get(0)).unwrap();
        assert_eq!(linked, None, "the calendar stays on its own");

        assert!(delete_account_with(&conn, other, IdentityChoice::Delete).unwrap());
        assert!(crate::identities::get_identity(&conn, alias).unwrap().is_none());
        assert!(crate::identities::get_identity(&conn, own).unwrap().is_some());
        let after: i64 = conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).unwrap();
        assert_eq!(before, after);
        assert!(!delete_account_with(&conn, other, IdentityChoice::Keep).unwrap());
    }

    #[test]
    fn account_crud_and_cascade() {
        let conn = open_test_db();
        assert!(!has_enabled(&conn));
        let id = insert_account(&conn, &fields(), b"sealed", 10).unwrap();
        assert!(has_enabled(&conn));
        let a = get_account(&conn, id).unwrap().unwrap();
        assert_eq!((a.name.as_str(), a.port, a.cleanup_days, a.password_enc.as_slice()), ("Gmail", 993, Some(7), &b"sealed"[..]));

        set_folder_state(&conn, id, "inbox", &FolderState { remote_name: "INBOX".into(), uid_validity: 1, last_uid: 9 }).unwrap();
        // Saving without a new password keeps the old one; same server keeps the folder state.
        let mut f = fields();
        f.name = "Private".into();
        assert!(update_account(&conn, id, &f, None, 20).unwrap());
        let a = get_account(&conn, id).unwrap().unwrap();
        assert_eq!((a.name.as_str(), a.password_enc.as_slice()), ("Private", &b"sealed"[..]));
        assert!(get_folder_state(&conn, id, "inbox").unwrap().is_some());
        // Another login starts over.
        f.username = "other@gmail.com".into();
        update_account(&conn, id, &f, Some(b"new"), 30).unwrap();
        assert!(get_folder_state(&conn, id, "inbox").unwrap().is_none());
        assert_eq!(get_account(&conn, id).unwrap().unwrap().password_enc, b"new");

        assert!(ledger_insert(&conn, &entry(id, "<a@x>")).unwrap());
        assert!(delete_account(&conn, id).unwrap());
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM fetch_ledger", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert!(!update_account(&conn, id, &f, None, 40).unwrap());
    }

    /// Delete at the source too: off unless asked for, kept when a save does
    /// not say, and its start noted when turned on (kept between levels).
    #[test]
    fn mirroring_deletions_is_off_by_default_and_notes_when_it_was_turned_on() {
        let conn = open_test_db();
        let id = insert_account(&conn, &fields(), b"sealed", 10).unwrap();
        let a = get_account(&conn, id).unwrap().unwrap();
        assert_eq!((a.mirror_deletes.as_str(), a.mirror_since), (mirror::OFF, None));
        let level = |l: Option<&str>| AccountFields { mirror_deletes: l.map(str::to_string), ..fields() };
        update_account(&conn, id, &level(Some(mirror::DELETED)), None, 20).unwrap();
        let a = get_account(&conn, id).unwrap().unwrap();
        assert_eq!((a.mirror_deletes.as_str(), a.mirror_since), (mirror::DELETED, Some(20)));
        // A save from an older client (no level) keeps it; another level keeps the start.
        update_account(&conn, id, &level(None), None, 30).unwrap();
        update_account(&conn, id, &level(Some(mirror::TRASH)), None, 40).unwrap();
        let a = get_account(&conn, id).unwrap().unwrap();
        assert_eq!((a.mirror_deletes.as_str(), a.mirror_since), (mirror::TRASH, Some(20)));
        update_account(&conn, id, &level(Some(mirror::OFF)), None, 50).unwrap();
        update_account(&conn, id, &level(Some(mirror::DELETED)), None, 60).unwrap();
        assert_eq!(get_account(&conn, id).unwrap().unwrap().mirror_since, Some(60), "off and on again starts over");
        let other = insert_account(&conn, &level(Some(mirror::DELETED)), b"sealed", 70).unwrap();
        assert_eq!(get_account(&conn, other).unwrap().unwrap().mirror_since, Some(70));
    }

    /// A rotated secret replaces only the one it was renewed from.
    #[test]
    fn secrets_are_replaced_compare_and_set() {
        let conn = open_test_db();
        let id = insert_account(&conn, &fields(), b"one", 1).unwrap();
        assert!(replace_secret(&conn, id, b"one", b"two").unwrap());
        assert!(!replace_secret(&conn, id, b"one", b"three").unwrap(), "changed meanwhile");
        assert_eq!(get_account(&conn, id).unwrap().unwrap().password_enc, b"two");
    }

    #[test]
    fn unsafe_message_ids_are_not_recorded() {
        let conn = open_test_db();
        let a = insert_account(&conn, &fields(), b"x", 1).unwrap();
        assert!(ledger_insert(&conn, &entry(a, "<a@x>\r\nA1 DELETE INBOX")).is_err());
        assert!(ledger_insert(&conn, &entry(a, "<a b@x>")).is_err());
        assert!(ledger_insert(&conn, &entry(a, "hash:00ff")).unwrap());
    }

    #[test]
    fn ledger_dedups_per_account() {
        let conn = open_test_db();
        let a = insert_account(&conn, &fields(), b"x", 1).unwrap();
        let b = insert_account(&conn, &fields(), b"x", 1).unwrap();
        assert!(ledger_insert(&conn, &entry(a, "<m@x>")).unwrap());
        assert!(!ledger_insert(&conn, &entry(a, "<m@x>")).unwrap());
        // Another account may have fetched the same message.
        assert!(ledger_insert(&conn, &entry(b, "<m@x>")).unwrap());
        let known = ledger_known(&conn, a, &["<m@x>".into(), "<n@x>".into()]).unwrap();
        assert_eq!(known, HashSet::from(["<m@x>".to_string()]));
        assert_eq!(fetched_since(&conn, a, 0), 1);
        assert_eq!(fetched_since(&conn, a, 2000), 0);
        let mut local = entry(a, "<l@x>");
        local.result = "local".into();
        ledger_insert(&conn, &local).unwrap();
        assert_eq!(fetched_since(&conn, a, 0), 1, "mail that was already here is not counted");
    }

    // -- Delete at the source: whose copies are whose (#157) ----------------

    /// Two connected accounts, Work (alice@example.com) and Home
    /// (bob@example.com), both delivering into the inbox, with mirroring on
    /// from time 100.
    fn two_accounts(conn: &Connection) -> (i64, i64) {
        let level = |name: &str, user: &str| AccountFields {
            name: name.into(),
            username: user.into(),
            mirror_deletes: Some(mirror::TRASH.into()),
            ..fields()
        };
        let work = insert_account(conn, &level("Work", "alice@example.com"), b"x", 100).unwrap();
        let home = insert_account(conn, &level("Home", "bob@example.com"), b"x", 100).unwrap();
        for (name, flags) in [("INBOX", ""), ("Sent", "\\Sent"), ("Trash", "\\Trash"), ("Archive", "")] {
            crate::folders::upsert_folder(
                conn,
                crate::folders::UpsertFolderParams { name, delimiter: Some("/"), parent: None, flags_csv: flags, is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 1, highest_modseq: 0 },
            )
            .unwrap();
        }
        (work, home)
    }

    /// A cached copy of `<m@x>` from `from`, of the account named `source`.
    fn copy_here(conn: &Connection, folder: &str, uid: u32, key: &str, from: &str, source: Option<&str>) {
        crate::messages::upsert_message(
            conn,
            folder,
            uid,
            crate::messages::UpsertMessageParams {
                message_id: Some(key), in_reply_to: None, references_header: None, subject: "s", from_address: from, from_name: "",
                to_json: "[]", cc_json: "[]", date: "", date_epoch: 50, flags_csv: "", size: 100, has_attachments: false, snippet: "", reaction: None,
            },
        )
        .unwrap();
        conn.execute("UPDATE messages SET fetched_from = ?3 WHERE folder = ?1 AND uid = ?2", params![folder, uid, source]).unwrap();
    }

    fn fetched(conn: &Connection, account: i64, key: &str, result: &str) -> i64 {
        ledger_insert(conn, &LedgerEntry { result: result.into(), ..entry(account, key) }).unwrap();
        conn.query_row("SELECT id FROM fetch_ledger WHERE account_id = ?1 AND message_key = ?2", params![account, key], |r| r.get(0)).unwrap()
    }

    fn delete_here(conn: &Connection, folder: &str, uid: u32, at: i64) {
        record_deleted(conn, folder, Some(&[uid]), origin::USER, at).unwrap();
        conn.execute("DELETE FROM messages WHERE folder = ?1 AND uid = ?2", params![folder, uid]).unwrap();
    }

    fn to_trash(conn: &Connection, folder: &str, uid: u32, trash_uid: u32) {
        conn.execute("UPDATE messages SET folder = 'Trash', uid = ?3 WHERE folder = ?1 AND uid = ?2", params![folder, uid, trash_uid]).unwrap();
    }

    /// (ledger id, reason) of the account's candidates.
    fn candidates(conn: &Connection, account: i64, trash: bool) -> Vec<(i64, MirrorReason)> {
        mirror_candidates(conn, account, 100, trash, 200).unwrap().into_iter().map(|c| (c.ledger_id, c.reason)).collect()
    }

    /// #157: Work sends to Home through Rave. The copy in Sent is what Work
    /// sent, not Home's mail: Home's received copy deleted (or put in the
    /// Trash) here goes at Home's source.
    #[test]
    fn another_accounts_sent_copy_does_not_keep_a_deleted_message() {
        let conn = open_test_db();
        let (_, home) = two_accounts(&conn);
        let row = fetched(&conn, home, "<m@x>", "lmtp");
        copy_here(&conn, "Sent", 1, "<m@x>", "alice@example.com", None);
        copy_here(&conn, "INBOX", 1, "<m@x>", "alice@example.com", Some("Home"));
        assert!(candidates(&conn, home, true).is_empty());

        to_trash(&conn, "INBOX", 1, 1);
        let c = mirror_candidates(&conn, home, 100, true, 200).unwrap();
        assert_eq!(c.iter().map(|c| (c.ledger_id, c.reason)).collect::<Vec<_>>(), vec![(row, MirrorReason::Trash)]);
        assert_eq!(c[0].proof.iter().map(|p| p.folder.as_str()).collect::<Vec<_>>(), vec!["Trash"], "the copy in the Trash is the proof, not the one in Sent");
        assert!(candidates(&conn, home, false).is_empty(), "the Trash alone needs the Trash level");

        delete_here(&conn, "Trash", 1, 200);
        assert_eq!(candidates(&conn, home, false), vec![(row, MirrorReason::Deleted)]);
        // The sent copy stays where it is.
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM messages WHERE folder = 'Sent'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    /// Another account's address in Sent does not settle whose the message
    /// is when this account may have sent it itself (a "send mail as" alias
    /// Rave does not know): its ledger row found the message here (`local`)
    /// or came from the source's Sent folder or All Mail. Then the Sent copy
    /// keeps the message at the source, as any copy that may be its own.
    #[test]
    fn a_sent_copy_from_another_accounts_address_keeps_what_this_account_may_have_sent() {
        let conn = open_test_db();
        let (_, home) = two_accounts(&conn);
        let from = |key: &str, remote_folder: &str, result: &str| {
            ledger_insert(&conn, &LedgerEntry { remote_folder: remote_folder.into(), result: result.into(), ..entry(home, key) }).unwrap();
            conn.query_row("SELECT id FROM fetch_ledger WHERE account_id = ?1 AND message_key = ?2", params![home, key], |r| r.get::<_, i64>(0)).unwrap()
        };
        let delivered = from("<d@x>", "INBOX", "lmtp");
        let found_here = from("<l@x>", "INBOX", "local");
        let all_mail = from("<a@x>", "[Gmail]/All Mail", "append");
        let sent = from("<s@x>", "Sent Items", "lmtp");
        for (uid, key) in [(1, "<d@x>"), (2, "<l@x>"), (3, "<a@x>"), (4, "<s@x>")] {
            copy_here(&conn, "Sent", uid, key, "alice@example.com", None);
            copy_here(&conn, "INBOX", uid, key, "alice@example.com", Some("Home"));
            delete_here(&conn, "INBOX", uid, 200);
        }
        assert_eq!(candidates(&conn, home, true), vec![(delivered, MirrorReason::Deleted)]);
        for id in [found_here, all_mail, sent] {
            assert!(!candidates(&conn, home, true).iter().any(|c| c.0 == id), "ledger row {id}");
        }
        // The Sent copy deleted too: nothing keeps them any longer.
        for uid in 1..=4 {
            delete_here(&conn, "Sent", uid, 200);
        }
        let mut all = candidates(&conn, home, true);
        all.sort_by_key(|c| c.0);
        assert_eq!(all, vec![(delivered, MirrorReason::Deleted), (found_here, MirrorReason::Deleted), (all_mail, MirrorReason::Deleted), (sent, MirrorReason::Deleted)]);
    }

    #[test]
    fn sent_copies_are_waived_only_for_deliveries_from_received_mail() {
        assert!(MirrorOwners::waives_sent("lmtp", "INBOX"));
        assert!(MirrorOwners::waives_sent("append", "Spam"));
        assert!(!MirrorOwners::waives_sent("local", "INBOX"));
        assert!(!MirrorOwners::waives_sent("lmtp", "[Gmail]/All Mail"));
        assert!(!MirrorOwners::waives_sent("lmtp", "[Gmail]/Alla mail"));
        assert!(!MirrorOwners::waives_sent("append", "INBOX.Sent"));
        assert!(!MirrorOwners::waives_sent("append", "Sent Mail"));
    }

    /// Messages kept by a copy in another folder are not read again every
    /// run: however many there are, they do not hide one that can go.
    #[test]
    fn many_kept_messages_do_not_hide_one_that_can_go() {
        let conn = open_test_db();
        let (_, home) = two_accounts(&conn);
        let gone = fetched(&conn, home, "<gone@x>", "lmtp");
        copy_here(&conn, "INBOX", 1, "<gone@x>", "carol@example.com", Some("Home"));
        delete_here(&conn, "INBOX", 1, 150);
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..MIRROR_SCAN_ROWS as u32 + 5 {
            let key = format!("<kept{i}@x>");
            fetched(&tx, home, &key, "lmtp");
            copy_here(&tx, "INBOX", 10 + i, &key, "carol@example.com", Some("Home"));
            copy_here(&tx, "Archive", 10 + i, &key, "carol@example.com", None);
            delete_here(&tx, "INBOX", 10 + i, 200);
        }
        tx.commit().unwrap();
        assert_eq!(candidates(&conn, home, true), vec![(gone, MirrorReason::Deleted)]);
        assert_eq!(mirror_candidates(&conn, home, 100, true, 1).unwrap().len(), 1);
    }

    /// The safeguard stands for every copy that may be the account's own: one
    /// moved to another folder, mail the account sent itself, a Sent copy
    /// from an address no account has.
    #[test]
    fn a_copy_that_may_be_the_accounts_own_still_keeps_it() {
        let conn = open_test_db();
        let (_, home) = two_accounts(&conn);
        // Also in Archive here.
        let archived = fetched(&conn, home, "<a@x>", "lmtp");
        copy_here(&conn, "INBOX", 1, "<a@x>", "carol@example.com", Some("Home"));
        copy_here(&conn, "Archive", 1, "<a@x>", "carol@example.com", Some(""));
        // Sent to itself: at Gmail the sent and the received copy are one message.
        let to_self = fetched(&conn, home, "<s@x>", "lmtp");
        copy_here(&conn, "Sent", 2, "<s@x>", "bob@example.com", None);
        copy_here(&conn, "INBOX", 2, "<s@x>", "bob@example.com", Some("Home"));
        // Sent from an address Rave cannot tie to an account.
        let unknown = fetched(&conn, home, "<u@x>", "lmtp");
        copy_here(&conn, "Sent", 3, "<u@x>", "dave@example.com", None);
        copy_here(&conn, "INBOX", 3, "<u@x>", "dave@example.com", Some("Home"));
        // The other account's sent copy, and the account's own copy archived.
        let both = fetched(&conn, home, "<b@x>", "lmtp");
        copy_here(&conn, "Sent", 4, "<b@x>", "alice@example.com", None);
        copy_here(&conn, "INBOX", 4, "<b@x>", "alice@example.com", Some("Home"));
        copy_here(&conn, "Archive", 4, "<b@x>", "alice@example.com", None);
        for uid in 1..=4 {
            delete_here(&conn, "INBOX", uid, 200);
        }
        assert!(candidates(&conn, home, true).is_empty());
        conn.execute("DELETE FROM messages WHERE folder != 'INBOX'", []).unwrap();
        let mut all = candidates(&conn, home, true);
        all.sort_by_key(|c| c.0);
        assert_eq!(all, vec![(archived, MirrorReason::Deleted), (to_self, MirrorReason::Deleted), (unknown, MirrorReason::Deleted), (both, MirrorReason::Deleted)]);
    }

    /// Mail to both accounts, fetched by both: each account's copy is its own,
    /// and deleting one does not wait for the other. A copy only counts as
    /// the other account's when that account fetched one.
    #[test]
    fn mail_fetched_by_two_accounts_is_mirrored_per_account() {
        let conn = open_test_db();
        let (work, home) = two_accounts(&conn);
        fetched(&conn, work, "<c@x>", "lmtp");
        let home_row = fetched(&conn, home, "<c@x>", "append");
        copy_here(&conn, "INBOX", 1, "<c@x>", "carol@example.com", Some("Work"));
        copy_here(&conn, "INBOX", 2, "<c@x>", "carol@example.com", Some("Home"));
        to_trash(&conn, "INBOX", 2, 1);
        assert_eq!(candidates(&conn, home, true), vec![(home_row, MirrorReason::Trash)]);
        assert!(candidates(&conn, work, true).is_empty(), "Work's copy is still in the inbox");
        delete_here(&conn, "Trash", 1, 200);
        assert_eq!(candidates(&conn, home, false), vec![(home_row, MirrorReason::Deleted)]);
        assert!(candidates(&conn, work, false).is_empty());

        // Work only found it here (Home's copy): the copy may be Home's own.
        fetched(&conn, work, "<d@x>", "local");
        let home_d = fetched(&conn, home, "<d@x>", "lmtp");
        copy_here(&conn, "INBOX", 3, "<d@x>", "carol@example.com", Some("Work"));
        copy_here(&conn, "INBOX", 4, "<d@x>", "carol@example.com", Some("Home"));
        delete_here(&conn, "INBOX", 4, 200);
        assert!(!candidates(&conn, home, false).iter().any(|c| c.0 == home_d));
        // Two copies classified as Work's, Work having fetched one: the
        // other one still keeps Home's.
        let work_e = fetched(&conn, work, "<e@x>", "lmtp");
        let home_e = fetched(&conn, home, "<e@x>", "lmtp");
        copy_here(&conn, "INBOX", 5, "<e@x>", "carol@example.com", Some("Work"));
        copy_here(&conn, "INBOX", 6, "<e@x>", "carol@example.com", Some("Work"));
        copy_here(&conn, "INBOX", 7, "<e@x>", "carol@example.com", Some("Home"));
        delete_here(&conn, "INBOX", 7, 200);
        assert!(!candidates(&conn, home, false).iter().any(|c| c.0 == home_e));
        assert!(!candidates(&conn, work, false).iter().any(|c| c.0 == work_e));
    }

    /// Deleting what another account sent is not deleting this account's
    /// mail: with this account's copy gone before mirroring was on, its
    /// message stays at the source.
    #[test]
    fn deleting_another_accounts_sent_copy_mirrors_nothing() {
        let conn = open_test_db();
        let (_, home) = two_accounts(&conn);
        fetched(&conn, home, "<m@x>", "lmtp");
        copy_here(&conn, "INBOX", 1, "<m@x>", "alice@example.com", Some("Home"));
        copy_here(&conn, "Sent", 1, "<m@x>", "alice@example.com", None);
        delete_here(&conn, "INBOX", 1, 50);
        delete_here(&conn, "Sent", 1, 200);
        assert!(candidates(&conn, home, true).is_empty());
    }

    /// Turned on with the Trash not fully loaded: a message whose only copies
    /// left outside the Trash are another account's may be in the Trash, and
    /// is settled as put there before, like one with no copy left.
    #[test]
    fn turning_on_with_a_partial_trash_ignores_other_accounts_copies() {
        let conn = open_test_db();
        let (_, home) = two_accounts(&conn);
        conn.execute("UPDATE folders SET total_count = 5 WHERE name = 'Trash'", []).unwrap();
        let sent_only = fetched(&conn, home, "<m@x>", "lmtp");
        copy_here(&conn, "Sent", 1, "<m@x>", "alice@example.com", None);
        let in_inbox = fetched(&conn, home, "<i@x>", "lmtp");
        copy_here(&conn, "Sent", 2, "<i@x>", "alice@example.com", None);
        copy_here(&conn, "INBOX", 1, "<i@x>", "alice@example.com", Some("Home"));
        let gone = fetched(&conn, home, "<g@x>", "lmtp");
        assert_eq!(settle_trashed_before(&conn, home, 150).unwrap(), 2);
        let result = |id: i64| conn.query_row("SELECT mirror_result FROM fetch_ledger WHERE id = ?1", [id], |r| r.get::<_, Option<String>>(0)).unwrap();
        assert_eq!(result(sent_only).as_deref(), Some(settled::TRASHED_BEFORE));
        assert_eq!(result(gone).as_deref(), Some(settled::TRASHED_BEFORE));
        assert_eq!(result(in_inbox), None);
    }
}
