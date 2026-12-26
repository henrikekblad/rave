//! People to suggest when sharing (`GET /api/sharing/people`).
//!
//! There is deliberately no user directory for non-administrators: sharing
//! takes a login typed in full, and a login that cannot be shared with
//! answers as one that does not exist (rate limited, `lookup_misses`). The
//! suggestions keep that: only people the user already shares something
//! with, in either direction (calendar members and owners, Files recipients
//! and owners). Each of them the user already sees in a share dialog or
//! list, so nothing new is learnt. Co-members of a shared mailbox are left
//! out: only administrators see who is in one. The `users` table is never
//! read here.

use std::collections::BTreeMap;

use rusqlite::{Connection, params};
use serde::Serialize;

use super::Kind;
use crate::db::DbError;

/// Most people in one answer.
pub const MAX_LIMIT: usize = 50;

/// Someone the user shares with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Person {
    pub login: String,
    /// Where the two of them share something.
    pub seen_in: Vec<Kind>,
}

/// The people `me` shares with (in any direction) whose login starts with
/// `q` (any case; empty: everyone), by login, at most `limit`. `me_login`
/// keeps the user out of the answer.
pub fn people(conn: &Connection, me_hash: &str, me_login: &str, q: &str, limit: usize) -> Result<Vec<Person>, DbError> {
    let q = q.trim().to_lowercase();
    let me_login = me_login.trim().to_lowercase();
    let mut st = conn.prepare(
        "SELECT login, kind FROM (
             SELECT member_login AS login, 'calendar' AS kind FROM calendar_shares WHERE owner_hash = ?1
             UNION ALL SELECT owner_login, 'calendar' FROM calendar_shares WHERE member_hash = ?1
             UNION ALL SELECT recipient_login, 'files' FROM file_shares WHERE owner_hash = ?1
             UNION ALL SELECT owner_login, 'files' FROM file_shares WHERE recipient_hash = ?1
         )
         WHERE rave_lower(login) != ?2 AND (?3 = '' OR substr(rave_lower(login), 1, length(?3)) = ?3)",
    )?;
    let rows = st.query_map(params![me_hash, me_login, q], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    // One person per login whatever its case, with every kind they are in.
    let mut by_login: BTreeMap<String, Person> = BTreeMap::new();
    for row in rows {
        let (login, kind) = row?;
        let kind = if kind == "calendar" { Kind::Calendar } else { Kind::Files };
        let p = by_login.entry(login.to_lowercase()).or_insert_with(|| Person { login, seen_in: Vec::new() });
        if !p.seen_in.contains(&kind) {
            p.seen_in.push(kind);
        }
    }
    Ok(by_login.into_values().take(limit.clamp(1, MAX_LIMIT)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.create_scalar_function("rave_lower", 1, rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC, |ctx| {
            Ok(ctx.get::<String>(0)?.to_lowercase())
        })
        .unwrap();
        c.execute_batch(
            "CREATE TABLE calendar_shares (owner_hash TEXT, owner_login TEXT, member_hash TEXT, member_login TEXT);
             CREATE TABLE file_shares (owner_hash TEXT, owner_login TEXT, recipient_hash TEXT, recipient_login TEXT);
             CREATE TABLE shared_mailboxes (id INTEGER PRIMARY KEY, disabled_at INTEGER);
             CREATE TABLE shared_members (mailbox_id INTEGER, login TEXT, state TEXT);
             CREATE TABLE users (login TEXT);
             INSERT INTO users VALUES ('carol@example.com'), ('dave@example.com');
             INSERT INTO calendar_shares VALUES ('ha', 'alice@example.com', 'hb', 'Bob@example.com');
             INSERT INTO calendar_shares VALUES ('hc', 'carol@example.com', 'hd', 'dave@example.com');
             INSERT INTO file_shares VALUES ('he', 'erin@example.com', 'ha', 'alice@example.com');
             INSERT INTO file_shares VALUES ('ha', 'alice@example.com', 'hb', 'bob@example.com');
             INSERT INTO shared_mailboxes VALUES (1, NULL), (2, 5);
             INSERT INTO shared_members VALUES (1, 'alice@example.com', 'active'), (1, 'frank@example.com', 'active'),
                 (1, 'gina@example.com', 'revoking'), (2, 'alice@example.com', 'active'), (2, 'hank@example.com', 'active');",
        )
        .unwrap();
        c
    }

    fn logins(p: &[Person]) -> Vec<&str> {
        p.iter().map(|p| p.login.as_str()).collect()
    }

    #[test]
    fn only_people_the_user_already_shares_with() {
        let c = db();
        let p = people(&c, "ha", "Alice@Example.com", "", 20).unwrap();
        // Bob (calendar member and Files recipient, once), Erin (shared a file with her).
        // Never Carol or Dave (other users' shares, or only in users), the co-members of
        // her shared mailboxes (only administrators see those), or herself.
        assert_eq!(logins(&p), ["Bob@example.com", "erin@example.com"]);
        assert_eq!(p[0].seen_in, [Kind::Calendar, Kind::Files]);
    }

    #[test]
    fn matches_the_start_of_the_login_in_any_case() {
        let c = db();
        assert_eq!(logins(&people(&c, "ha", "alice@example.com", "BO", 20).unwrap()), ["Bob@example.com"]);
        assert!(people(&c, "ha", "alice@example.com", "example", 20).unwrap().is_empty());
        assert!(people(&c, "ha", "alice@example.com", "carol", 20).unwrap().is_empty());
        // A user with no shares has nobody to suggest.
        assert!(people(&c, "hz", "zed@example.com", "", 20).unwrap().is_empty());
        assert_eq!(people(&c, "ha", "alice@example.com", "", 1).unwrap().len(), 1);
    }

    #[test]
    fn a_member_sees_the_owner_and_an_owner_the_member() {
        let c = db();
        assert_eq!(logins(&people(&c, "hb", "bob@example.com", "", 20).unwrap()), ["alice@example.com"]);
        assert_eq!(logins(&people(&c, "hd", "dave@example.com", "", 20).unwrap()), ["carol@example.com"]);
    }
}
