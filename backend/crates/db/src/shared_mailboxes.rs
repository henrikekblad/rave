//! Shared mailboxes in the server database (V019, see `crate::shared_mailbox`):
//! the mailboxes, and who may read or send as each.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

/// At most this many members per mailbox: bounds the rights written per
/// folder and the copies of its index (one per member).
pub const MAX_MEMBERS: usize = 20;

#[derive(Debug)]
pub enum SharedDbError {
    Sql(rusqlite::Error),
    /// The server database could not be reached.
    Unavailable(String),
    /// A mailbox with this login exists.
    Exists,
    /// The mailbox already has [`MAX_MEMBERS`] members.
    MemberLimit,
}

impl std::fmt::Display for SharedDbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SharedDbError::Sql(e) => write!(f, "shared mailboxes: {e}"),
            SharedDbError::Unavailable(e) => write!(f, "shared mailboxes: {e}"),
            SharedDbError::Exists => write!(f, "a shared mailbox with this address exists"),
            SharedDbError::MemberLimit => write!(f, "a shared mailbox has at most {MAX_MEMBERS} members"),
        }
    }
}

impl From<rusqlite::Error> for SharedDbError {
    fn from(e: rusqlite::Error) -> Self {
        SharedDbError::Sql(e)
    }
}

impl From<super::server::ServerDbUnavailable> for SharedDbError {
    fn from(e: super::server::ServerDbUnavailable) -> Self {
        SharedDbError::Unavailable(e.0)
    }
}

type Result<T> = std::result::Result<T, SharedDbError>;

/// What a member may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Read, and mark read or unread (the read state is the mailbox's).
    Read,
    /// Also flag, tag, move, delete, file, and send as the mailbox.
    Send,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Read => "read",
            Role::Send => "send",
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "read" => Some(Role::Read),
            "send" => Some(Role::Send),
            _ => None,
        }
    }

    pub fn may_send(self) -> bool {
        self == Role::Send
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SharedMailbox {
    pub id: i64,
    pub login: String,
    pub user_hash: String,
    pub name: String,
    pub password_enc: Vec<u8>,
    pub created_at: i64,
    pub created_by: String,
    pub disabled_at: Option<i64>,
    /// Members' AI agents may reach it (V026; an administrator's choice).
    pub agents_allowed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Member {
    pub mailbox_id: i64,
    pub login: String,
    pub role: Role,
    /// Being removed: rights still to be taken away in Dovecot.
    pub revoking: bool,
    pub added_at: i64,
    pub added_by: String,
}

const MAILBOX_COLS: &str = "id, login, user_hash, name, password_enc, created_at, created_by, disabled_at, agents_allowed";

fn mailbox(r: &rusqlite::Row<'_>) -> rusqlite::Result<SharedMailbox> {
    Ok(SharedMailbox {
        id: r.get(0)?,
        login: r.get(1)?,
        user_hash: r.get(2)?,
        name: r.get(3)?,
        password_enc: r.get(4)?,
        created_at: r.get(5)?,
        created_by: r.get(6)?,
        disabled_at: r.get(7)?,
        agents_allowed: r.get(8)?,
    })
}

const MEMBER_COLS: &str = "mailbox_id, login, role, state, added_at, added_by";

fn member(r: &rusqlite::Row<'_>) -> rusqlite::Result<Member> {
    let role: String = r.get(2)?;
    let state: String = r.get(3)?;
    Ok(Member {
        mailbox_id: r.get(0)?,
        login: r.get(1)?,
        // An unknown role (a later version's) is the least: read.
        role: Role::parse(&role).unwrap_or(Role::Read),
        revoking: state != "active",
        added_at: r.get(4)?,
        added_by: r.get(5)?,
    })
}

/// A new mailbox; its id.
pub fn create(
    c: &Connection,
    login: &str,
    user_hash: &str,
    name: &str,
    password_enc: &[u8],
    now: i64,
    by: &str,
) -> Result<i64> {
    let done = c.execute(
        "INSERT INTO shared_mailboxes (login, user_hash, name, password_enc, created_at, created_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(login) DO NOTHING",
        params![login, user_hash, name, password_enc, now, by],
    )?;
    if done == 0 {
        return Err(SharedDbError::Exists);
    }
    Ok(c.last_insert_rowid())
}

/// Every mailbox, deleted ones too, by name.
pub fn list(c: &Connection) -> Result<Vec<SharedMailbox>> {
    let mut stmt = c.prepare(&format!("SELECT {MAILBOX_COLS} FROM shared_mailboxes ORDER BY name COLLATE NOCASE, id"))?;
    let rows = stmt.query_map([], mailbox)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(c: &Connection, id: i64) -> Result<Option<SharedMailbox>> {
    Ok(c.query_row(&format!("SELECT {MAILBOX_COLS} FROM shared_mailboxes WHERE id = ?1"), [id], mailbox).optional()?)
}

pub fn rename(c: &Connection, id: i64, name: &str) -> Result<bool> {
    Ok(c.execute("UPDATE shared_mailboxes SET name = ?2 WHERE id = ?1", params![id, name])? > 0)
}

/// Deleted: no member is served or may send from now on.
pub fn disable(c: &Connection, id: i64, now: i64) -> Result<()> {
    c.execute("UPDATE shared_mailboxes SET disabled_at = ?2 WHERE id = ?1 AND disabled_at IS NULL", params![id, now])?;
    Ok(())
}

/// Gone for good (after the owner's purge): the mailbox and its members.
pub fn delete_by_login(c: &Connection, login: &str) -> Result<bool> {
    let tx = c.unchecked_transaction()?;
    tx.execute("DELETE FROM shared_members WHERE mailbox_id IN (SELECT id FROM shared_mailboxes WHERE login = lower(?1))", [login])?;
    // Its assignments and answers (V027).
    tx.execute("DELETE FROM shared_assignments WHERE mailbox_id IN (SELECT id FROM shared_mailboxes WHERE login = lower(?1))", [login])?;
    tx.execute("DELETE FROM shared_answers WHERE mailbox_id IN (SELECT id FROM shared_mailboxes WHERE login = lower(?1))", [login])?;
    let n = tx.execute("DELETE FROM shared_mailboxes WHERE login = lower(?1)", [login])?;
    tx.commit()?;
    Ok(n > 0)
}

/// The mailbox's members, revoking ones included.
pub fn members(c: &Connection, mailbox_id: i64) -> Result<Vec<Member>> {
    let mut stmt =
        c.prepare(&format!("SELECT {MEMBER_COLS} FROM shared_members WHERE mailbox_id = ?1 ORDER BY login"))?;
    let rows = stmt.query_map([mailbox_id], member)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Every member row of every mailbox.
pub fn all_members(c: &Connection) -> Result<Vec<Member>> {
    let mut stmt = c.prepare(&format!("SELECT {MEMBER_COLS} FROM shared_members ORDER BY mailbox_id, login"))?;
    let rows = stmt.query_map([], member)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The mailboxes `login` is an active member of (not deleted ones), with the role.
pub fn memberships(c: &Connection, login: &str) -> Result<Vec<(SharedMailbox, Role)>> {
    let cols = MAILBOX_COLS.split(", ").map(|col| format!("b.{col}")).collect::<Vec<_>>().join(", ");
    let mut stmt = c.prepare(&format!(
        "SELECT {cols}, m.role FROM shared_members m JOIN shared_mailboxes b ON b.id = m.mailbox_id
         WHERE m.login = lower(?1) AND m.state = 'active' AND b.disabled_at IS NULL ORDER BY b.name COLLATE NOCASE, b.id"
    ))?;
    let rows = stmt
        .query_map([login], |r| {
            let role: String = r.get(9)?;
            Ok((mailbox(r)?, Role::parse(&role).unwrap_or(Role::Read)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The role `login` has in the mailbox right now: an active member of a
/// mailbox that is not deleted. What sending is authorised against.
pub fn role_now(c: &Connection, mailbox_id: i64, login: &str) -> Result<Option<Role>> {
    let role: Option<String> = c
        .query_row(
            "SELECT m.role FROM shared_members m JOIN shared_mailboxes b ON b.id = m.mailbox_id
             WHERE m.mailbox_id = ?1 AND m.login = lower(?2) AND m.state = 'active' AND b.disabled_at IS NULL",
            params![mailbox_id, login],
            |r| r.get(0),
        )
        .optional()?;
    Ok(role.as_deref().and_then(Role::parse))
}

/// Add a member or change their role (active again if they were being removed).
/// Refused past [`MAX_MEMBERS`].
pub fn set_member(c: &Connection, mailbox_id: i64, login: &str, role: Role, now: i64, by: &str) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    let others: i64 = tx.query_row(
        "SELECT COUNT(*) FROM shared_members WHERE mailbox_id = ?1 AND login <> lower(?2)",
        params![mailbox_id, login],
        |r| r.get(0),
    )?;
    if others as usize >= MAX_MEMBERS {
        return Err(SharedDbError::MemberLimit);
    }
    tx.execute(
        "INSERT INTO shared_members (mailbox_id, login, role, state, added_at, added_by)
         VALUES (?1, lower(?2), ?3, 'active', ?4, ?5)
         ON CONFLICT(mailbox_id, login) DO UPDATE SET role = ?3, state = 'active'",
        params![mailbox_id, login, role.as_str(), now, by],
    )?;
    tx.commit()?;
    Ok(())
}

/// The first step of a removal: from now on no member (nothing is served or
/// sent for them); the row stays until the rights are gone in Dovecot.
/// Their agent tokens no longer reach the mailbox either (added again, they
/// tick it again). Whether they were a member.
pub fn mark_revoking(c: &Connection, mailbox_id: i64, login: &str) -> Result<bool> {
    let tx = c.unchecked_transaction()?;
    let n = tx.execute(
        "UPDATE shared_members SET state = 'revoking' WHERE mailbox_id = ?1 AND login = lower(?2)",
        params![mailbox_id, login],
    )?;
    tx.execute(
        "DELETE FROM app_token_shared_mailboxes WHERE mailbox_id = ?1
         AND token_id IN (SELECT id FROM app_tokens WHERE lower(login) = lower(?2))",
        params![mailbox_id, login],
    )?;
    tx.commit()?;
    Ok(n > 0)
}

// --- AI agents (V026, `crate::shared_mailbox::agents`) -----------------------------------

/// An administrator lets the members' agents reach the mailbox, or not.
pub fn set_agents_allowed(c: &Connection, id: i64, allowed: bool) -> Result<bool> {
    Ok(c.execute("UPDATE shared_mailboxes SET agents_allowed = ?2 WHERE id = ?1", params![id, allowed])? > 0)
}

/// A mailbox an agent token reaches: what its member may do there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    pub mailbox_id: i64,
    /// The owner's login (its folders are `shared/<owner>/…`).
    pub owner: String,
    pub name: String,
    /// The member's role: the agent never does more.
    pub role: Role,
}

/// The shared mailboxes token `token_id` of `login` reaches now: ticked on
/// the token, the mailbox not deleted and allowing agents, and `login` an
/// active member of it (with that role).
pub fn agent_reach(c: &Connection, token_id: &str, login: &str) -> Result<Vec<Reached>> {
    let mut stmt = c.prepare(
        "SELECT b.id, b.login, b.name, m.role FROM app_token_shared_mailboxes t
         JOIN app_tokens a ON a.id = t.token_id AND lower(a.login) = lower(?2)
         JOIN shared_mailboxes b ON b.id = t.mailbox_id
         JOIN shared_members m ON m.mailbox_id = b.id AND m.login = lower(?2) AND m.state = 'active'
         WHERE t.token_id = ?1 AND b.agents_allowed = 1 AND b.disabled_at IS NULL
         ORDER BY b.name COLLATE NOCASE, b.id",
    )?;
    let rows = stmt
        .query_map(params![token_id, login], |r| {
            let role: String = r.get(3)?;
            Ok(Reached { mailbox_id: r.get(0)?, owner: r.get(1)?, name: r.get(2)?, role: Role::parse(&role).unwrap_or(Role::Read) })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The mailboxes ticked on a token (whether or not they are reached now).
pub fn token_mailboxes(c: &Connection, token_id: &str) -> Result<Vec<i64>> {
    let mut stmt = c.prepare("SELECT mailbox_id FROM app_token_shared_mailboxes WHERE token_id = ?1 ORDER BY mailbox_id")?;
    let rows = stmt.query_map([token_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The ticked mailboxes of every token of a user: (token id, mailbox id).
pub fn tokens_mailboxes(c: &Connection, user_hash: &str) -> Result<Vec<(String, i64)>> {
    let mut stmt = c.prepare(
        "SELECT t.token_id, t.mailbox_id FROM app_token_shared_mailboxes t JOIN app_tokens a ON a.id = t.token_id
         WHERE a.user_hash = ?1 ORDER BY t.token_id, t.mailbox_id",
    )?;
    let rows = stmt.query_map([user_hash], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Replace the mailboxes ticked on a token (the caller checked each).
///
/// A savepoint, not a transaction: callers may already be in one (the token
/// update writes the ticks in the same transaction as the token).
pub fn set_token_mailboxes(c: &Connection, token_id: &str, ids: &[i64]) -> Result<()> {
    c.execute_batch("SAVEPOINT token_mailboxes")?;
    let set = || -> Result<()> {
        c.execute("DELETE FROM app_token_shared_mailboxes WHERE token_id = ?1", [token_id])?;
        for id in ids {
            c.execute(
                "INSERT OR IGNORE INTO app_token_shared_mailboxes (token_id, mailbox_id) VALUES (?1, ?2)",
                params![token_id, id],
            )?;
        }
        Ok(())
    };
    match set() {
        Ok(()) => c.execute_batch("RELEASE token_mailboxes").map_err(Into::into),
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK TO token_mailboxes; RELEASE token_mailboxes");
            Err(e)
        }
    }
}

/// The last step of a removal: the row goes, unless they were added again meanwhile.
pub fn forget_revoked(c: &Connection, mailbox_id: i64, login: &str) -> Result<()> {
    c.execute(
        "DELETE FROM shared_members WHERE mailbox_id = ?1 AND login = lower(?2) AND state = 'revoking'",
        params![mailbox_id, login],
    )?;
    Ok(())
}

/// Whether `login` is a shared mailbox's owner (who cannot sign in).
pub fn is_owner(c: &Connection, login: &str) -> Result<bool> {
    Ok(c.query_row("SELECT 1 FROM shared_mailboxes WHERE login = lower(?1)", [login], |_| Ok(()))
        .optional()?
        .is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        crate::server::run_migrations_for_tests(&mut c);
        c
    }

    #[test]
    fn mailboxes_and_members() {
        let c = db();
        let id = create(&c, "team@example.com", "h1", "Team", b"sealed", 100, "admin@example.com").unwrap();
        assert!(matches!(create(&c, "team@example.com", "h1", "Again", b"x", 101, "a"), Err(SharedDbError::Exists)));
        assert!(is_owner(&c, "Team@Example.com").unwrap());
        assert!(is_owner(&c, "team@example.com").unwrap());
        assert!(!is_owner(&c, "alice@example.com").unwrap());

        set_member(&c, id, "Alice@example.com", Role::Send, 110, "admin@example.com").unwrap();
        set_member(&c, id, "bob@example.com", Role::Read, 111, "admin@example.com").unwrap();
        assert_eq!(role_now(&c, id, "alice@example.com").unwrap(), Some(Role::Send));
        assert_eq!(role_now(&c, id, "bob@example.com").unwrap(), Some(Role::Read));
        assert_eq!(role_now(&c, id, "carol@example.com").unwrap(), None);
        let mine = memberships(&c, "alice@example.com").unwrap();
        assert_eq!((mine.len(), mine[0].0.login.as_str(), mine[0].1), (1, "team@example.com", Role::Send));

        // A role change keeps the row.
        set_member(&c, id, "alice@example.com", Role::Read, 120, "admin@example.com").unwrap();
        assert_eq!(members(&c, id).unwrap()[0].added_at, 110);
        assert_eq!(role_now(&c, id, "alice@example.com").unwrap(), Some(Role::Read));

        // Removal: no member from the first step on; the row until the last.
        assert!(mark_revoking(&c, id, "bob@example.com").unwrap());
        assert_eq!(role_now(&c, id, "bob@example.com").unwrap(), None);
        assert!(memberships(&c, "bob@example.com").unwrap().is_empty());
        assert!(members(&c, id).unwrap().iter().any(|m| m.login == "bob@example.com" && m.revoking));
        forget_revoked(&c, id, "bob@example.com").unwrap();
        assert_eq!(members(&c, id).unwrap().len(), 1);

        // A deleted mailbox has no members that count.
        disable(&c, id, 200).unwrap();
        assert_eq!(role_now(&c, id, "alice@example.com").unwrap(), None);
        assert!(memberships(&c, "alice@example.com").unwrap().is_empty());
        assert!(delete_by_login(&c, "team@example.com").unwrap());
        assert!(all_members(&c).unwrap().is_empty());
        assert!(list(&c).unwrap().is_empty());
    }

    fn token(c: &Connection, id: &str, login: &str) {
        let row = crate::app_tokens::NewToken {
            id,
            user_hash: "hash",
            login,
            name: "Agent",
            scope: "mail.read",
            secret_sha256: "x",
            created_at: 1,
            expires_at: None,
        };
        assert!(crate::app_tokens::create(c, &row, 10).unwrap());
    }

    #[test]
    fn an_agent_reaches_a_mailbox_only_through_every_gate() {
        let c = db();
        let id = create(&c, "team@example.com", "h1", "Team", b"s", 1, "a").unwrap();
        set_member(&c, id, "alice@example.com", Role::Read, 2, "a").unwrap();
        token(&c, "t1", "alice@example.com");
        token(&c, "t2", "bob@example.com");
        let reach = |t: &str, l: &str| agent_reach(&c, t, l).unwrap().into_iter().map(|r| (r.mailbox_id, r.role)).collect::<Vec<_>>();
        // Not ticked, not allowed: nothing.
        assert!(reach("t1", "alice@example.com").is_empty());
        set_token_mailboxes(&c, "t1", &[id]).unwrap();
        assert!(reach("t1", "alice@example.com").is_empty(), "agents not allowed");
        assert!(set_agents_allowed(&c, id, true).unwrap());
        assert!(get(&c, id).unwrap().unwrap().agents_allowed);
        assert_eq!(reach("t1", "Alice@example.com"), [(id, Role::Read)], "the member's role, no more");
        // Another user's token ticked on it does not reach it (not a member).
        set_token_mailboxes(&c, "t2", &[id]).unwrap();
        assert!(reach("t2", "bob@example.com").is_empty());
        // Nor a token asked for as someone else.
        assert!(reach("t1", "bob@example.com").is_empty());
        set_member(&c, id, "alice@example.com", Role::Send, 3, "a").unwrap();
        assert_eq!(reach("t1", "alice@example.com"), [(id, Role::Send)]);
        // A deleted mailbox is reached by no one.
        disable(&c, id, 9).unwrap();
        assert!(reach("t1", "alice@example.com").is_empty());
    }

    #[test]
    fn a_removed_member_s_tokens_lose_the_mailbox_and_a_revoked_token_its_ticks() {
        let c = db();
        let id = create(&c, "team@example.com", "h1", "Team", b"s", 1, "a").unwrap();
        set_member(&c, id, "alice@example.com", Role::Send, 2, "a").unwrap();
        set_member(&c, id, "bob@example.com", Role::Send, 2, "a").unwrap();
        token(&c, "t1", "alice@example.com");
        token(&c, "t2", "bob@example.com");
        set_token_mailboxes(&c, "t1", &[id]).unwrap();
        set_token_mailboxes(&c, "t2", &[id]).unwrap();
        mark_revoking(&c, id, "alice@example.com").unwrap();
        assert!(token_mailboxes(&c, "t1").unwrap().is_empty());
        assert_eq!(token_mailboxes(&c, "t2").unwrap(), [id], "other members keep theirs");
        assert!(crate::app_tokens::revoke(&c, "hash", "t2").unwrap());
        assert!(tokens_mailboxes(&c, "hash").unwrap().is_empty());
    }

    #[test]
    fn readding_a_member_being_removed_keeps_them() {
        let c = db();
        let id = create(&c, "team@example.com", "h1", "Team", b"s", 1, "a").unwrap();
        set_member(&c, id, "alice@example.com", Role::Send, 2, "a").unwrap();
        mark_revoking(&c, id, "alice@example.com").unwrap();
        set_member(&c, id, "alice@example.com", Role::Read, 3, "a").unwrap();
        forget_revoked(&c, id, "alice@example.com").unwrap();
        assert_eq!(role_now(&c, id, "alice@example.com").unwrap(), Some(Role::Read));
    }

    #[test]
    fn at_most_twenty_members() {
        let c = db();
        let id = create(&c, "team@example.com", "h1", "Team", b"s", 1, "a").unwrap();
        for i in 0..MAX_MEMBERS {
            set_member(&c, id, &format!("user{i}@example.com"), Role::Read, 2, "a").unwrap();
        }
        assert!(matches!(set_member(&c, id, "one-more@example.com", Role::Read, 3, "a"), Err(SharedDbError::MemberLimit)));
        // Changing an existing member's role is not adding one.
        set_member(&c, id, "user0@example.com", Role::Send, 3, "a").unwrap();
    }
}
