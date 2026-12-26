//! People outside Rave (Files-only accounts): someone a user shares Files
//! with who has no mailbox here, such as a bookkeeper. They sign in with
//! their email address and a password they chose from a one-time link, and
//! see only *Shared with me*, read-only. See docs/files.md
//! ("People outside Rave") and `routes::files_external`.
//!
//! An account lives only in the server database (`external_users`); it never
//! has a data directory or a user database. Its sessions carry the user hash
//! `ext-<id>` ([`hash_of`]), which no data directory can have (those are hex),
//! and the shares made with it are ordinary `file_shares` rows with that
//! hash as the recipient. Each inviter's shares are visible to the account
//! only while the inviter's row in `external_user_inviters` is there and not
//! disabled (`files::sharing::shares_for`).

use rand::RngCore;
use rusqlite::{Connection, OptionalExtension, params};
use rave_db::{DbContext, DbError};


/// How long an onboarding link works.
pub const INVITE_TTL_SECS: i64 = 7 * 24 * 3600;

/// An account password's length (characters; bytes for the upper bound).
pub const MIN_PASSWORD: usize = 10;
pub const MAX_PASSWORD: usize = 256;

/// The longest name and address accepted.
pub const MAX_NAME: usize = 200;
pub const MAX_EMAIL: usize = 320;

/// How many people outside Rave one user may have invited.
pub const MAX_PER_INVITER: i64 = 100;

/// Wrong passwords from one source before it is locked out of the account,
/// and for how long (as sign-in's two-step lockout, `mfa::totp`).
pub const MAX_FAILURES: i64 = 5;
pub const LOCKOUT_SECS: i64 = 900;

/// Whose count a wrong password for an unknown address goes to (no account
/// id has this shape): so a failed sign-in does the same work either way.
pub const UNKNOWN_ACCOUNT: &str = "-";


pub use rave_db::pool::{EXTERNAL_HASH_PREFIX as HASH_PREFIX, is_external_hash};

/// The user hash of an account's sessions and shares.
pub fn hash_of(id: &str) -> String {
    format!("{HASH_PREFIX}{id}")
}

/// The account id in an external user hash.
pub fn id_of(user_hash: &str) -> Option<&str> {
    user_hash.strip_prefix(HASH_PREFIX).filter(|id| !id.is_empty())
}

/// A new account id: 16 random bytes, hex.
pub fn new_id() -> String {
    let mut b = [0u8; 16];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// An address as accounts are keyed: trimmed, lower case.
pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

/// Whether `email` looks like an address (one `@`, something on each side,
/// no spaces or control characters, a dot in the domain).
pub fn email_ok(email: &str) -> bool {
    if email.is_empty() || email.len() > MAX_EMAIL || email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    match email.split_once('@') {
        Some((local, domain)) => !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !domain.contains('@'),
        None => false,
    }
}

/// Whether a password may be an account's.
pub fn password_ok(password: &str) -> bool {
    password.chars().count() >= MIN_PASSWORD && password.len() <= MAX_PASSWORD
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExternalUser {
    pub id: String,
    pub email: String,
    pub name: String,
    pub password_hash: Option<String>,
    pub created_at: i64,
    pub password_set_at: Option<i64>,
    pub last_login_at: Option<i64>,
    pub previous_login_at: Option<i64>,
    pub disabled_at: Option<i64>,
    pub invite_expires_at: Option<i64>,
}

impl ExternalUser {
    pub fn user_hash(&self) -> String {
        hash_of(&self.id)
    }

    /// Whether a live onboarding link has been sent.
    pub fn invite_pending(&self, now: i64) -> bool {
        self.invite_expires_at.is_some_and(|e| e > now)
    }
}

const USER_COLS: &str =
    "id, email, name, password_hash, created_at, password_set_at, last_login_at, disabled_at, invite_expires_at, previous_login_at";

fn user_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ExternalUser> {
    Ok(ExternalUser {
        id: r.get(0)?,
        email: r.get(1)?,
        name: r.get(2)?,
        password_hash: r.get(3)?,
        created_at: r.get(4)?,
        password_set_at: r.get(5)?,
        last_login_at: r.get(6)?,
        disabled_at: r.get(7)?,
        invite_expires_at: r.get(8)?,
        previous_login_at: r.get(9)?,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inviter {
    pub user_id: String,
    pub inviter_hash: String,
    pub inviter_login: String,
    pub created_at: i64,
    pub disabled_at: Option<i64>,
}

const INVITER_COLS: &str = "user_id, inviter_hash, inviter_login, created_at, disabled_at";

fn inviter_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Inviter> {
    Ok(Inviter { user_id: r.get(0)?, inviter_hash: r.get(1)?, inviter_login: r.get(2)?, created_at: r.get(3)?, disabled_at: r.get(4)? })
}

pub fn by_id(conn: &Connection, id: &str) -> Result<Option<ExternalUser>, DbError> {
    conn.query_row(&format!("SELECT {USER_COLS} FROM external_users WHERE id = ?1"), [id], user_row).optional().context("external users")
}

pub fn by_email(conn: &Connection, email: &str) -> Result<Option<ExternalUser>, DbError> {
    conn.query_row(&format!("SELECT {USER_COLS} FROM external_users WHERE email = ?1"), [normalize_email(email)], user_row)
        .optional()
        .context("external users")
}

/// Whether `email` is (any spelling of) a login this server's database knows:
/// a mailbox user, who never signs in as an external account.
pub fn is_known_login(conn: &Connection, email: &str) -> Result<bool, DbError> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE rave_lower(login) = rave_lower(?1))", [email.trim()], |r| r.get(0)).context("external users")
}

/// What [`invite`] did.
#[derive(Debug, PartialEq)]
pub enum Invited {
    /// The account (new or existing) and whether this inviter is new to it.
    Ok { user: ExternalUser, new_account: bool, new_inviter: bool },
    /// The inviter has [`MAX_PER_INVITER`] people already.
    Limit,
}

/// The account for `email` (made, with `name`, when there is none) with
/// `inviter` among its inviters. An existing account keeps its name. A
/// disabled inviter row stays disabled.
pub fn invite(conn: &Connection, email: &str, name: &str, inviter_hash: &str, inviter_login: &str, now: i64) -> Result<Invited, DbError> {
    let email = normalize_email(email);
    let tx = rave_db::write_tx(conn).context("external users")?;
    let existing = by_email(&tx, &email)?;
    let known = match &existing {
        Some(u) => inviter(&tx, &u.id, inviter_hash)?.is_some(),
        None => false,
    };
    if !known {
        let n: i64 = tx.query_row("SELECT COUNT(*) FROM external_user_inviters WHERE inviter_hash = ?1", [inviter_hash], |r| r.get(0)).context("external users")?;
        if n >= MAX_PER_INVITER {
            return Ok(Invited::Limit);
        }
    }
    let (user, new_account) = match existing {
        Some(u) => (u, false),
        None => {
            let id = new_id();
            tx.execute(
                "INSERT INTO external_users (id, email, name, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, email, name.trim(), now],
            )
            .context("external users")?;
            (by_id(&tx, &id)?.ok_or(DbError::no_row("external users: the new account is gone"))?, true)
        }
    };
    if !known {
        tx.execute(
            "INSERT INTO external_user_inviters (user_id, inviter_hash, inviter_login, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![user.id, inviter_hash, inviter_login, now],
        )
        .context("external users")?;
    }
    tx.commit().context("external users")?;
    Ok(Invited::Ok { user, new_account, new_inviter: !known })
}

/// Store a new onboarding link's token hash (the old link stops working).
pub fn set_invite(conn: &Connection, id: &str, token_sha256: &str, expires_at: i64) -> Result<bool, DbError> {
    conn.execute(
        "UPDATE external_users SET invite_sha256 = ?2, invite_expires_at = ?3 WHERE id = ?1 AND disabled_at IS NULL",
        params![id, token_sha256, expires_at],
    )
    .map(|n| n == 1)
    .context("external users")
}

/// The account a live onboarding link belongs to (not disabled).
pub fn by_invite(conn: &Connection, token_sha256: &str, now: i64) -> Result<Option<ExternalUser>, DbError> {
    conn.query_row(
        &format!("SELECT {USER_COLS} FROM external_users WHERE invite_sha256 = ?1 AND invite_expires_at > ?2 AND disabled_at IS NULL"),
        params![token_sha256, now],
        user_row,
    )
    .optional()
    .context("external users")
}

/// Use an onboarding link: set the password and end the link, in one step
/// (a second use finds nothing). The account, when the link was live.
pub fn take_invite(conn: &Connection, token_sha256: &str, password_hash: &str, now: i64) -> Result<Option<ExternalUser>, DbError> {
    let id: Option<String> = conn
        .query_row(
            "UPDATE external_users SET password_hash = ?2, password_set_at = ?3, invite_sha256 = NULL, invite_expires_at = NULL
             WHERE invite_sha256 = ?1 AND invite_expires_at > ?3 AND disabled_at IS NULL
             RETURNING id",
            params![token_sha256, password_hash, now],
            |r| r.get(0),
        )
        .optional()
        .context("external users")?;
    match id {
        Some(id) => by_id(conn, &id),
        None => Ok(None),
    }
}

pub fn set_password(conn: &Connection, id: &str, password_hash: &str, now: i64) -> Result<bool, DbError> {
    conn.execute("UPDATE external_users SET password_hash = ?2, password_set_at = ?3 WHERE id = ?1", params![id, password_hash, now])
        .map(|n| n == 1)
        .context("external users")
}

/// A sign-in: the last one becomes the previous (what is new is counted
/// from there).
pub fn record_login(conn: &Connection, id: &str, now: i64) -> Result<(), DbError> {
    conn.execute("UPDATE external_users SET previous_login_at = last_login_at, last_login_at = ?2 WHERE id = ?1", params![id, now])
        .map(|_| ())
        .context("external users")
}

pub fn inviter(conn: &Connection, user_id: &str, inviter_hash: &str) -> Result<Option<Inviter>, DbError> {
    conn.query_row(
        &format!("SELECT {INVITER_COLS} FROM external_user_inviters WHERE user_id = ?1 AND inviter_hash = ?2"),
        params![user_id, inviter_hash],
        inviter_row,
    )
    .optional()
    .context("external users")
}

pub fn inviters(conn: &Connection, user_id: &str) -> Result<Vec<Inviter>, DbError> {
    let mut stmt = conn
        .prepare(&format!("SELECT {INVITER_COLS} FROM external_user_inviters WHERE user_id = ?1 ORDER BY created_at, inviter_hash"))
        .context("external users")?;
    let rows = stmt.query_map([user_id], inviter_row).context("external users")?;
    rows.collect::<Result<_, _>>().context("external users")
}

/// The people a user invited, with their row for that user, by name.
pub fn of_inviter(conn: &Connection, inviter_hash: &str) -> Result<Vec<(ExternalUser, Inviter)>, DbError> {
    let cols: String = USER_COLS.split(", ").map(|c| format!("u.{c}")).collect::<Vec<_>>().join(", ");
    let icols: String = INVITER_COLS.split(", ").map(|c| format!("i.{c}")).collect::<Vec<_>>().join(", ");
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {cols}, {icols} FROM external_users u JOIN external_user_inviters i ON i.user_id = u.id
             WHERE i.inviter_hash = ?1 ORDER BY rave_lower(u.name), u.email"
        ))
        .context("external users")?;
    let rows = stmt
        .query_map([inviter_hash], |r| {
            let u = user_row(r)?;
            let i = Inviter { user_id: r.get(10)?, inviter_hash: r.get(11)?, inviter_login: r.get(12)?, created_at: r.get(13)?, disabled_at: r.get(14)? };
            Ok((u, i))
        })
        .context("external users")?;
    rows.collect::<Result<_, _>>().context("external users")
}

/// Every account (administrators), by address.
pub fn all(conn: &Connection) -> Result<Vec<ExternalUser>, DbError> {
    let mut stmt = conn.prepare(&format!("SELECT {USER_COLS} FROM external_users ORDER BY email")).context("external users")?;
    let rows = stmt.query_map([], user_row).context("external users")?;
    rows.collect::<Result<_, _>>().context("external users")
}

/// Turn one inviter's access off (`Some(now)`) or on again (`None`).
pub fn set_inviter_disabled(conn: &Connection, user_id: &str, inviter_hash: &str, at: Option<i64>) -> Result<bool, DbError> {
    conn.execute(
        "UPDATE external_user_inviters SET disabled_at = ?3 WHERE user_id = ?1 AND inviter_hash = ?2",
        params![user_id, inviter_hash, at],
    )
    .map(|n| n == 1)
    .context("external users")
}

/// Disable the account (`Some(now)`: no sign-in, its onboarding link ends)
/// or enable it again (`None`).
pub fn set_disabled(conn: &Connection, id: &str, at: Option<i64>) -> Result<bool, DbError> {
    let n = match at {
        Some(at) => conn.execute(
            "UPDATE external_users SET disabled_at = ?2, invite_sha256 = NULL, invite_expires_at = NULL WHERE id = ?1",
            params![id, at],
        ),
        None => conn.execute("UPDATE external_users SET disabled_at = NULL WHERE id = ?1", [id]),
    }
    .context("external users")?;
    Ok(n == 1)
}

/// Delete an account, the shares made with it and what is kept about it.
fn delete_in(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM file_share_tags WHERE share_id IN (SELECT id FROM file_shares WHERE recipient_hash = ?1)", [hash_of(id)])
        .context("external users")?;
    conn.execute("DELETE FROM file_shares WHERE recipient_hash = ?1", [hash_of(id)]).context("external users")?;
    conn.execute("DELETE FROM external_user_seen WHERE user_id = ?1", [id]).context("external users")?;
    conn.execute("DELETE FROM external_user_inviters WHERE user_id = ?1", [id]).context("external users")?;
    conn.execute("DELETE FROM external_user_lockouts WHERE user_id = ?1", [id]).context("external users")?;
    conn.execute("DELETE FROM external_users WHERE id = ?1", [id]).context("external users")?;
    Ok(())
}

/// Delete an account (administrators). Its inviters, for their log.
pub fn delete(conn: &Connection, id: &str) -> Result<Vec<Inviter>, DbError> {
    let tx = rave_db::write_tx(conn).context("external users")?;
    let who = inviters(&tx, id)?;
    delete_in(&tx, id)?;
    tx.commit().context("external users")?;
    Ok(who)
}

/// What [`remove_inviter`] did.
#[derive(Debug, PartialEq)]
pub struct Removed {
    pub shares: usize,
    /// No inviter was left: the account went too.
    pub account_deleted: bool,
}

/// An inviter removes the person: their shares with them and their row;
/// the account goes when no inviter is left. `None` when they had not
/// invited them.
pub fn remove_inviter(conn: &Connection, user_id: &str, inviter_hash: &str) -> Result<Option<Removed>, DbError> {
    let tx = rave_db::write_tx(conn).context("external users")?;
    let gone = remove_inviter_in(&tx, user_id, inviter_hash)?;
    tx.commit().context("external users")?;
    Ok(gone)
}

fn remove_inviter_in(conn: &Connection, user_id: &str, inviter_hash: &str) -> Result<Option<Removed>, DbError> {
    let n = conn
        .execute("DELETE FROM external_user_inviters WHERE user_id = ?1 AND inviter_hash = ?2", params![user_id, inviter_hash])
        .context("external users")?;
    if n == 0 {
        return Ok(None);
    }
    conn.execute(
        "DELETE FROM file_share_tags WHERE share_id IN (SELECT id FROM file_shares WHERE owner_hash = ?1 AND recipient_hash = ?2)",
        params![inviter_hash, hash_of(user_id)],
    )
    .context("external users")?;
    let shares = conn
        .execute("DELETE FROM file_shares WHERE owner_hash = ?1 AND recipient_hash = ?2", params![inviter_hash, hash_of(user_id)])
        .context("external users")?;
    conn.execute("DELETE FROM external_user_seen WHERE user_id = ?1 AND owner_hash = ?2", params![user_id, inviter_hash]).context("external users")?;
    let left: i64 = conn.query_row("SELECT COUNT(*) FROM external_user_inviters WHERE user_id = ?1", [user_id], |r| r.get(0)).context("external users")?;
    let account_deleted = left == 0;
    if account_deleted {
        delete_in(conn, user_id)?;
    }
    Ok(Some(Removed { shares, account_deleted }))
}

/// A user's data was deleted (`files::sharing::forget_user`): the people
/// they invited lose them as an inviter, and an account left with none goes.
/// Runs inside the caller's transaction.
pub fn forget_inviter(conn: &Connection, inviter_hash: &str) -> Result<(), DbError> {
    let ids: Vec<String> = {
        let mut stmt = conn.prepare("SELECT user_id FROM external_user_inviters WHERE inviter_hash = ?1").context("external users")?;
        let rows = stmt.query_map([inviter_hash], |r| r.get(0)).context("external users")?;
        rows.collect::<Result<_, _>>().context("external users")?
    };
    for id in ids {
        remove_inviter_in(conn, &id, inviter_hash)?;
    }
    Ok(())
}

/// The data directory `from` became `to` (LOGIN_CASE): the inviter rows follow.
pub fn move_inviter(conn: &Connection, from: &str, to: &str) -> Result<(), DbError> {
    conn.execute("UPDATE OR IGNORE external_user_inviters SET inviter_hash = ?2 WHERE inviter_hash = ?1", params![from, to]).context("external users")?;
    conn.execute("DELETE FROM external_user_inviters WHERE inviter_hash = ?1", [from]).context("external users")?;
    conn.execute("UPDATE OR IGNORE external_user_seen SET owner_hash = ?2 WHERE owner_hash = ?1", params![from, to]).context("external users")?;
    conn.execute("DELETE FROM external_user_seen WHERE owner_hash = ?1", [from]).context("external users")?;
    Ok(())
}

/// Why an account cannot be signed in to (or a session of it go on).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Unknown,
    Disabled,
    /// No password chosen yet.
    NoPassword,
    /// No inviter is left who has not turned them off.
    NoInviter,
    /// Every inviter who has them on has a Rave account that is disabled
    /// (or being deleted): nothing of theirs can be seen.
    NoActiveInviter,
    /// The address is a mailbox user's now: the mailbox wins.
    Mailbox,
}

/// The account when it may be used now: there, not disabled, with a
/// password, at least one inviter who has not turned it off and whose Rave
/// account is active, and an address that no mailbox user of this server has.
pub fn usable(conn: &Connection, id: &str) -> Result<Result<ExternalUser, Refusal>, DbError> {
    let Some(user) = by_id(conn, id)? else { return Ok(Err(Refusal::Unknown)) };
    if user.disabled_at.is_some() {
        return Ok(Err(Refusal::Disabled));
    }
    if user.password_hash.is_none() {
        return Ok(Err(Refusal::NoPassword));
    }
    let live: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM external_user_inviters WHERE user_id = ?1 AND disabled_at IS NULL)", [id], |r| r.get(0))
        .context("external users")?;
    if !live {
        return Ok(Err(Refusal::NoInviter));
    }
    let active: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM external_user_inviters i WHERE i.user_id = ?1 AND i.disabled_at IS NULL
               AND EXISTS(SELECT 1 FROM users u WHERE u.user_hash = i.inviter_hash AND u.disabled_at IS NULL AND u.deletion_pending_at IS NULL))",
            [id],
            |r| r.get(0),
        )
        .context("external users")?;
    if !active {
        return Ok(Err(Refusal::NoActiveInviter));
    }
    if is_known_login(conn, &user.email)? {
        return Ok(Err(Refusal::Mailbox));
    }
    Ok(Ok(user))
}

// ---------------------------------------------------------------------------
// Seen files
// ---------------------------------------------------------------------------

/// Mark files of an owner as seen (`true`) or not.
pub fn set_seen(conn: &Connection, id: &str, owner_hash: &str, file_ids: &[i64], seen: bool, now: i64) -> Result<(), DbError> {
    let tx = rave_db::write_tx(conn).context("external users")?;
    for f in file_ids {
        if seen {
            tx.execute(
                "INSERT INTO external_user_seen (user_id, owner_hash, file_id, seen_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (user_id, owner_hash, file_id) DO UPDATE SET seen_at = excluded.seen_at",
                params![id, owner_hash, f, now],
            )
            .context("external users")?;
        } else {
            tx.execute("DELETE FROM external_user_seen WHERE user_id = ?1 AND owner_hash = ?2 AND file_id = ?3", params![id, owner_hash, f])
                .context("external users")?;
        }
    }
    tx.commit().context("external users")
}

/// Which of an owner's files the person marked as seen.
pub fn seen_of(conn: &Connection, id: &str, owner_hash: &str) -> Result<std::collections::HashSet<i64>, DbError> {
    let mut stmt = conn.prepare("SELECT file_id FROM external_user_seen WHERE user_id = ?1 AND owner_hash = ?2").context("external users")?;
    let rows = stmt.query_map(params![id, owner_hash], |r| r.get(0)).context("external users")?;
    rows.collect::<Result<_, _>>().context("external users")
}

// ---------------------------------------------------------------------------
// The tags a share's recipient may set
// ---------------------------------------------------------------------------

/// A row of `file_share_tags` that is no tag: the share's recipient is not
/// shown its document fields (*Show document fields* off in the Share
/// dialog; on without it). Kept with the share's tags so it goes wherever
/// they go (the share removed, the person removed), without a migration;
/// no tag id has this shape (they are UUIDs).
pub const FIELDS_HIDDEN: &str = "~fields-hidden";

/// The owner's tags the share's recipient may put on and take off.
pub fn share_tags(conn: &Connection, share_id: &str) -> Result<Vec<String>, DbError> {
    let mut stmt = conn.prepare("SELECT tag_id FROM file_share_tags WHERE share_id = ?1 AND tag_id <> ?2 ORDER BY tag_id").context("external users")?;
    let rows = stmt.query_map(params![share_id, FIELDS_HIDDEN], |r| r.get(0)).context("external users")?;
    rows.collect::<Result<_, _>>().context("external users")
}

/// Whether the share's recipient sees the document fields of its files.
pub fn fields_shown(conn: &Connection, share_id: &str) -> Result<bool, DbError> {
    conn.query_row("SELECT NOT EXISTS(SELECT 1 FROM file_share_tags WHERE share_id = ?1 AND tag_id = ?2)", params![share_id, FIELDS_HIDDEN], |r| r.get(0))
        .context("external users")
}

/// Show the share's recipient its files' document fields, or not.
pub fn set_fields_shown(conn: &Connection, share_id: &str, shown: bool) -> Result<(), DbError> {
    if shown {
        conn.execute("DELETE FROM file_share_tags WHERE share_id = ?1 AND tag_id = ?2", params![share_id, FIELDS_HIDDEN]).context("external users")?;
    } else {
        conn.execute("INSERT OR IGNORE INTO file_share_tags (share_id, tag_id) VALUES (?1, ?2)", params![share_id, FIELDS_HIDDEN]).context("external users")?;
    }
    Ok(())
}

/// Replace the tags a share's recipient may set (*Show document fields*
/// stays as it is).
pub fn set_share_tags(conn: &Connection, share_id: &str, tag_ids: &[String]) -> Result<(), DbError> {
    let tx = rave_db::write_tx(conn).context("external users")?;
    tx.execute("DELETE FROM file_share_tags WHERE share_id = ?1 AND tag_id <> ?2", params![share_id, FIELDS_HIDDEN]).context("external users")?;
    for t in tag_ids {
        tx.execute("INSERT OR IGNORE INTO file_share_tags (share_id, tag_id) VALUES (?1, ?2)", params![share_id, t]).context("external users")?;
    }
    tx.commit().context("external users")
}

// ---------------------------------------------------------------------------
// Their signed-in devices
// ---------------------------------------------------------------------------

/// End every session of the account from before now (as a new password
/// does: a session is only good while `password_set_at` is not after it
/// began, `auth::middleware`), also those persisted and not restored yet.
/// The caller signs this browser in again.
pub fn end_sessions(conn: &Connection, id: &str, now: i64) -> Result<(), DbError> {
    conn.execute("UPDATE external_users SET password_set_at = ?2 WHERE id = ?1 AND password_hash IS NOT NULL", params![id, now]).context("external users")?;
    Ok(())
}

/// What a session of a person outside Rave was seen with (memory only:
/// they have no database of their own to keep it in): its browser's
/// User-Agent and when it was first seen, by the session's public id
/// (`SessionStore::public_id`). Filled by the session check
/// (`auth::middleware`), read by their *Signed-in devices*.
static DEVICES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (String, i64)>>> =
    std::sync::LazyLock::new(Default::default);

/// The most kept; past it the oldest half goes (sessions last 12 hours at most).
const MAX_DEVICES: usize = 10_000;

/// Note the browser of a session (the first one it showed is kept).
pub fn note_device(session_id: &str, user_agent: &str, now: i64) {
    let Ok(mut m) = DEVICES.lock() else { return };
    if m.contains_key(session_id) {
        return;
    }
    if m.len() >= MAX_DEVICES {
        let mut times: Vec<i64> = m.values().map(|(_, t)| *t).collect();
        times.sort_unstable();
        let cut = times[times.len() / 2];
        m.retain(|_, (_, t)| *t > cut);
    }
    let ua: String = user_agent.chars().take(300).collect();
    m.insert(session_id.to_string(), (ua, now));
}

/// The browser and first sighting of a session, when known.
pub fn device_of(session_id: &str) -> Option<(String, i64)> {
    DEVICES.lock().ok()?.get(session_id).cloned()
}

// ---------------------------------------------------------------------------
// Wrong passwords per source
// ---------------------------------------------------------------------------

/// Whether `source` is locked out of the account now.
pub fn locked(conn: &Connection, id: &str, source: &str, now: i64) -> Result<bool, DbError> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM external_user_lockouts WHERE user_id = ?1 AND source = ?2 AND locked_until > ?3)",
        params![id, source, now],
        |r| r.get(0),
    )
    .context("external users")
}

/// Count a wrong password from `source`; at [`MAX_FAILURES`] the source is
/// locked out for [`LOCKOUT_SECS`] and starts counting again after.
pub fn record_failure(conn: &Connection, id: &str, source: &str, now: i64) -> Result<(), DbError> {
    let tx = rave_db::write_tx(conn).context("external users")?;
    // A lock that has run out starts the count over.
    tx.execute(
        "DELETE FROM external_user_lockouts WHERE user_id = ?1 AND source = ?2 AND locked_until IS NOT NULL AND locked_until <= ?3",
        params![id, source, now],
    )
    .context("external users")?;
    let count: i64 = tx
        .query_row(
            "INSERT INTO external_user_lockouts (user_id, source, failed_count, last_failure) VALUES (?1, ?2, 1, ?3)
             ON CONFLICT (user_id, source) DO UPDATE SET failed_count = failed_count + 1, last_failure = excluded.last_failure
             RETURNING failed_count",
            params![id, source, now],
            |r| r.get(0),
        )
        .context("external users")?;
    if count >= MAX_FAILURES {
        tx.execute(
            "UPDATE external_user_lockouts SET locked_until = ?3 WHERE user_id = ?1 AND source = ?2 AND locked_until IS NULL",
            params![id, source, now + LOCKOUT_SECS],
        )
        .context("external users")?;
    }
    // Old counts go (a day without a failure).
    tx.execute("DELETE FROM external_user_lockouts WHERE locked_until IS NULL AND last_failure < ?1", [now - 86_400]).context("external users")?;
    tx.commit().context("external users")
}

/// The source signed in: its count starts over.
pub fn reset_failures(conn: &Connection, id: &str, source: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM external_user_lockouts WHERE user_id = ?1 AND source = ?2", params![id, source]).map(|_| ()).context("external users")
}

// ---------------------------------------------------------------------------
// Who shared, as the person outside Rave knows them
// ---------------------------------------------------------------------------
//
// A person outside Rave never sees an inviter's login (an internal detail,
// often an address nobody outside can write to): they see the name and
// address the inviter's mail to them came from. These work on the
// *inviter's* user database; what was sent from is kept in its `user_meta`
// (no migration), per inviter.

/// `user_meta` key: the name and address (JSON) the inviter's last mail to a
/// person outside Rave went from (`routes::oidc::session_sender`).
pub const SENDER_META_KEY: &str = "files_external_sender";

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct SentFrom {
    name: String,
    address: String,
}

/// Keep the name and address a mail to a person outside Rave went from.
pub fn record_sender(conn: &Connection, name: &str, address: &str) -> Result<(), DbError> {
    let v = serde_json::to_string(&SentFrom { name: name.trim().to_string(), address: address.trim().to_string() }).context("external users")?;
    conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)", params![SENDER_META_KEY, v]).map(|_| ()).context("external users")
}

/// "Name (address)", or the address alone when there is no other name.
pub fn label(name: &str, address: &str) -> String {
    let (name, address) = (name.trim(), address.trim());
    if name.is_empty() || name.eq_ignore_ascii_case(address) {
        address.to_string()
    } else {
        format!("{name} ({address})")
    }
}

/// An identity's name for `address` (never a shared mailbox's), if any.
fn identity_name(conn: &Connection, address: &str) -> Result<Option<String>, DbError> {
    let name: Option<String> = conn
        .query_row(
            "SELECT display_name FROM identities WHERE shared_mailbox_id IS NULL AND lower(email) = lower(?1)
             ORDER BY is_default DESC, id LIMIT 1",
            [address.trim()],
            |r| r.get(0),
        )
        .optional()
        .context("external users")?;
    Ok(name.filter(|n| !n.trim().is_empty()))
}

/// Who the inviter (`login`, `conn` their database) is to a person outside
/// Rave: the name and address their mail to them went from; for shares made
/// before that was kept, the default identity (Compose's From, as that mail
/// would have used); the login only when there is neither.
pub fn sharer_label(conn: &Connection, login: &str) -> Result<String, DbError> {
    let kept: Option<String> = conn.query_row("SELECT value FROM user_meta WHERE key = ?1", [SENDER_META_KEY], |r| r.get(0)).optional().context("external users")?;
    if let Some(s) = kept.and_then(|v| serde_json::from_str::<SentFrom>(&v).ok()).filter(|s| !s.address.is_empty()) {
        let name = if s.name.is_empty() { identity_name(conn, &s.address)?.unwrap_or_default() } else { s.name };
        return Ok(label(&name, &s.address));
    }
    let default = rave_db::identities::get_default_identity(conn)?.filter(|i| i.shared_mailbox_id.is_none() && !i.email.trim().is_empty());
    if let Some(i) = default {
        return Ok(label(&i.display_name, &i.email));
    }
    Ok(label(&identity_name(conn, login)?.unwrap_or_default(), login))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        rave_db::server::register_functions(&c).unwrap();
        rave_db::server::run_migrations_for_tests(&mut c);
        c
    }

    #[test]
    fn hashes_are_never_data_directories() {
        let id = new_id();
        let h = hash_of(&id);
        assert!(is_external_hash(&h));
        assert!(!rave_db::pool::valid_user_hash(&h), "an external hash is no hex data directory");
        assert_eq!(id_of(&h), Some(id.as_str()));
        assert_eq!(id_of("ext-"), None);
        assert!(!is_external_hash(&rave_db::user_data::hash_email("ext-a@example.com")));
    }

    #[test]
    fn addresses_and_passwords() {
        assert!(email_ok("person@example.com"));
        for bad in ["", "person", "@example.com", "person@", "person@example", "a b@example.com", "a@b@example.com", "a@.example.com"] {
            assert!(!email_ok(bad), "{bad}");
        }
        assert!(!password_ok("short"));
        assert!(password_ok("long enough!"));
        assert!(!password_ok(&"x".repeat(MAX_PASSWORD + 1)));
    }

    #[test]
    fn invite_reuses_the_account_and_counts_inviters() {
        let c = db();
        let Invited::Ok { user, new_account, new_inviter } = invite(&c, " Person@Example.com ", "Person", "aa", "alice@example.com", 1).unwrap() else {
            panic!()
        };
        assert!(new_account && new_inviter);
        assert_eq!(user.email, "person@example.com");
        let Invited::Ok { user: again, new_account, new_inviter } = invite(&c, "person@example.com", "Other name", "aa", "alice@example.com", 2).unwrap() else {
            panic!()
        };
        assert_eq!((again.id.clone(), again.name.as_str(), new_account, new_inviter), (user.id.clone(), "Person", false, false));
        let Invited::Ok { new_inviter, .. } = invite(&c, "person@example.com", "P", "bb", "bob@example.com", 3).unwrap() else { panic!() };
        assert!(new_inviter);
        assert_eq!(inviters(&c, &user.id).unwrap().len(), 2);
    }

    #[test]
    fn onboarding_link_is_single_use_and_expires() {
        let c = db();
        let Invited::Ok { user, .. } = invite(&c, "p@example.com", "P", "aa", "a@example.com", 1).unwrap() else { panic!() };
        assert!(set_invite(&c, &user.id, "t1", 100).unwrap());
        assert!(set_invite(&c, &user.id, "t2", 100).unwrap(), "sent again: the first link ends");
        assert!(by_invite(&c, "t1", 50).unwrap().is_none());
        assert!(by_invite(&c, "t2", 100).unwrap().is_none(), "expired");
        assert!(take_invite(&c, "t2", "hash", 100).unwrap().is_none(), "expired");
        let done = take_invite(&c, "t2", "hash", 50).unwrap().unwrap();
        assert_eq!(done.password_hash.as_deref(), Some("hash"));
        assert!(take_invite(&c, "t2", "other", 51).unwrap().is_none(), "used");
        assert!(set_invite(&c, &user.id, "t3", 100).unwrap());
        assert!(set_disabled(&c, &user.id, Some(60)).unwrap());
        assert!(by_invite(&c, "t3", 61).unwrap().is_none(), "disabling ends the link");
        assert!(!set_invite(&c, &user.id, "t4", 100).unwrap(), "no link for a disabled account");
    }

    #[test]
    fn usable_needs_password_a_live_inviter_and_no_mailbox() {
        let c = db();
        let Invited::Ok { user, .. } = invite(&c, "p@example.com", "P", "aa", "a@example.com", 1).unwrap() else { panic!() };
        assert_eq!(usable(&c, &user.id).unwrap(), Err(Refusal::NoPassword));
        set_password(&c, &user.id, "hash", 2).unwrap();
        assert_eq!(usable(&c, &user.id).unwrap(), Err(Refusal::NoActiveInviter), "the inviter has no active Rave account");
        rave_db::server::record_login(&c, "a@example.com", "aa", 2).unwrap();
        assert!(usable(&c, &user.id).unwrap().is_ok());
        c.execute("UPDATE users SET disabled_at = 3 WHERE user_hash = 'aa'", []).unwrap();
        assert_eq!(usable(&c, &user.id).unwrap(), Err(Refusal::NoActiveInviter), "the inviter's account is disabled");
        c.execute("UPDATE users SET disabled_at = NULL WHERE user_hash = 'aa'", []).unwrap();
        set_inviter_disabled(&c, &user.id, "aa", Some(3)).unwrap();
        assert_eq!(usable(&c, &user.id).unwrap(), Err(Refusal::NoInviter));
        set_inviter_disabled(&c, &user.id, "aa", None).unwrap();
        rave_db::server::record_login(&c, "P@example.com", &rave_db::user_data::hash_email("p@example.com"), 4).unwrap();
        assert_eq!(usable(&c, &user.id).unwrap(), Err(Refusal::Mailbox), "a mailbox user with the address wins");
        assert_eq!(usable(&c, "nobody").unwrap(), Err(Refusal::Unknown));
        set_disabled(&c, &user.id, Some(5)).unwrap();
        assert_eq!(usable(&c, &user.id).unwrap(), Err(Refusal::Disabled));
    }

    #[test]
    fn removing_the_last_inviter_deletes_the_account_and_shares() {
        let c = db();
        let Invited::Ok { user, .. } = invite(&c, "p@example.com", "P", "aa", "a@example.com", 1).unwrap() else { panic!() };
        invite(&c, "p@example.com", "P", "bb", "b@example.com", 1).unwrap();
        for (id, owner) in [("s1", "aa"), ("s2", "bb")] {
            c.execute(
                "INSERT INTO file_shares (id, owner_hash, owner_login, file_id, recipient_hash, recipient_login, created_at) VALUES (?1, ?2, 'o', 1, ?3, 'p@example.com', 1)",
                params![id, owner, user.user_hash()],
            )
            .unwrap();
        }
        assert_eq!(remove_inviter(&c, &user.id, "aa").unwrap(), Some(Removed { shares: 1, account_deleted: false }));
        assert_eq!(remove_inviter(&c, &user.id, "aa").unwrap(), None);
        forget_inviter(&c, "bb").unwrap();
        assert!(by_id(&c, &user.id).unwrap().is_none(), "no inviter left");
        let n: i64 = c.query_row("SELECT COUNT(*) FROM file_shares", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn show_document_fields_is_on_by_default_and_kept_apart_from_the_tags() {
        let c = db();
        assert!(fields_shown(&c, "s1").unwrap());
        set_share_tags(&c, "s1", &["t1".into()]).unwrap();
        set_fields_shown(&c, "s1", false).unwrap();
        set_fields_shown(&c, "s1", false).unwrap();
        assert!(!fields_shown(&c, "s1").unwrap());
        assert!(fields_shown(&c, "s2").unwrap(), "per share");
        assert_eq!(share_tags(&c, "s1").unwrap(), vec!["t1".to_string()], "not a tag");
        set_share_tags(&c, "s1", &["t2".into()]).unwrap();
        assert!(!fields_shown(&c, "s1").unwrap(), "changing the tags keeps it");
        set_fields_shown(&c, "s1", true).unwrap();
        assert!(fields_shown(&c, "s1").unwrap());
        assert_eq!(share_tags(&c, "s1").unwrap(), vec!["t2".to_string()]);
    }

    #[test]
    fn previous_sign_in_seen_files_and_share_tags() {
        let c = db();
        let Invited::Ok { user, .. } = invite(&c, "p@example.com", "P", "aa", "a@example.com", 1).unwrap() else { panic!() };
        record_login(&c, &user.id, 10).unwrap();
        record_login(&c, &user.id, 20).unwrap();
        let u = by_id(&c, &user.id).unwrap().unwrap();
        assert_eq!((u.previous_login_at, u.last_login_at), (Some(10), Some(20)));
        set_seen(&c, &user.id, "aa", &[1, 2], true, 5).unwrap();
        set_seen(&c, &user.id, "aa", &[2], false, 6).unwrap();
        assert_eq!(seen_of(&c, &user.id, "aa").unwrap(), [1].into_iter().collect());
        set_share_tags(&c, "s1", &["t1".into(), "t2".into()]).unwrap();
        set_share_tags(&c, "s1", &["t2".into()]).unwrap();
        assert_eq!(share_tags(&c, "s1").unwrap(), vec!["t2".to_string()]);
    }

    #[test]
    fn a_source_is_locked_after_five_wrong_passwords() {
        let c = db();
        for i in 0..MAX_FAILURES - 1 {
            record_failure(&c, "u", "1.2.3.4", 10 + i).unwrap();
        }
        assert!(!locked(&c, "u", "1.2.3.4", 20).unwrap());
        record_failure(&c, "u", "1.2.3.4", 20).unwrap();
        assert!(locked(&c, "u", "1.2.3.4", 21).unwrap());
        assert!(!locked(&c, "u", "5.6.7.8", 21).unwrap(), "per source");
        assert!(!locked(&c, "u", "1.2.3.4", 20 + LOCKOUT_SECS).unwrap(), "runs out");
        record_failure(&c, "u", "1.2.3.4", 20 + LOCKOUT_SECS).unwrap();
        assert!(!locked(&c, "u", "1.2.3.4", 21 + LOCKOUT_SECS).unwrap(), "counting starts over after a lock");
        reset_failures(&c, "u", "1.2.3.4").unwrap();
    }

    #[test]
    fn the_sharer_is_who_the_mail_came_from_never_the_login() {
        use rave_db::identities::{create_identity, CreateIdentity};
        let c = rave_db::pool::open_test_db();
        let login = "alice@mail.internal";
        // Nothing known: the login is all there is.
        assert_eq!(sharer_label(&c, login).unwrap(), login);
        // An identity for the login address gives it a name.
        create_identity(&c, &CreateIdentity { display_name: "Alice".into(), email: login.into(), signature_html: String::new(), is_default: false }).unwrap();
        assert_eq!(sharer_label(&c, login).unwrap(), "Alice (alice@mail.internal)");
        // Shares from before the sender was kept: the default identity.
        create_identity(&c, &CreateIdentity { display_name: "Alice Example".into(), email: "alice@example.com".into(), signature_html: String::new(), is_default: true }).unwrap();
        assert_eq!(sharer_label(&c, login).unwrap(), "Alice Example (alice@example.com)");
        // What the mail went from wins; a sender without a name takes its identity's.
        record_sender(&c, "Alice Sales", "alice@sales.example.com").unwrap();
        assert_eq!(sharer_label(&c, login).unwrap(), "Alice Sales (alice@sales.example.com)");
        record_sender(&c, "", "Alice@Example.com").unwrap();
        assert_eq!(sharer_label(&c, login).unwrap(), "Alice Example (Alice@Example.com)");
        record_sender(&c, "", "nobody@example.org").unwrap();
        assert_eq!(sharer_label(&c, login).unwrap(), "nobody@example.org");
        assert_eq!(label(" alice@example.com ", "alice@example.com"), "alice@example.com");
    }
}
