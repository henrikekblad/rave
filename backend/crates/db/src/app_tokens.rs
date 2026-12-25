//! App tokens in the server database (`app_tokens`, V010): narrow bearer
//! tokens for a user's own programs (see `crate::auth::app_tokens`). Only the
//! SHA-256 of a token's secret is kept.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

/// A token as its owner sees it in Settings (never the secret or its hash).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppToken {
    pub id: String,
    pub name: String,
    pub scope: String,
    /// `agent`, `connection`, `caldav`, `webdav` or `badge`
    /// (`crate::token_scopes::kind`).
    pub kind: &'static str,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    /// The token's own end date (Unix seconds); `None`: never.
    pub expires_at: Option<i64>,
    /// It no longer works: its end date has passed, or it went unused too
    /// long (an agent token for 90 days, an app password for
    /// `FILES_WEBDAV_IDLE_DAYS`; `crate::token_scopes::idle_expired`).
    pub expired: bool,
    /// A connection an app made with OAuth (`crate::mcp::oauth`) rather than
    /// a token made by hand: it has no token to copy, and revoking it
    /// disconnects the app.
    pub oauth: bool,
}

/// What a bearer request needs to check a token.
#[derive(Debug, Clone)]
pub struct StoredToken {
    pub id: String,
    pub name: String,
    pub user_hash: String,
    pub login: String,
    pub scope: String,
    pub secret_sha256: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    /// Set for an OAuth connection (`crate::oauth`): the client it is for.
    pub oauth_client_id: Option<String>,
    /// The token's own end date; `None`: never.
    pub expires_at: Option<i64>,
}

pub struct NewToken<'a> {
    pub id: &'a str,
    pub user_hash: &'a str,
    pub login: &'a str,
    pub name: &'a str,
    pub scope: &'a str,
    pub secret_sha256: &'a str,
    pub created_at: i64,
    /// Its end date; `None`: never.
    pub expires_at: Option<i64>,
}

fn sql(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Store a new token unless the user has `max` already (one statement, so
/// two requests at once cannot both pass the count). False when at the limit.
pub fn create(conn: &Connection, t: &NewToken, max: u32) -> Result<bool, String> {
    let n = conn
        .execute(
            "INSERT INTO app_tokens (id, user_hash, login, name, scope, secret_sha256, created_at, expires_at)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?9
             WHERE (SELECT COUNT(*) FROM app_tokens WHERE user_hash = ?2) < ?8",
            params![t.id, t.user_hash, t.login, t.name, t.scope, t.secret_sha256, t.created_at, max, t.expires_at],
        )
        .map_err(sql)?;
    Ok(n == 1)
}

/// The user's tokens, newest first.
pub fn list(conn: &Connection, user_hash: &str) -> Result<Vec<AppToken>, String> {
    let now = chrono::Utc::now().timestamp();
    let mut stmt = conn
        .prepare(
            "SELECT id, name, scope, created_at, last_used_at, oauth_client_id IS NOT NULL, expires_at FROM app_tokens
             WHERE user_hash = ?1 ORDER BY created_at DESC, id",
        )
        .map_err(sql)?;
    let rows = stmt
        .query_map([user_hash], |r| {
            let (scope, created_at, last_used_at): (String, i64, Option<i64>) = (r.get(2)?, r.get(3)?, r.get(4)?);
            let (oauth, expires_at): (bool, Option<i64>) = (r.get(5)?, r.get(6)?);
            let expired = crate::token_scopes::past_expiry(expires_at, now)
                || crate::token_scopes::idle_expired(&scope, created_at, last_used_at, now);
            let kind = crate::token_scopes::kind(&scope, oauth);
            Ok(AppToken { id: r.get(0)?, name: r.get(1)?, scope, kind, created_at, last_used_at, expires_at, expired, oauth })
        })
        .map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

pub fn find(conn: &Connection, id: &str) -> Result<Option<StoredToken>, String> {
    conn.query_row(
        "SELECT id, name, user_hash, login, scope, secret_sha256, created_at, last_used_at, oauth_client_id, expires_at FROM app_tokens WHERE id = ?1",
        [id],
        |r| {
            Ok(StoredToken {
                id: r.get(0)?,
                name: r.get(1)?,
                user_hash: r.get(2)?,
                login: r.get(3)?,
                scope: r.get(4)?,
                secret_sha256: r.get(5)?,
                created_at: r.get(6)?,
                last_used_at: r.get(7)?,
                oauth_client_id: r.get(8)?,
                expires_at: r.get(9)?,
            })
        },
    )
    .optional()
    .map_err(sql)
}

/// Whether the token still exists and its end date has not come (an open
/// badge stream checks now and then).
pub fn usable(conn: &Connection, id: &str, now: i64) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM app_tokens WHERE id = ?1 AND (expires_at IS NULL OR expires_at > ?2))",
        params![id, now],
        |r| r.get(0),
    )
    .map_err(sql)
}

/// Revoke one of the user's tokens. False if they have none with this id.
pub fn revoke(conn: &Connection, user_hash: &str, id: &str) -> Result<bool, String> {
    conn.execute("DELETE FROM app_tokens WHERE id = ?1 AND user_hash = ?2", params![id, user_hash])
        .map(|n| n == 1)
        .map_err(sql)
}

/// A change to one of the user's tokens (`PATCH /api/tokens/{id}`): each
/// field `Some` is set, and only while the token still has the scope and
/// end date the caller checked (`old_*`), so two edits at once cannot both
/// pass the caller's checks.
pub struct Change<'a> {
    pub old_scope: &'a str,
    pub old_expires_at: Option<i64>,
    pub scope: Option<&'a str>,
    pub name: Option<&'a str>,
    pub expires_at: Option<Option<i64>>,
}

/// Apply [`Change`]. A new end date clears the note that the user was
/// warned of the old one. False if no such token of theirs, or it changed
/// meanwhile.
pub fn update(conn: &Connection, user_hash: &str, id: &str, c: &Change) -> Result<bool, String> {
    let expires = c.expires_at.unwrap_or(c.old_expires_at);
    conn.execute(
        "UPDATE app_tokens SET scope = COALESCE(?5, scope), name = COALESCE(?6, name), expires_at = ?7,
                expiry_warned_at = CASE WHEN expires_at IS ?7 THEN expiry_warned_at ELSE NULL END
         WHERE id = ?1 AND user_hash = ?2 AND scope = ?3 AND expires_at IS ?4",
        params![id, user_hash, c.old_scope, c.old_expires_at, c.scope, c.name, expires],
    )
    .map(|n| n == 1)
    .map_err(sql)
}

/// A token whose end date is near ([`take_expiring`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Expiring {
    pub id: String,
    pub user_hash: String,
    pub name: String,
    pub scope: String,
    pub oauth: bool,
    pub expires_at: i64,
}

/// Tokens whose end date comes within `within` seconds of `now` and whose
/// owner was not told yet, noted as told (each is returned once). A token
/// made with an end date that close is left out: its owner just chose it.
pub fn take_expiring(conn: &Connection, now: i64, within: i64) -> Result<Vec<Expiring>, String> {
    let tx = super::write_tx(conn).map_err(sql)?;
    let found: Vec<Expiring> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, user_hash, name, scope, oauth_client_id IS NOT NULL, expires_at FROM app_tokens
                 WHERE expires_at IS NOT NULL AND expires_at > ?1 AND expires_at <= ?1 + ?2
                   AND expiry_warned_at IS NULL AND expires_at - created_at > ?2",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map(params![now, within], |r| {
                Ok(Expiring { id: r.get(0)?, user_hash: r.get(1)?, name: r.get(2)?, scope: r.get(3)?, oauth: r.get(4)?, expires_at: r.get(5)? })
            })
            .map_err(sql)?;
        rows.collect::<Result<_, _>>().map_err(sql)?
    };
    for t in &found {
        tx.execute("UPDATE app_tokens SET expiry_warned_at = ?2 WHERE id = ?1", params![t.id, now]).map_err(sql)?;
    }
    tx.commit().map_err(sql)?;
    Ok(found)
}

/// Delete the tokens whose end date was before `before` (listed as expired
/// until then). Returns their ids.
pub fn delete_expired(conn: &Connection, before: i64) -> Result<Vec<String>, String> {
    let ids: Vec<String> = {
        let mut stmt = conn.prepare("SELECT id FROM app_tokens WHERE expires_at IS NOT NULL AND expires_at < ?1").map_err(sql)?;
        let rows = stmt.query_map([before], |r| r.get(0)).map_err(sql)?;
        rows.collect::<Result<_, _>>().map_err(sql)?
    };
    for id in &ids {
        conn.execute("DELETE FROM app_tokens WHERE id = ?1", [id]).map_err(sql)?;
    }
    Ok(ids)
}

/// Revoke every token reading this data directory (the user was shut down
/// or deleted), and the OAuth codes not yet exchanged for a connection.
/// Returns how many tokens.
pub fn revoke_user(conn: &Connection, user_hash: &str) -> Result<usize, String> {
    conn.execute("DELETE FROM oauth_codes WHERE user_hash = ?1", [user_hash]).map_err(sql)?;
    conn.execute("DELETE FROM app_tokens WHERE user_hash = ?1", [user_hash]).map_err(sql)
}

/// Revoke the user's MCP tokens (they read mail) and WebDAV app passwords
/// (they read and change files), keeping badge tokens: after the user
/// changes their password in Rave. Their OAuth codes go too,
/// so a code the user allowed before the change makes no connection after it.
pub fn revoke_user_mcp(conn: &Connection, user_hash: &str) -> Result<Vec<String>, String> {
    conn.execute("DELETE FROM oauth_codes WHERE user_hash = ?1", [user_hash]).map_err(sql)?;
    let ids: Vec<(String, String)> = {
        let mut stmt = conn.prepare("SELECT id, scope FROM app_tokens WHERE user_hash = ?1").map_err(sql)?;
        let rows = stmt.query_map([user_hash], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
        rows.collect::<Result<_, _>>().map_err(sql)?
    };
    let mut revoked = Vec::new();
    for (id, scope) in ids {
        if crate::token_scopes::revoked_by_password_change(&scope) {
            conn.execute("DELETE FROM app_tokens WHERE id = ?1", [&id]).map_err(sql)?;
            revoked.push(id);
        }
    }
    Ok(revoked)
}

/// Note a use, coarsely: only when the last noted one is `every` seconds old,
/// so an open stream does not write on every tick.
pub fn touch(conn: &Connection, id: &str, now: i64, every: i64) -> Result<(), String> {
    conn.execute(
        "UPDATE app_tokens SET last_used_at = ?2 WHERE id = ?1 AND (last_used_at IS NULL OR last_used_at <= ?2 - ?3)",
        params![id, now, every],
    )
    .map(|_| ())
    .map_err(sql)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{ServerDb, with_server_db};

    fn new<'a>(id: &'a str, user_hash: &'a str, at: i64) -> NewToken<'a> {
        NewToken {
            id,
            user_hash,
            login: "anna@example.com",
            name: "Laptop",
            scope: "unread:read",
            secret_sha256: "00ff",
            created_at: at,
            expires_at: None,
        }
    }

    #[tokio::test]
    async fn create_list_limit_revoke_touch() {
        let db = ServerDb::open_in_memory();
        with_server_db(&db, |c| {
            assert!(create(c, &new("t1", "aa11", 10), 2)?);
            assert!(create(c, &new("t2", "aa11", 20), 2)?);
            assert!(!create(c, &new("t3", "aa11", 30), 2)?, "at the limit");
            assert!(create(c, &new("t4", "bb22", 30), 2)?, "the limit is per user");

            let mine = list(c, "aa11")?;
            assert_eq!(mine.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t2", "t1"]);
            assert_eq!(find(c, "t1")?.unwrap().secret_sha256, "00ff");

            touch(c, "t1", 1000, 300)?;
            touch(c, "t1", 1100, 300)?;
            assert_eq!(list(c, "aa11")?[1].last_used_at, Some(1000), "not again within 300 s");
            touch(c, "t1", 1300, 300)?;
            assert_eq!(list(c, "aa11")?[1].last_used_at, Some(1300));

            fn scope<'a>(old_scope: &'a str, scope: &'a str) -> Change<'a> {
                Change { old_scope, old_expires_at: None, scope: Some(scope), name: None, expires_at: None }
            }
            assert!(!update(c, "bb22", "t2", &scope("unread:read", "mail.read"))?, "only the owner changes scopes");
            assert!(!update(c, "aa11", "t2", &scope("mail.read", "calendar.read"))?, "only from the scopes it has");
            assert!(update(c, "aa11", "t2", &scope("unread:read", "mail.read"))?);
            assert_eq!(find(c, "t2")?.unwrap().scope, "mail.read");

            assert!(!revoke(c, "bb22", "t1")?, "only the owner revokes");
            assert!(revoke(c, "aa11", "t1")?);
            assert!(!usable(c, "t1", 0)?);
            assert_eq!(revoke_user(c, "aa11")?, 1);
            assert!(list(c, "aa11")?.is_empty());
            assert!(usable(c, "t4", 0)?);
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_password_change_revokes_mcp_tokens_only() {
        let db = ServerDb::open_in_memory();
        with_server_db(&db, |c| {
            assert!(create(c, &new("badge", "aa11", 10), 10)?);
            assert!(create(c, &NewToken { scope: "mail.read calendar.read", ..new("agent", "aa11", 20) }, 10)?);
            assert!(create(c, &NewToken { scope: "mail.read", ..new("other", "bb22", 20) }, 10)?);
            assert!(create(c, &NewToken { scope: "files:webdav", ..new("laptop", "aa11", 30) }, 10)?);
            let code = |user: &str| crate::oauth::Code {
                client_id: "c1".into(),
                user_hash: user.into(),
                login: "anna@example.com".into(),
                scope: "mail.read".into(),
                redirect_uri: None,
                code_challenge: "x".repeat(43),
                resource: "https://mail.example.com/api/mcp".into(),
                expires_at: 100,
                grant_expires_at: None,
            };
            crate::oauth::create_code(c, "code-a", &code("aa11"), 10)?;
            crate::oauth::create_code(c, "code-b", &code("bb22"), 10)?;
            assert_eq!(revoke_user_mcp(c, "aa11")?, ["agent", "laptop"]);
            let codes: Vec<String> = {
                let mut st = c.prepare("SELECT user_hash FROM oauth_codes").map_err(sql)?;
                st.query_map([], |r| r.get(0)).map_err(sql)?.collect::<Result<_, _>>().map_err(sql)?
            };
            assert_eq!(codes, ["bb22"], "the user's codes not yet exchanged go too");
            assert!(usable(c, "badge", 0)? && usable(c, "other", 0)?);
            assert!(!usable(c, "agent", 0)?);
            assert_eq!(find(c, "badge")?.unwrap().name, "Laptop");
            revoke_user(c, "bb22")?;
            let left: i64 = c.query_row("SELECT COUNT(*) FROM oauth_codes", [], |r| r.get(0)).map_err(sql)?;
            assert_eq!(left, 0, "and with every token of a user shut down");
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn end_dates_list_change_warn_and_sweep() {
        let db = ServerDb::open_in_memory();
        let now = chrono::Utc::now().timestamp();
        let day = 86_400;
        with_server_db(&db, move |c| {
            assert!(create(c, &NewToken { expires_at: Some(now - 10), ..new("past", "aa11", now - 40 * day) }, 10)?);
            assert!(create(c, &NewToken { expires_at: Some(now + 2 * day), scope: "files:webdav", ..new("soon", "aa11", now - 20 * day) }, 10)?);
            assert!(create(c, &NewToken { expires_at: Some(now + day), ..new("chosen", "aa11", now - 60) }, 10)?);
            assert!(create(c, &NewToken { expires_at: Some(now + 30 * day), scope: "mail.read", ..new("later", "aa11", now) }, 10)?);
            assert!(create(c, &new("never", "aa11", now), 10)?);

            let tokens = list(c, "aa11")?;
            let get = |id: &str| tokens.iter().find(|t| t.id == id).unwrap().clone();
            assert!(get("past").expired, "past its end date, though a badge token");
            assert!(!get("soon").expired);
            assert_eq!(get("soon").kind, "webdav");
            assert_eq!(get("later").kind, "agent");
            assert_eq!(get("later").expires_at, Some(now + 30 * day));
            assert_eq!(get("never").expires_at, None);
            assert!(!usable(c, "past", now)? && usable(c, "soon", now)? && usable(c, "never", now)?);
            assert_eq!(find(c, "later")?.unwrap().expires_at, Some(now + 30 * day));

            // Warned once, three days ahead; not when just made that close.
            let warned = take_expiring(c, now, 3 * day)?;
            assert_eq!(warned.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["soon"]);
            assert!(take_expiring(c, now, 3 * day)?.is_empty(), "only once");

            // A change, only from what the caller saw; a new date warns again.
            let change = |old: Option<i64>, new: Option<Option<i64>>| Change {
                old_scope: "files:webdav",
                old_expires_at: old,
                scope: None,
                name: Some("Renamed"),
                expires_at: new,
            };
            assert!(!update(c, "aa11", "soon", &change(Some(now), Some(None)))?, "the end date changed meanwhile");
            assert!(!update(c, "bb22", "soon", &change(Some(now + 2 * day), Some(None)))?, "only the owner");
            assert!(update(c, "aa11", "soon", &change(Some(now + 2 * day), Some(Some(now + 2 * day + 60))))?);
            assert_eq!(find(c, "soon")?.unwrap().name, "Renamed");
            assert_eq!(take_expiring(c, now, 3 * day)?.len(), 1, "warned again for the new date");
            assert!(update(c, "aa11", "soon", &change(Some(now + 2 * day + 60), None))?, "the name alone");
            assert_eq!(find(c, "soon")?.unwrap().expires_at, Some(now + 2 * day + 60), "the date kept");

            // Gone 30 days after the end date, not before.
            assert!(delete_expired(c, now - 30 * day)?.is_empty());
            assert_eq!(delete_expired(c, now)?, ["past"]);
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn agent_tokens_unused_for_ninety_days_list_as_expired() {
        let db = ServerDb::open_in_memory();
        let now = chrono::Utc::now().timestamp();
        let old = now - crate::token_scopes::MCP_IDLE_EXPIRY_SECS - 60;
        with_server_db(&db, move |c| {
            assert!(create(c, &NewToken { scope: "mail.read", ..new("stale", "aa11", old) }, 10)?);
            assert!(create(c, &NewToken { scope: "mail.read", ..new("used", "aa11", old) }, 10)?);
            assert!(create(c, &new("badge", "aa11", old), 10)?);
            touch(c, "used", now - 3600, 300)?;
            let tokens = list(c, "aa11")?;
            let expired = |id: &str| tokens.iter().find(|t| t.id == id).unwrap().expired;
            assert!(expired("stale"));
            assert!(!expired("used"), "used recently");
            assert!(!expired("badge"), "badge tokens do not expire");
            Ok(())
        })
        .await
        .unwrap();
    }
}
