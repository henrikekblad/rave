//! Assignments and answers in shared mailboxes (V027, see
//! `crate::shared_mailbox::assign`): who a conversation is assigned to, and
//! which member answered which message of it from Rave. Keyed by the
//! mailbox and the conversation's thread key (`messages.thread_id`).

use rusqlite::{Connection, params};
use serde::Serialize;

use super::shared_mailboxes::SharedDbError;

type Result<T> = std::result::Result<T, SharedDbError>;

/// Who a conversation is assigned to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Assignment {
    pub mailbox_id: i64,
    pub thread_id: String,
    pub assignee: String,
    pub assigned_by: String,
    pub assigned_at: i64,
}

/// A member's reply from Rave to a message of the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub thread_id: String,
    pub in_reply_to: String,
    pub member: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub answered_at: i64,
}

const ASSIGNMENT_COLS: &str = "mailbox_id, thread_id, assignee, assigned_by, assigned_at";

fn assignment(r: &rusqlite::Row<'_>) -> rusqlite::Result<Assignment> {
    Ok(Assignment { mailbox_id: r.get(0)?, thread_id: r.get(1)?, assignee: r.get(2)?, assigned_by: r.get(3)?, assigned_at: r.get(4)? })
}

/// Every assignment of every mailbox (at start, into memory).
pub fn all(c: &Connection) -> Result<Vec<Assignment>> {
    let mut st = c.prepare(&format!("SELECT {ASSIGNMENT_COLS} FROM shared_assignments ORDER BY mailbox_id, thread_id"))?;
    let rows = st.query_map([], assignment)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Assign the conversations to `assignee` (lower case), or take their
/// assignment away (`None`), in one transaction.
pub fn set(c: &Connection, mailbox_id: i64, threads: &[String], assignee: Option<&str>, by: &str, now: i64) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    for thread in threads {
        match assignee {
            Some(who) => {
                tx.execute(
                    "INSERT INTO shared_assignments (mailbox_id, thread_id, assignee, assigned_by, assigned_at)
                     VALUES (?1, ?2, lower(?3), lower(?4), ?5)
                     ON CONFLICT(mailbox_id, thread_id) DO UPDATE SET
                       assignee = excluded.assignee, assigned_by = excluded.assigned_by, assigned_at = excluded.assigned_at",
                    params![mailbox_id, thread, who, by, now],
                )?;
            }
            None => {
                tx.execute("DELETE FROM shared_assignments WHERE mailbox_id = ?1 AND thread_id = ?2", params![mailbox_id, thread])?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

/// The assignments to `login` in the mailbox go (they are no member any
/// more); the conversations they were on.
pub fn forget_assignee(c: &Connection, mailbox_id: i64, login: &str) -> Result<Vec<String>> {
    let mut st = c.prepare("DELETE FROM shared_assignments WHERE mailbox_id = ?1 AND assignee = lower(?2) RETURNING thread_id")?;
    let rows = st.query_map(params![mailbox_id, login], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// A member's reply as the mailbox to `in_reply_to` (the newest one per
/// member and message is kept).
pub fn record_answer(c: &Connection, mailbox_id: i64, thread_id: &str, in_reply_to: &str, member: &str, agent: Option<&str>, now: i64) -> Result<()> {
    c.execute(
        "INSERT INTO shared_answers (mailbox_id, thread_id, in_reply_to, member, agent, answered_at)
         VALUES (?1, ?2, ?3, lower(?4), ?5, ?6)
         ON CONFLICT(mailbox_id, in_reply_to, member) DO UPDATE SET
           thread_id = excluded.thread_id, agent = excluded.agent, answered_at = excluded.answered_at",
        params![mailbox_id, thread_id, in_reply_to, member, agent, now],
    )?;
    Ok(())
}

/// The answers in these conversations, newest first.
pub fn answers(c: &Connection, mailbox_id: i64, threads: &[String]) -> Result<Vec<Answer>> {
    if threads.is_empty() {
        return Ok(Vec::new());
    }
    let json = serde_json::to_string(threads).unwrap_or_else(|_| "[]".into());
    let mut st = c.prepare(
        "SELECT thread_id, in_reply_to, member, agent, answered_at FROM shared_answers
         WHERE mailbox_id = ?1 AND thread_id IN (SELECT value FROM json_each(?2))
         ORDER BY answered_at DESC, member",
    )?;
    let rows = st
        .query_map(params![mailbox_id, json], |r| {
            Ok(Answer { thread_id: r.get(0)?, in_reply_to: r.get(1)?, member: r.get(2)?, agent: r.get(3)?, answered_at: r.get(4)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE shared_mailboxes (id INTEGER PRIMARY KEY);
             INSERT INTO shared_mailboxes VALUES (1), (2);",
        )
        .unwrap();
        c.execute_batch(include_str!("../migrations_server/V027__shared_assignments.sql")).unwrap();
        c
    }

    fn keys(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn assign_reassign_and_take_away() {
        let c = db();
        set(&c, 1, &keys(&["<a@example.com>", "<b@example.com>"]), Some("Alice@example.com"), "bob@example.com", 10).unwrap();
        set(&c, 2, &keys(&["<a@example.com>"]), Some("carol@example.com"), "carol@example.com", 11).unwrap();
        let rows = all(&c).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].assignee, "alice@example.com", "stored in lower case");
        // Assigned to someone else: replaced, not added.
        set(&c, 1, &keys(&["<a@example.com>"]), Some("bob@example.com"), "bob@example.com", 12).unwrap();
        let a = all(&c).unwrap().into_iter().find(|a| a.mailbox_id == 1 && a.thread_id == "<a@example.com>").unwrap();
        assert_eq!((a.assignee.as_str(), a.assigned_at), ("bob@example.com", 12));
        set(&c, 1, &keys(&["<a@example.com>"]), None, "bob@example.com", 13).unwrap();
        assert_eq!(all(&c).unwrap().len(), 2);
        // A member removed: their assignments in that mailbox only.
        assert_eq!(forget_assignee(&c, 1, "ALICE@example.com").unwrap(), keys(&["<b@example.com>"]));
        assert_eq!(all(&c).unwrap().len(), 1);
        // The mailbox gone: everything of it.
        c.execute("DELETE FROM shared_mailboxes WHERE id = 2", []).unwrap();
        assert!(all(&c).unwrap().is_empty());
    }

    #[test]
    fn answers_newest_first_per_conversation() {
        let c = db();
        record_answer(&c, 1, "<t@example.com>", "<t@example.com>", "alice@example.com", None, 10).unwrap();
        record_answer(&c, 1, "<t@example.com>", "<r2@example.com>", "bob@example.com", Some("Assistant"), 20).unwrap();
        record_answer(&c, 1, "<u@example.com>", "<u@example.com>", "bob@example.com", None, 30).unwrap();
        // The same member answering the same message again: one row, newer.
        record_answer(&c, 1, "<t@example.com>", "<t@example.com>", "Alice@example.com", None, 40).unwrap();
        let got = answers(&c, 1, &keys(&["<t@example.com>"])).unwrap();
        assert_eq!(got.iter().map(|a| (a.member.as_str(), a.answered_at)).collect::<Vec<_>>(), [("alice@example.com", 40), ("bob@example.com", 20)]);
        assert_eq!(got[1].agent.as_deref(), Some("Assistant"));
        assert!(answers(&c, 2, &keys(&["<t@example.com>"])).unwrap().is_empty(), "another mailbox's");
        assert!(answers(&c, 1, &[]).unwrap().is_empty());
    }
}
