//! Synthetic UIDs for the mailboxes of JMAP accounts (V178, #259).
//!
//! JMAP names an email with a string id that is the same in every mailbox;
//! the fetch code works with IMAP's numbers per folder (the ledger, the
//! folder state's last UID, deletions passed on, flags sent back). So each
//! mailbox at the source that a JMAP account's fetch opens gets its own
//! numbering: an email gets the next UID of that mailbox the first time Rave
//! sees it there (`rave_mail::fetch::jmap`), and keeps it while it stays.
//! Taken out of the mailbox and put back, it gets a new one, as IMAP does.

use rusqlite::{params, params_from_iter, Connection, OptionalExtension};

use crate::{DbContext, DbError};

/// A mailbox's numbering.
#[derive(Debug, Clone, PartialEq)]
pub struct MailboxMap {
    pub uid_validity: u32,
    /// The UID the next email seen there gets.
    pub next_uid: u32,
    /// The JMAP Email state the numbering is up to date with.
    pub state: String,
    /// Raised by every change seen (see the migration).
    pub modseq: u64,
    /// Emails numbered there now.
    pub count: u32,
}

/// What a look at the source found changed in a mailbox.
#[derive(Debug, Clone, Default)]
pub struct MapChange {
    /// The UIDVALIDITY of a mailbox numbered for the first time (ignored
    /// for one numbered already).
    pub uid_validity: u32,
    /// The Email state the change brings the numbering up to.
    pub state: String,
    /// Emails now in the mailbox, in the order they are numbered; one
    /// numbered already is left as it is.
    pub added: Vec<String>,
    /// Emails no longer in it (or gone).
    pub removed: Vec<String>,
    /// Emails still in it whose flags or mailboxes changed.
    pub touched: Vec<String>,
}

/// Bound parameters per statement (SQLite allows 32 766; kept well below).
const CHUNK: usize = 500;

fn placeholders(n: usize, from: usize) -> String {
    (0..n).map(|i| format!("?{}", i + from)).collect::<Vec<_>>().join(",")
}

pub fn mailbox(conn: &Connection, account_id: i64, mailbox: &str) -> Result<Option<MailboxMap>, DbError> {
    conn.query_row(
        "SELECT m.uid_validity, m.next_uid, m.email_state, m.modseq,
                (SELECT COUNT(*) FROM jmap_uids u WHERE u.account_id = m.account_id AND u.mailbox_id = m.mailbox_id)
         FROM jmap_mailboxes m WHERE m.account_id = ?1 AND m.mailbox_id = ?2",
        params![account_id, mailbox],
        |r| {
            Ok(MailboxMap {
                uid_validity: r.get::<_, i64>(0)? as u32,
                next_uid: r.get::<_, i64>(1)? as u32,
                state: r.get(2)?,
                modseq: r.get::<_, i64>(3)? as u64,
                count: r.get::<_, i64>(4)? as u32,
            })
        },
    )
    .optional()
    .context("jmap mailbox")
}

/// Apply what changed in a mailbox, in one transaction: numbers the added
/// emails, drops the removed ones, raises the modseq of what changed and
/// notes the new state. Returns the numbering after it.
pub fn apply(conn: &Connection, account_id: i64, mailbox_id: &str, change: &MapChange) -> Result<MailboxMap, DbError> {
    crate::write_atomic(conn, |conn| apply_in(conn, account_id, mailbox_id, change))
}

fn apply_in(conn: &Connection, account_id: i64, mailbox_id: &str, change: &MapChange) -> Result<MailboxMap, DbError> {
    let old = match mailbox(conn, account_id, mailbox_id)? {
        Some(m) => m,
        None => {
            conn.execute(
                "INSERT INTO jmap_mailboxes (account_id, mailbox_id, uid_validity, next_uid, email_state, modseq) VALUES (?1, ?2, ?3, 1, ?4, 1)",
                params![account_id, mailbox_id, change.uid_validity as i64, change.state],
            )
            .context("jmap mailbox")?;
            MailboxMap { uid_validity: change.uid_validity, next_uid: 1, state: change.state.clone(), modseq: 1, count: 0 }
        }
    };
    let changed = !change.added.is_empty() || !change.touched.is_empty();
    let modseq = if changed { old.modseq + 1 } else { old.modseq };
    for chunk in change.removed.chunks(CHUNK) {
        let sql = format!(
            "DELETE FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 AND email_id IN ({})",
            placeholders(chunk.len(), 3)
        );
        let mut p: Vec<rusqlite::types::Value> = vec![account_id.into(), mailbox_id.to_string().into()];
        p.extend(chunk.iter().map(|s| s.clone().into()));
        conn.execute(&sql, params_from_iter(p)).context("jmap uids removed")?;
    }
    for chunk in change.touched.chunks(CHUNK) {
        let sql = format!(
            "UPDATE jmap_uids SET modseq = ?3 WHERE account_id = ?1 AND mailbox_id = ?2 AND email_id IN ({})",
            placeholders(chunk.len(), 4)
        );
        let mut p: Vec<rusqlite::types::Value> = vec![account_id.into(), mailbox_id.to_string().into(), (modseq as i64).into()];
        p.extend(chunk.iter().map(|s| s.clone().into()));
        conn.execute(&sql, params_from_iter(p)).context("jmap uids touched")?;
    }
    let mut next = old.next_uid;
    {
        let mut insert = conn
            .prepare_cached("INSERT OR IGNORE INTO jmap_uids (account_id, mailbox_id, uid, email_id, modseq) VALUES (?1, ?2, ?3, ?4, ?5)")
            .context("jmap uids added")?;
        for id in &change.added {
            if insert.execute(params![account_id, mailbox_id, next as i64, id, modseq as i64]).context("jmap uids added")? == 1 {
                next = next.checked_add(1).ok_or_else(|| DbError::Conflict("jmap uids exhausted".into()))?;
            }
        }
    }
    conn.execute(
        "UPDATE jmap_mailboxes SET next_uid = ?3, email_state = ?4, modseq = ?5 WHERE account_id = ?1 AND mailbox_id = ?2",
        params![account_id, mailbox_id, next as i64, change.state, modseq as i64],
    )
    .context("jmap mailbox")?;
    mailbox(conn, account_id, mailbox_id)?.ok_or_else(|| DbError::NotFound("jmap mailbox".into()))
}

fn uid_list(conn: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<Vec<u32>, DbError> {
    let mut st = conn.prepare_cached(sql).context("jmap uids")?;
    let rows = st.query_map(p, |r| r.get::<_, i64>(0)).context("jmap uids")?;
    rows.map(|r| r.map(|u| u as u32)).collect::<Result<Vec<_>, _>>().context("jmap uids")
}

/// UIDs above `after`, ascending, at most `limit`.
pub fn uids_after(conn: &Connection, account_id: i64, mailbox: &str, after: u32, limit: usize) -> Result<Vec<u32>, DbError> {
    uid_list(
        conn,
        "SELECT uid FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 AND uid > ?3 ORDER BY uid LIMIT ?4",
        params![account_id, mailbox, after as i64, limit as i64],
    )
}

/// UIDs in `lo..=hi`, ascending.
pub fn uids_between(conn: &Connection, account_id: i64, mailbox: &str, lo: u32, hi: u32) -> Result<Vec<u32>, DbError> {
    uid_list(
        conn,
        "SELECT uid FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 AND uid BETWEEN ?3 AND ?4 ORDER BY uid",
        params![account_id, mailbox, lo as i64, hi as i64],
    )
}

/// The `n` highest UIDs, ascending.
pub fn latest(conn: &Connection, account_id: i64, mailbox: &str, n: usize) -> Result<Vec<u32>, DbError> {
    let mut uids = uid_list(
        conn,
        "SELECT uid FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 ORDER BY uid DESC LIMIT ?3",
        params![account_id, mailbox, n as i64],
    )?;
    uids.reverse();
    Ok(uids)
}

/// The UIDs at these positions (1 = the lowest UID), as sequence numbers
/// are in IMAP, in the order asked; a position past the end is left out.
/// One scan of the mailbox's UIDs up to the last position asked for: the
/// import's size estimate asks for spread positions in a mailbox of up to
/// 200,000 emails, where a query per position (`OFFSET n`) would walk the
/// mailbox again for each.
pub fn at_positions(conn: &Connection, account_id: i64, mailbox: &str, seqs: &[u32]) -> Result<Vec<u32>, DbError> {
    let wanted: std::collections::BTreeSet<u32> = seqs.iter().copied().filter(|s| *s > 0).collect();
    let Some(&last) = wanted.last() else { return Ok(Vec::new()) };
    let mut st = conn
        .prepare_cached("SELECT uid FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 ORDER BY uid LIMIT ?3")
        .context("jmap uids")?;
    let rows = st.query_map(params![account_id, mailbox, i64::from(last)], |r| r.get::<_, i64>(0)).context("jmap uids")?;
    let mut found = std::collections::HashMap::new();
    for (i, uid) in rows.enumerate() {
        let pos = i as u32 + 1;
        let uid = uid.context("jmap uids")?;
        if wanted.contains(&pos) {
            found.insert(pos, uid as u32);
        }
    }
    Ok(seqs.iter().filter_map(|s| found.get(s).copied()).collect())
}

/// The email ids of these UIDs (those numbered), by UID.
pub fn ids_of(conn: &Connection, account_id: i64, mailbox: &str, uids: &[u32]) -> Result<Vec<(u32, String)>, DbError> {
    let mut out = Vec::new();
    for chunk in uids.chunks(CHUNK) {
        let sql = format!(
            "SELECT uid, email_id FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 AND uid IN ({}) ORDER BY uid",
            placeholders(chunk.len(), 3)
        );
        let mut p: Vec<rusqlite::types::Value> = vec![account_id.into(), mailbox.to_string().into()];
        p.extend(chunk.iter().map(|u| i64::from(*u).into()));
        let mut st = conn.prepare(&sql).context("jmap ids")?;
        let rows = st.query_map(params_from_iter(p), |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?))).context("jmap ids")?;
        out.extend(rows.collect::<Result<Vec<_>, _>>().context("jmap ids")?);
    }
    Ok(out)
}

/// The UIDs of these email ids (those numbered), ascending.
pub fn uids_of(conn: &Connection, account_id: i64, mailbox: &str, ids: &[String]) -> Result<Vec<(String, u32)>, DbError> {
    let mut out = Vec::new();
    for chunk in ids.chunks(CHUNK) {
        let sql = format!(
            "SELECT email_id, uid FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 AND email_id IN ({})",
            placeholders(chunk.len(), 3)
        );
        let mut p: Vec<rusqlite::types::Value> = vec![account_id.into(), mailbox.to_string().into()];
        p.extend(chunk.iter().map(|s| s.clone().into()));
        let mut st = conn.prepare(&sql).context("jmap uids")?;
        let rows = st.query_map(params_from_iter(p), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u32))).context("jmap uids")?;
        out.extend(rows.collect::<Result<Vec<_>, _>>().context("jmap uids")?);
    }
    out.sort_by_key(|(_, u)| *u);
    Ok(out)
}

/// Every email id numbered in the mailbox.
pub fn all_ids(conn: &Connection, account_id: i64, mailbox: &str) -> Result<Vec<String>, DbError> {
    let mut st = conn
        .prepare_cached("SELECT email_id FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 ORDER BY uid")
        .context("jmap ids")?;
    let rows = st.query_map(params![account_id, mailbox], |r| r.get::<_, String>(0)).context("jmap ids")?;
    rows.collect::<Result<Vec<_>, _>>().context("jmap ids")
}

/// (UID, modseq) of the emails changed after `modseq`.
pub fn changed_since(conn: &Connection, account_id: i64, mailbox: &str, modseq: u64) -> Result<Vec<(u32, u64)>, DbError> {
    let mut st = conn
        .prepare_cached("SELECT uid, modseq FROM jmap_uids WHERE account_id = ?1 AND mailbox_id = ?2 AND modseq > ?3")
        .context("jmap changes")?;
    let rows = st
        .query_map(params![account_id, mailbox, modseq as i64], |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, i64>(1)? as u64)))
        .context("jmap changes")?;
    rows.collect::<Result<Vec<_>, _>>().context("jmap changes")
}

/// Note the Message-IDs read for these UIDs (with `<>`).
pub fn note_message_ids(conn: &Connection, account_id: i64, mailbox: &str, ids: &[(u32, String)]) -> Result<(), DbError> {
    crate::write_atomic(conn, |conn| {
        let mut st = conn
            .prepare_cached("UPDATE jmap_uids SET message_id = ?4 WHERE account_id = ?1 AND mailbox_id = ?2 AND uid = ?3 AND message_id IS NOT ?4")
            .context("jmap message ids")?;
        for (uid, mid) in ids {
            st.execute(params![account_id, mailbox, i64::from(*uid), mid]).context("jmap message ids")?;
        }
        Ok(())
    })
}

/// The email ids (in any mailbox of the account) noted with this Message-ID.
pub fn emails_with_message_id(conn: &Connection, account_id: i64, message_id: &str) -> Result<Vec<String>, DbError> {
    let mut st = conn
        .prepare_cached("SELECT DISTINCT email_id FROM jmap_uids WHERE account_id = ?1 AND message_id = ?2")
        .context("jmap message ids")?;
    let rows = st.query_map(params![account_id, message_id], |r| r.get::<_, String>(0)).context("jmap message ids")?;
    rows.collect::<Result<Vec<_>, _>>().context("jmap message ids")
}

/// Forget an account's numbering (it points at another server or login now:
/// the mailboxes there are others).
pub fn forget(conn: &Connection, account_id: i64) -> Result<(), DbError> {
    conn.execute("DELETE FROM jmap_uids WHERE account_id = ?1", [account_id]).context("forget jmap uids")?;
    conn.execute("DELETE FROM jmap_mailboxes WHERE account_id = ?1", [account_id]).context("forget jmap uids")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = crate::pool::open_test_db();
        c.execute(
            "INSERT INTO fetch_accounts (id, name, host, username, password_enc, protocol, created_at, updated_at) VALUES (1, 'j', 'h', 'u', x'00', 'jmap', 1, 1)",
            [],
        )
        .unwrap();
        c
    }

    fn change(state: &str, added: &[&str], removed: &[&str], touched: &[&str]) -> MapChange {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect();
        MapChange { uid_validity: 77, state: state.into(), added: v(added), removed: v(removed), touched: v(touched) }
    }

    #[test]
    fn emails_are_numbered_once_and_keep_their_uid() {
        let c = conn();
        assert_eq!(mailbox(&c, 1, "mb").unwrap(), None);
        let m = apply(&c, 1, "mb", &change("s1", &["a", "b", "c"], &[], &[])).unwrap();
        assert_eq!((m.uid_validity, m.next_uid, m.count, m.state.as_str()), (77, 4, 3, "s1"));
        // Seen again (a change reported twice): not numbered again.
        let m = apply(&c, 1, "mb", &change("s2", &["b", "d"], &["a"], &[])).unwrap();
        assert_eq!((m.next_uid, m.count), (5, 3));
        assert_eq!(uids_after(&c, 1, "mb", 0, 10).unwrap(), vec![2, 3, 4]);
        assert_eq!(ids_of(&c, 1, "mb", &[2, 4, 9]).unwrap(), vec![(2, "b".to_string()), (4, "d".to_string())]);
        assert_eq!(uids_of(&c, 1, "mb", &["d".into(), "c".into(), "x".into()]).unwrap(), vec![("c".to_string(), 3), ("d".to_string(), 4)]);
        assert_eq!(latest(&c, 1, "mb", 2).unwrap(), vec![3, 4]);
        assert_eq!(at_positions(&c, 1, "mb", &[1, 3, 4]).unwrap(), vec![2, 4]);
        assert_eq!(uids_between(&c, 1, "mb", 3, 9).unwrap(), vec![3, 4]);
        assert_eq!(all_ids(&c, 1, "mb").unwrap(), vec!["b", "c", "d"]);
        // Taken out and put back: a new UID, as IMAP gives it.
        apply(&c, 1, "mb", &change("s3", &[], &["b"], &[])).unwrap();
        let m = apply(&c, 1, "mb", &change("s4", &["b"], &[], &[])).unwrap();
        assert_eq!(uids_of(&c, 1, "mb", &["b".into()]).unwrap(), vec![("b".to_string(), 5)]);
        assert_eq!(m.uid_validity, 77, "kept");
    }

    #[test]
    fn changes_raise_the_modseq() {
        let c = conn();
        let m = apply(&c, 1, "mb", &change("s1", &["a", "b"], &[], &[])).unwrap();
        let start = m.modseq;
        // Nothing changed: the same modseq, the new state.
        let m = apply(&c, 1, "mb", &change("s2", &[], &[], &[])).unwrap();
        assert_eq!((m.modseq, m.state.as_str()), (start, "s2"));
        let m = apply(&c, 1, "mb", &change("s3", &[], &[], &["b"])).unwrap();
        assert_eq!(changed_since(&c, 1, "mb", start).unwrap(), vec![(2, m.modseq)]);
        // Message-IDs noted in one mailbox find the email in another.
        note_message_ids(&c, 1, "mb", &[(2, "<b@example.com>".into())]).unwrap();
        apply(&c, 1, "other", &change("s1", &["b"], &[], &[])).unwrap();
        let ids = emails_with_message_id(&c, 1, "<b@example.com>").unwrap();
        assert_eq!(uids_of(&c, 1, "other", &ids).unwrap(), vec![("b".to_string(), 1)]);
        // Another mailbox and the account's removal.
        apply(&c, 1, "other", &change("s1", &["a"], &[], &[])).unwrap();
        forget(&c, 1).unwrap();
        assert_eq!(mailbox(&c, 1, "mb").unwrap(), None);
        assert!(all_ids(&c, 1, "other").unwrap().is_empty());
    }

    /// The one scan finds what a query per position (`OFFSET`) found.
    #[test]
    fn positions_are_found_as_one_query_per_position_found_them() {
        let c = conn();
        let ids: Vec<String> = (0..60).map(|i| format!("e{i}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        apply(&c, 1, "mb", &change("s1", &refs, &[], &[])).unwrap();
        // Gaps in the numbering, as removals leave.
        let gone: Vec<&str> = refs.iter().copied().step_by(7).collect();
        apply(&c, 1, "mb", &change("s2", &[], &gone, &[])).unwrap();
        let one_by_one = |seqs: &[u32]| -> Vec<u32> {
            seqs.iter()
                .filter(|s| **s > 0)
                .filter_map(|s| {
                    c.query_row(
                        "SELECT uid FROM jmap_uids WHERE account_id = 1 AND mailbox_id = 'mb' ORDER BY uid LIMIT 1 OFFSET ?1",
                        [i64::from(*s) - 1],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()
                    .unwrap()
                    .map(|u| u as u32)
                })
                .collect()
        };
        for seqs in [vec![], vec![0], vec![1], vec![51], vec![52, 1], vec![10, 3, 3, 0, 40, 99, 25], (0..=55).rev().collect::<Vec<u32>>()] {
            assert_eq!(at_positions(&c, 1, "mb", &seqs).unwrap(), one_by_one(&seqs), "{seqs:?}");
        }
    }
}
