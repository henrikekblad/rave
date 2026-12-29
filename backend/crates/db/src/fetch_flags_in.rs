//! Bring read, starred and answered changed at the source here (#176, the
//! other way of [`crate::fetch_flags`]): for `fetch::flags_in` in the server,
//! which finds what changed at the source after each fetch run (V174).
//!
//! Each ledger row keeps, besides what [`crate::fetch_flags`] keeps,
//! `flags_source`: the state at the source when Rave last saw it or set it
//! there. A change at the source is what differs from it (from the state it
//! was fetched with, `flags_fetched`, while it is NULL); a message with
//! neither is only taken as the starting point. See [`SourceRow::merge`]
//! for what is brought here, and the rule when both sides changed.
//!
//! Where looking at each folder at the source stands is kept in
//! `fetch_flags_marks` ([`Mark`]).

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};

use crate::fetch_flags::{state_sql, Candidate, ANSWERED, FLAGS, SENDABLE};
use crate::{DbContext, DbError};

/// Where looking at a folder at the source stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub remote_folder: String,
    pub uid_validity: u32,
    /// HIGHESTMODSEQ seen last (CONDSTORE); 0 without it.
    pub highest_modseq: u64,
    /// When its flags were last scanned (without CONDSTORE).
    pub scanned_at: Option<i64>,
}

pub fn get_mark(conn: &Connection, account_id: i64, folder: &str) -> Result<Option<Mark>, DbError> {
    conn.query_row(
        "SELECT remote_folder, uid_validity, highest_modseq, scanned_at FROM fetch_flags_marks WHERE account_id = ?1 AND remote_folder = ?2",
        params![account_id, folder],
        |r| Ok(Mark { remote_folder: r.get(0)?, uid_validity: r.get(1)?, highest_modseq: r.get::<_, i64>(2)? as u64, scanned_at: r.get(3)? }),
    )
    .optional()
    .context("flags mark")
}

pub fn set_mark(conn: &Connection, account_id: i64, m: &Mark) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO fetch_flags_marks (account_id, remote_folder, uid_validity, highest_modseq, scanned_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (account_id, remote_folder) DO UPDATE SET uid_validity = ?3, highest_modseq = ?4, scanned_at = ?5",
        params![account_id, m.remote_folder, m.uid_validity, m.highest_modseq as i64, m.scanned_at],
    )
    .map(|_| ())
    .context("flags mark")
}

/// Forget where looking at the source stood (the option turned off, or the
/// account pointed elsewhere): the next look starts from then.
pub fn forget_marks(conn: &Connection, account_id: i64) -> Result<(), DbError> {
    conn.execute("DELETE FROM fetch_flags_marks WHERE account_id = ?1", [account_id]).map(|_| ()).context("forget flags marks")
}

/// The folders at the source the account's ongoing fetch took mail from
/// (INBOX, the spam folder), by name.
pub fn fetched_folders(conn: &Connection, account_id: i64) -> Result<Vec<String>, DbError> {
    let sql = format!("SELECT DISTINCT l.remote_folder FROM fetch_ledger l WHERE {SENDABLE} ORDER BY 1");
    let mut st = conn.prepare(&sql).context("fetched folders")?;
    let rows = st.query_map([account_id], |r| r.get(0)).context("fetched folders")?;
    rows.collect::<Result<_, _>>().context("fetched folders")
}

/// A fetched message as this needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceRow {
    pub ledger_id: i64,
    pub message_key: String,
    pub remote_uid: u32,
    pub fetched_at: i64,
    /// Its state here (its copies outside Sent and the shared mailboxes);
    /// `None`: no copy here.
    pub here: Option<i64>,
    pub sent: Option<i64>,
    pub fetched: Option<i64>,
    pub source: Option<i64>,
}

/// What to do with a message seen at the source with the state `there`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Merge {
    /// Bits to set and to take away here.
    pub add: i64,
    pub remove: i64,
    /// Changed at the source, but also here and not sent yet: kept as it is
    /// here (Rave wins), to be sent there next.
    pub kept: i64,
    /// `flags_sent` from now on (`None`: unchanged).
    pub sent: Option<i64>,
    /// Nothing known of its state at the source before: `there` is only
    /// the starting point.
    pub start: bool,
}

impl SourceRow {
    /// Whether `there` is a change at the source since Rave last saw it
    /// there (as [`Self::merge`] counts one, whether or not it has a copy
    /// here); never seen: no change, only the starting point.
    pub fn changed_there(&self, there: i64) -> bool {
        self.source.or(self.fetched).is_some_and(|base| (there & !base) | (base & !there & !ANSWERED) != 0)
    }

    /// The rule (see the module docs), per flag: what changed at the source
    /// since Rave last saw it there is brought here, unless it was changed
    /// here too and not sent yet (only while sending back is on: `to_source`,
    /// `since` as there): then the state here wins and goes to the source
    /// next. `\Answered` is only ever added. A message without a copy here
    /// is left alone.
    pub fn merge(&self, there: i64, since: i64, to_source: bool) -> Merge {
        let Some(base) = self.source.or(self.fetched) else {
            return Merge { start: true, ..Merge::default() };
        };
        let Some(here) = self.here else { return Merge::default() };
        let changed_add = there & !base;
        let changed_remove = base & !there & !ANSWERED;
        let pending = if to_source {
            let c = Candidate {
                ledger_id: self.ledger_id,
                message_key: String::new(),
                remote_folder: String::new(),
                remote_uid: self.remote_uid,
                uid_validity: 0,
                size: 0,
                fetched_at: self.fetched_at,
                here,
                sent: self.sent,
                fetched: self.fetched,
            };
            let (a, r) = c.change(since);
            a | r
        } else {
            0
        };
        let add = changed_add & !pending & !here;
        let remove = changed_remove & !pending & here;
        let kept = (changed_add | changed_remove) & pending & (here ^ there);
        let now_here = (here | add) & !remove;
        // What is still to go stays to go; what came from there is no change
        // here to send back.
        let sent = (to_source && (add | remove) != 0).then_some(now_here ^ pending);
        Merge { add, remove, kept, sent, start: false }
    }
}

fn row_to_source(r: &rusqlite::Row<'_>) -> rusqlite::Result<SourceRow> {
    Ok(SourceRow {
        ledger_id: r.get(0)?,
        message_key: r.get(1)?,
        remote_uid: r.get(2)?,
        fetched_at: r.get(3)?,
        sent: r.get(4)?,
        fetched: r.get(5)?,
        source: r.get(6)?,
        here: r.get(7)?,
    })
}

const ROW: &str = "l.id, l.message_key, l.remote_uid, l.fetched_at, l.flags_sent, l.flags_fetched, l.flags_source";

/// The account's fetched messages (as for sending back: never an import's)
/// with these Message-IDs.
pub fn rows_by_key(conn: &Connection, account_id: i64, keys: &[String]) -> Result<Vec<SourceRow>, DbError> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let sent = crate::fetch_flags::not_own_folders(conn)?;
    let first_key = 2 + sent.len();
    let marks = (first_key..first_key + keys.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
    let sql = format!("SELECT {ROW}, {} FROM fetch_ledger l WHERE {SENDABLE} AND l.message_key IN ({marks})", state_sql(2, sent.len()));
    let mut args: Vec<&dyn rusqlite::ToSql> = vec![&account_id];
    args.extend(sent.iter().map(|s| s as &dyn rusqlite::ToSql));
    args.extend(keys.iter().map(|k| k as &dyn rusqlite::ToSql));
    let mut st = conn.prepare(&sql).context("flags from the source")?;
    let rows = st.query_map(args.as_slice(), row_to_source).context("flags from the source")?;
    rows.collect::<Result<_, _>>().context("flags from the source")
}

/// Up to `limit` of the account's messages fetched from `folder` (with this
/// UIDVALIDITY) since `since`, the newest first: what a scan looks at on a
/// server without CONDSTORE.
pub fn rows_to_scan(conn: &Connection, account_id: i64, folder: &str, uid_validity: u32, since: i64, limit: usize) -> Result<Vec<SourceRow>, DbError> {
    let sent = crate::fetch_flags::not_own_folders(conn)?;
    let sql = format!(
        "SELECT {ROW}, {} FROM fetch_ledger l WHERE {SENDABLE} AND l.remote_folder = ?2 AND l.uid_validity = ?3 AND l.fetched_at >= ?4
         ORDER BY l.id DESC LIMIT ?5",
        state_sql(6, sent.len())
    );
    let limit = limit as i64;
    let mut args: Vec<&dyn rusqlite::ToSql> = vec![&account_id, &folder, &uid_validity, &since, &limit];
    args.extend(sent.iter().map(|s| s as &dyn rusqlite::ToSql));
    let mut st = conn.prepare(&sql).context("flags to scan")?;
    let rows = st.query_map(args.as_slice(), row_to_source).context("flags to scan")?;
    rows.collect::<Result<_, _>>().context("flags to scan")
}

/// A copy here: folder, UID and flags as cached.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyHere {
    pub folder: String,
    pub uid: u32,
    pub flags: String,
}

/// The copies here of these Message-IDs outside the Sent folders and the
/// shared mailboxes' (what the state here is read from, see
/// [`crate::fetch_flags`]), by Message-ID.
pub fn copies(conn: &Connection, keys: &[String]) -> Result<HashMap<String, Vec<CopyHere>>, DbError> {
    let mut out: HashMap<String, Vec<CopyHere>> = HashMap::new();
    if keys.is_empty() {
        return Ok(out);
    }
    let sent = crate::fetch_flags::not_own_folders(conn)?;
    let sent_marks = (1..=sent.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
    let key_marks = (sent.len() + 1..sent.len() + 1 + keys.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
    let sql = format!("SELECT message_id, folder, uid, flags FROM messages WHERE message_id IN ({key_marks}) AND folder NOT IN ({sent_marks}) ORDER BY folder, uid");
    let mut args: Vec<&dyn rusqlite::ToSql> = sent.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
    args.extend(keys.iter().map(|k| k as &dyn rusqlite::ToSql));
    let mut st = conn.prepare(&sql).context("copies here")?;
    let rows = st
        .query_map(args.as_slice(), |r| Ok((r.get::<_, String>(0)?, CopyHere { folder: r.get(1)?, uid: r.get(2)?, flags: r.get::<_, Option<String>>(3)?.unwrap_or_default() })))
        .context("copies here")?;
    for row in rows {
        let (key, copy) = row.context("copies here")?;
        out.entry(key).or_default().push(copy);
    }
    Ok(out)
}

/// The cached flags `csv` with the flags of the bits `add` set and those of
/// `remove` taken away (others, keywords too, kept), sorted as the sync
/// writes them.
pub fn changed_csv(csv: &str, add: i64, remove: i64) -> String {
    let mut flags: Vec<String> = csv.split(',').map(str::trim).filter(|f| !f.is_empty()).map(String::from).collect();
    for (bit, name) in FLAGS {
        let has = flags.iter().any(|f| f.eq_ignore_ascii_case(name));
        if add & bit != 0 && !has {
            flags.push(name.to_string());
        }
        if remove & bit != 0 {
            flags.retain(|f| !f.eq_ignore_ascii_case(name));
        }
    }
    flags.sort();
    flags.join(",")
}

/// What was done for a message: its ledger row's new `flags_sent` (`None`:
/// unchanged) and `flags_source`, and the copies here set (with their new
/// flags, see [`changed_csv`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub ledger_id: i64,
    pub sent: Option<i64>,
    pub source: i64,
    pub copies: Vec<CopyHere>,
}

/// Note what was done (after the copies were set on the server here): the
/// cache, the folders' unread counts and the ledger, in one transaction.
pub fn note_done(conn: &Connection, done: &[Done]) -> Result<(), DbError> {
    if done.is_empty() {
        return Ok(());
    }
    crate::write_atomic(conn, |tx| {
        let mut folders: Vec<&str> = Vec::new();
        for d in done {
            for c in &d.copies {
                crate::messages::update_message_flags(tx, &c.folder, c.uid, &c.flags)?;
                if !folders.contains(&c.folder.as_str()) {
                    folders.push(&c.folder);
                }
            }
            tx.execute(
                "UPDATE fetch_ledger SET flags_source = ?2, flags_sent = COALESCE(?3, flags_sent) WHERE id = ?1",
                params![d.ledger_id, d.source, d.sent],
            )
            .context("flags from the source")?;
        }
        for f in folders {
            crate::folders::refresh_unread_count(tx, f)?;
        }
        Ok(())
    })
}

/// Note the state at the source of these ledger rows: (ledger id, state).
pub fn note_source(conn: &Connection, rows: &[(i64, i64)]) -> Result<(), DbError> {
    if rows.is_empty() {
        return Ok(());
    }
    crate::write_atomic(conn, |tx| {
        let mut st = tx.prepare_cached("UPDATE fetch_ledger SET flags_source = ?2 WHERE id = ?1").context("flags at the source")?;
        for (id, state) in rows {
            st.execute(params![id, state]).context("flags at the source")?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch_accounts::{self as fa, AccountFields, LedgerEntry};
    use crate::fetch_flags::{FLAGGED, SEEN};
    use crate::folders::UpsertFolderParams;
    use crate::messages::UpsertMessageParams;
    use crate::pool::open_test_db;

    fn row(here: Option<i64>, sent: Option<i64>, fetched: Option<i64>, source: Option<i64>) -> SourceRow {
        SourceRow { ledger_id: 1, message_key: "<a@x>".into(), remote_uid: 1, fetched_at: 50, here, sent, fetched, source }
    }

    #[test]
    fn a_change_at_the_source_is_brought_here() {
        // Read at the source since it was fetched: read here.
        let m = row(Some(0), None, Some(0), None).merge(SEEN, 10, false);
        assert_eq!((m.add, m.remove, m.kept, m.sent, m.start), (SEEN, 0, 0, None, false));
        // Unstarred there since Rave last saw it: unstarred here.
        let m = row(Some(SEEN | FLAGGED), Some(SEEN | FLAGGED), Some(0), Some(SEEN | FLAGGED)).merge(SEEN, 10, true);
        assert_eq!((m.add, m.remove, m.sent), (0, FLAGGED, Some(SEEN)));
        // Already so here: nothing to do.
        assert_eq!(row(Some(SEEN), Some(SEEN), Some(0), None).merge(SEEN, 10, true), Merge::default());
        // Unchanged at the source: a difference here is not undone.
        assert_eq!(row(Some(SEEN), None, Some(0), Some(0)).merge(0, 10, false), Merge::default());
    }

    #[test]
    fn answered_is_never_taken_away_and_nothing_known_is_a_start() {
        let m = row(Some(ANSWERED), Some(ANSWERED), Some(ANSWERED), None).merge(0, 10, true);
        assert_eq!((m.add, m.remove), (0, 0));
        assert_eq!(row(Some(0), None, None, None).merge(SEEN, 10, true), Merge { start: true, ..Merge::default() });
        // No copy here: left alone.
        assert_eq!(row(None, None, Some(0), None).merge(SEEN, 10, true), Merge::default());
        // ...though it is a change there, which the run waits on.
        assert!(row(None, None, Some(0), None).changed_there(SEEN));
        assert!(!row(None, None, Some(SEEN), Some(ANSWERED | SEEN)).changed_there(SEEN), "answered taken away is no change");
        assert!(!row(None, None, None, None).changed_there(SEEN), "never seen: a start");
    }

    /// Both sides changed the read state since Rave last saw the source,
    /// the change here not sent yet: Rave wins, and still goes there; a
    /// change of another flag at the source still comes.
    #[test]
    fn changed_on_both_sides_rave_wins() {
        // Sent read; marked unread here since; meanwhile the source has it
        // read still, but starred (seen there as unread before: base 0).
        let r = row(Some(0), Some(SEEN), Some(0), Some(0));
        let m = r.merge(SEEN | FLAGGED, 10, true);
        assert_eq!((m.add, m.remove, m.kept), (FLAGGED, 0, SEEN));
        // flags_sent keeps the unread here pending (sent: read).
        assert_eq!(m.sent, Some(FLAGGED | SEEN));
        let after = Candidate { ledger_id: 1, message_key: String::new(), remote_folder: String::new(), remote_uid: 1, uid_validity: 0, size: 0, fetched_at: 50, here: FLAGGED, sent: m.sent, fetched: Some(0) };
        assert_eq!(after.change(10), (0, SEEN), "unread still goes to the source");
        // Without sending back nothing waits here: the source's change comes.
        let m = r.merge(SEEN | FLAGGED, 10, false);
        assert_eq!((m.add, m.remove, m.kept, m.sent), (SEEN | FLAGGED, 0, 0, None));
    }

    /// What was brought here is no change for sending back: nothing to send.
    #[test]
    fn a_change_brought_here_is_not_sent_back() {
        let r = row(Some(0), Some(0), Some(0), Some(0));
        let m = r.merge(SEEN, 10, true);
        assert_eq!((m.add, m.sent), (SEEN, Some(SEEN)));
        let after = Candidate { ledger_id: 1, message_key: String::new(), remote_folder: String::new(), remote_uid: 1, uid_validity: 0, size: 0, fetched_at: 50, here: SEEN, sent: m.sent, fetched: Some(0) };
        assert_eq!(after.change(10), (0, 0));
    }

    #[test]
    fn flags_csv_keeps_keywords() {
        assert_eq!(changed_csv("$label,\\Flagged", SEEN, FLAGGED), "$label,\\Seen");
        assert_eq!(changed_csv("", SEEN | ANSWERED, 0), "\\Answered,\\Seen");
        assert_eq!(changed_csv("\\seen", SEEN, 0), "\\seen");
    }

    fn fields() -> AccountFields {
        AccountFields {
            name: "Mail".into(),
            host: "imap.example.com".into(),
            port: 993,
            security: "tls".into(),
            username: "alice@example.com".into(),
            auth: "password".into(),
            fetch_spam: false,
            enabled: true,
            apply_filters: true,
            cleanup_days: None,
            backfill_days: None,
            local_login: "alice@example.org".into(),
            deliver_folder: None,
            mirror_deletes: None,
            flags_to_source: None,
            flags_from_source: Some(true),
        }
    }

    #[test]
    fn rows_copies_marks_and_what_was_done() {
        let conn = open_test_db();
        for (name, flags) in [("INBOX", ""), ("Sent", "\\Sent"), ("Archive", ""), ("shared/team@example.com", "")] {
            crate::folders::upsert_folder(&conn, UpsertFolderParams { name, delimiter: Some("/"), parent: None, flags_csv: flags, is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 1, highest_modseq: 0 }).unwrap();
        }
        let id = fa::insert_account(&conn, &fields(), b"x", 10).unwrap();
        assert!(fa::get_account(&conn, id).unwrap().unwrap().flags_from_source);
        for (uid, key, result) in [(1, "<a@x>", "lmtp"), (2, "<b@x>", "lmtp"), (3, "<imp@x>", "import")] {
            let e = LedgerEntry { account_id: id, remote_folder: "INBOX".into(), remote_uid: uid, uid_validity: 1, message_key: key.into(), size: 10, fetched_at: 20 + uid as i64, result: result.into() };
            fa::ledger_insert(&conn, &e).unwrap();
        }
        let msg = |folder: &str, uid: u32, id: &str, flags: &str| {
            crate::messages::upsert_message(&conn, folder, uid, UpsertMessageParams { message_id: Some(id), in_reply_to: None, references_header: None, subject: "s", from_address: "bob@example.com", from_name: "Bob", to_json: "[]", cc_json: "[]", date: "", date_epoch: 1, flags_csv: flags, size: 10, has_attachments: false, snippet: "", reaction: None }).unwrap();
        };
        // Moved to the archive here; a copy in Sent does not count, nor the
        // copy a team mailbox got of the same mail.
        msg("Archive", 7, "<a@x>", "\\Flagged");
        msg("Sent", 1, "<a@x>", "\\Seen");
        msg("shared/team@example.com", 3, "<a@x>", "\\Seen");
        msg("shared/team@example.com", 4, "<b@x>", "\\Seen");
        msg("INBOX", 2, "<imp@x>", "");

        assert_eq!(fetched_folders(&conn, id).unwrap(), vec!["INBOX".to_string()]);
        let keys: Vec<String> = ["<a@x>", "<b@x>", "<imp@x>"].map(String::from).to_vec();
        let mut rows = rows_by_key(&conn, id, &keys).unwrap();
        rows.sort_by_key(|r| r.ledger_id);
        assert_eq!(rows.iter().map(|r| (r.message_key.as_str(), r.here)).collect::<Vec<_>>(), vec![("<a@x>", Some(FLAGGED)), ("<b@x>", None)], "never an import's, nor the team's copy");
        let scan = rows_to_scan(&conn, id, "INBOX", 1, 22, 10).unwrap();
        assert_eq!(scan.iter().map(|r| r.message_key.as_str()).collect::<Vec<_>>(), vec!["<b@x>"], "since, newest first");
        let copies = copies(&conn, &keys).unwrap();
        assert_eq!(copies["<a@x>"], vec![CopyHere { folder: "Archive".into(), uid: 7, flags: "\\Flagged".into() }]);
        assert!(!copies.contains_key("<b@x>"), "only in a shared mailbox: no copy here");

        note_done(&conn, &[Done { ledger_id: rows[0].ledger_id, sent: Some(SEEN | FLAGGED), source: SEEN | FLAGGED, copies: vec![CopyHere { folder: "Archive".into(), uid: 7, flags: "\\Flagged,\\Seen".into() }] }]).unwrap();
        let r = rows_by_key(&conn, id, &keys[..1]).unwrap();
        assert_eq!((r[0].here, r[0].sent, r[0].source), (Some(SEEN | FLAGGED), Some(SEEN | FLAGGED), Some(SEEN | FLAGGED)));
        note_source(&conn, &[(rows[1].ledger_id, FLAGGED)]).unwrap();
        assert_eq!(rows_by_key(&conn, id, &keys[1..2]).unwrap()[0].source, Some(FLAGGED));

        // Marks: kept per folder, forgotten when turned off.
        let m = Mark { remote_folder: "INBOX".into(), uid_validity: 1, highest_modseq: 77, scanned_at: None };
        set_mark(&conn, id, &m).unwrap();
        set_mark(&conn, id, &Mark { highest_modseq: 80, ..m.clone() }).unwrap();
        assert_eq!(get_mark(&conn, id, "INBOX").unwrap().unwrap().highest_modseq, 80);
        assert!(fa::update_account(&conn, id, &fields(), None, 30).unwrap());
        assert!(get_mark(&conn, id, "INBOX").unwrap().is_some(), "saved again: kept");
        assert!(fa::update_account(&conn, id, &AccountFields { flags_from_source: Some(false), ..fields() }, None, 40).unwrap());
        assert!(get_mark(&conn, id, "INBOX").unwrap().is_none());
    }
}
