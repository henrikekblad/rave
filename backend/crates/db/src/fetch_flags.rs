//! Send read, starred and answered back to the source (#176): what changed
//! here on fetched mail since the account's `flags_to_source` was turned on
//! (V169), for `fetch::flags` in the server to send after each fetch run.
//!
//! One way only. The state here is read from Rave's cache of the mailbox,
//! which follows every change (Rave's own views and bulk jobs, filters,
//! agents, and other mail apps connected to this mailbox): no list of
//! changes to keep in step. Each ledger row keeps, as bits (`SEEN`,
//! `FLAGGED`, `ANSWERED`):
//!
//! - `flags_sent`: the state here when it was last sent, or when it was
//!   first looked at (the starting point). A run sends what differs from it.
//!   Turning the option on sets it to the state here for all the account's
//!   mail ([`start`]), so nothing from before is sent.
//! - `flags_fetched`: the state at the source when it was fetched (the
//!   message arrives here with it). For mail fetched after the option was
//!   turned on and not looked at yet, what was added here since is sent (a
//!   filter that marks it read, a quick read before the next run); what is
//!   missing here is not, as the mail server here may not have kept a flag
//!   it was delivered with (no `sieve_before` script for LMTP), which is no
//!   change the user made.
//!
//! The state here of a message is that of its copies outside the Sent
//! folders (Rave's copy of mail the user sent to themselves is read) and
//! the shared mailboxes' folders (mail sent to both the account and a team
//! mailbox the user is a member of: the team's copy is not the user's):
//! a flag counts when any copy has it. A message with no copy in the cache
//! (deleted here, or in a folder not loaded yet) is left until it has one.
//! `\Answered` is only ever added at the source, never taken away.
//!
//! A run looks only at rows marked `flags_dirty` (V170): triggers on
//! `messages` mark the rows of a message whose copy here was cached,
//! changed, moved or removed, and every new row starts marked;
//! [`candidates`] clears those with nothing to send.

use rusqlite::{params, Connection};
use crate::{DbContext, DbError};

/// Read (`\Seen`).
pub const SEEN: i64 = 1;
/// Starred (`\Flagged`; Gmail shows it as starred).
pub const FLAGGED: i64 = 2;
/// Answered (`\Answered`).
pub const ANSWERED: i64 = 4;

/// The IMAP flag of each bit.
pub const FLAGS: [(i64, &str); 3] = [(SEEN, "\\Seen"), (FLAGGED, "\\Flagged"), (ANSWERED, "\\Answered")];

/// The bits of these IMAP flags (any case; others ignored).
pub fn mask<'a>(flags: impl IntoIterator<Item = &'a str>) -> i64 {
    flags
        .into_iter()
        .map(|f| FLAGS.iter().find(|(_, name)| f.trim().eq_ignore_ascii_case(name)).map_or(0, |(bit, _)| *bit))
        .fold(0, |a, b| a | b)
}

/// Ledger rows whose state may be sent: the account's ongoing fetch
/// delivered them (or found them here), never an import's row (`gm_msgid`
/// / `gmuid:` / `imp:` keys), with a Message-ID to look the message up by,
/// and neither deleted at the source by "delete at the source too" nor
/// fetched from the account's old server or login.
pub(crate) const SENDABLE: &str = "l.account_id = ?1 AND l.result IN ('lmtp', 'append', 'local')
     AND l.gm_msgid IS NULL AND l.message_key NOT LIKE 'gmuid:%' AND l.message_key NOT LIKE 'imp:%' AND l.message_key NOT LIKE 'hash:%'
     AND (l.mirror_result IS NULL OR l.mirror_result NOT IN ('moved', 'gone', 'stale'))";

/// The SQL of the state here of the ledger row `l`'s message, from its
/// copies outside the folders `?first..` (`n` of them, at least one mark);
/// NULL without a copy.
pub(crate) fn state_sql(first: usize, n: usize) -> String {
    let marks = (first..first + n.max(1)).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
    let bit = |name: &str, bit: i64| format!("MAX(CASE WHEN instr(lower(m.flags), '{}') > 0 THEN {bit} ELSE 0 END)", name.to_lowercase());
    format!(
        "(SELECT {} + {} + {} FROM messages m WHERE m.message_id = l.message_key AND m.folder NOT IN ({marks}))",
        bit("\\Seen", SEEN),
        bit("\\Flagged", FLAGGED),
        bit("\\Answered", ANSWERED),
    )
}

/// The folders here whose copies are not the user's own state of fetched
/// mail: the Sent folders and every folder in the shared namespace (a team
/// mailbox's, also one Rave no longer manages: the namespace's prefix leaves
/// no personal folder by that name). At least one name, maybe empty, for
/// the marks.
pub(crate) fn not_own_folders(conn: &Connection) -> Result<Vec<String>, DbError> {
    let names: Vec<String> = crate::folders::get_all_folders(conn)?
        .into_iter()
        .filter(|f| crate::fetch_accounts::is_sent_folder(&f.name, &f.flags) || crate::shared_mailbox_names::owner_segment(&f.name).is_some())
        .map(|f| f.name)
        .collect();
    Ok(if names.is_empty() { vec![String::new()] } else { names })
}

/// Note the state at the source of a message being fetched (see the module docs).
pub fn note_fetched(conn: &Connection, account_id: i64, message_key: &str, fetched: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE fetch_ledger SET flags_fetched = ?3 WHERE account_id = ?1 AND message_key = ?2",
        params![account_id, message_key, fetched],
    )
    .map(|_| ())
    .context("note fetched flags")
}

/// The option was turned on: the state here of every message of the
/// account becomes its starting point (none for one without a copy here:
/// it starts when it is first seen). Returns the rows set.
pub fn start(conn: &Connection, account_id: i64) -> Result<usize, DbError> {
    let sent = not_own_folders(conn)?;
    let sql = format!("UPDATE fetch_ledger AS l SET flags_sent = {}, flags_dirty = 0 WHERE l.account_id = ?1", state_sql(2, sent.len()));
    let mut args: Vec<&dyn rusqlite::ToSql> = vec![&account_id];
    args.extend(sent.iter().map(|s| s as &dyn rusqlite::ToSql));
    conn.execute(&sql, args.as_slice()).context("start sending flags")
}

/// A fetched message whose state here differs from what was last sent (or
/// that was not looked at yet).
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub ledger_id: i64,
    pub message_key: String,
    pub remote_folder: String,
    pub remote_uid: u32,
    pub uid_validity: u32,
    pub size: u32,
    pub fetched_at: i64,
    /// Its state here now.
    pub here: i64,
    pub sent: Option<i64>,
    pub fetched: Option<i64>,
}

impl Candidate {
    /// The bits to add and to take away at the source, `since` being when
    /// the option was turned on (see the module docs).
    pub fn change(&self, since: i64) -> (i64, i64) {
        match (self.sent, self.fetched) {
            (Some(sent), _) => (self.here & !sent, sent & !self.here & !ANSWERED),
            (None, Some(fetched)) if self.fetched_at >= since => (self.here & !fetched, 0),
            (None, _) => (0, 0),
        }
    }
}

/// Up to `limit` of the account's messages whose state here differs from
/// what was last sent, the newest first. Only rows marked dirty are looked
/// at; those with nothing to send (the same as sent, no copy here, not
/// sendable) are cleared first, in one statement, so a change made
/// meanwhile marks its row again.
pub fn candidates(conn: &Connection, account_id: i64, limit: usize) -> Result<Vec<Candidate>, DbError> {
    let sent = not_own_folders(conn)?;
    {
        let clear = format!(
            "UPDATE fetch_ledger SET flags_dirty = 0 WHERE id IN (
                 SELECT id FROM (SELECT l.id, l.flags_sent, {} AS here, ({SENDABLE}) AS sendable FROM fetch_ledger l WHERE l.account_id = ?1 AND l.flags_dirty = 1)
                 WHERE NOT sendable OR here IS NULL OR here = flags_sent
             )",
            state_sql(2, sent.len())
        );
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![&account_id];
        args.extend(sent.iter().map(|s| s as &dyn rusqlite::ToSql));
        conn.execute(&clear, args.as_slice()).context("flags looked at")?;
    }
    let sql = format!(
        "SELECT id, message_key, remote_folder, remote_uid, uid_validity, size, fetched_at, here, flags_sent, flags_fetched FROM (
             SELECT l.*, {} AS here FROM fetch_ledger l WHERE l.flags_dirty = 1 AND {SENDABLE}
         ) WHERE here IS NOT NULL AND (flags_sent IS NULL OR flags_sent != here)
         ORDER BY id DESC LIMIT ?2",
        state_sql(3, sent.len())
    );
    let limit = limit as i64;
    let mut args: Vec<&dyn rusqlite::ToSql> = vec![&account_id, &limit];
    args.extend(sent.iter().map(|s| s as &dyn rusqlite::ToSql));
    let mut stmt = conn.prepare(&sql).context("flags to send")?;
    let rows = stmt
        .query_map(args.as_slice(), |r| {
            Ok(Candidate {
                ledger_id: r.get(0)?,
                message_key: r.get(1)?,
                remote_folder: r.get(2)?,
                remote_uid: r.get(3)?,
                uid_validity: r.get(4)?,
                size: r.get(5)?,
                fetched_at: r.get(6)?,
                here: r.get(7)?,
                sent: r.get(8)?,
                fetched: r.get(9)?,
            })
        })
        .context("flags to send")?;
    rows.collect::<Result<_, _>>().context("flags to send")
}

/// Note what was sent (or taken as the starting point): (ledger id, state).
pub fn set_sent(conn: &Connection, rows: &[(i64, i64)]) -> Result<(), DbError> {
    if rows.is_empty() {
        return Ok(());
    }
    crate::write_atomic(conn, |tx| {
        let mut st = tx.prepare_cached("UPDATE fetch_ledger SET flags_sent = ?2 WHERE id = ?1").context("flags sent")?;
        for (id, state) in rows {
            st.execute(params![id, state]).context("flags sent")?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch_accounts::{self as fa, AccountFields, LedgerEntry};
    use crate::folders::UpsertFolderParams;
    use crate::messages::UpsertMessageParams;
    use crate::pool::open_test_db;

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
            flags_from_source: None,
        }
    }

    fn folder(conn: &Connection, name: &str, flags: &str) {
        crate::folders::upsert_folder(conn, UpsertFolderParams { name, delimiter: Some("/"), parent: None, flags_csv: flags, is_subscribed: true, total_count: 0, unread_count: 0, uid_validity: 1, highest_modseq: 0 }).unwrap();
    }

    fn message(conn: &Connection, folder: &str, uid: u32, id: &str, flags: &str) {
        crate::messages::upsert_message(conn, folder, uid, UpsertMessageParams { message_id: Some(id), in_reply_to: None, references_header: None, subject: "s", from_address: "bob@example.com", from_name: "Bob", to_json: "[]", cc_json: "[]", date: "", date_epoch: 1, flags_csv: flags, size: 10, has_attachments: false, snippet: "", reaction: None }).unwrap();
    }

    fn row(conn: &Connection, account_id: i64, key: &str, result: &str, at: i64) {
        let e = LedgerEntry { account_id, remote_folder: "INBOX".into(), remote_uid: 1, uid_validity: 1, message_key: key.into(), size: 10, fetched_at: at, result: result.into() };
        fa::ledger_insert(conn, &e).unwrap();
    }

    #[test]
    fn mask_reads_the_three_flags_in_any_case() {
        assert_eq!(mask(["\\Seen", "\\flagged", "$label", "\\Deleted"]), SEEN | FLAGGED);
        assert_eq!(mask(["\\ANSWERED"]), ANSWERED);
        assert_eq!(mask(Vec::<&str>::new()), 0);
    }

    #[test]
    fn the_change_sends_what_differs_and_never_takes_answered_away() {
        let c = |here, sent, fetched, fetched_at| Candidate {
            ledger_id: 1, message_key: "<a@x>".into(), remote_folder: "INBOX".into(), remote_uid: 1, uid_validity: 1, size: 0, fetched_at, here, sent, fetched,
        };
        assert_eq!(c(SEEN | FLAGGED, Some(SEEN), None, 0).change(10), (FLAGGED, 0));
        assert_eq!(c(0, Some(SEEN | FLAGGED), None, 0).change(10), (0, SEEN | FLAGGED));
        assert_eq!(c(0, Some(ANSWERED), None, 0).change(10), (0, 0), "answered stays");
        // Not looked at yet: what was added since the fetch, only for mail fetched since.
        assert_eq!(c(SEEN, None, Some(FLAGGED), 20).change(10), (SEEN, 0), "missing here is not sent");
        assert_eq!(c(SEEN, None, Some(0), 5).change(10), (0, 0), "fetched before it was turned on");
        assert_eq!(c(SEEN, None, None, 20).change(10), (0, 0));
    }

    #[test]
    fn turning_it_on_starts_from_the_state_here_and_only_later_changes_are_candidates() {
        let conn = open_test_db();
        folder(&conn, "INBOX", "");
        folder(&conn, "Sent", "\\Sent");
        folder(&conn, "Archive", "");
        folder(&conn, "shared/team@example.com", "");
        let id = fa::insert_account(&conn, &fields(), b"x", 10).unwrap();
        assert!(!fa::get_account(&conn, id).unwrap().unwrap().flags_to_source, "off by default");
        for (uid, key, flags) in [(1, "<read@x>", "\\Seen"), (2, "<new@x>", ""), (3, "<two@x>", "")] {
            row(&conn, id, key, "lmtp", 5);
            message(&conn, "INBOX", uid, key, flags);
        }
        // Read in Sent only (a copy of mail sent to oneself): not read here.
        message(&conn, "Sent", 1, "<new@x>", "\\Seen");
        // Read in a team mailbox that got the same mail: the team's, not
        // read here.
        message(&conn, "shared/team@example.com", 1, "<new@x>", "\\Seen");
        // Read in the archive: read here.
        message(&conn, "Archive", 1, "<two@x>", "\\Seen,\\Flagged");
        // Without a copy here, and an import's row.
        row(&conn, id, "<gone@x>", "lmtp", 5);
        row(&conn, id, "<imp@x>", "import", 5);
        message(&conn, "INBOX", 50, "<imp@x>", "\\Seen");

        let on = AccountFields { flags_to_source: Some(true), ..fields() };
        assert!(fa::update_account(&conn, id, &on, None, 100).unwrap());
        let a = fa::get_account(&conn, id).unwrap().unwrap();
        assert_eq!((a.flags_to_source, a.flags_since), (true, Some(100)));
        assert!(candidates(&conn, id, 10).unwrap().is_empty(), "nothing from before");
        let sent: Vec<(String, Option<i64>)> = conn
            .prepare("SELECT message_key, flags_sent FROM fetch_ledger ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            sent,
            vec![
                ("<read@x>".into(), Some(SEEN)),
                ("<new@x>".into(), Some(0)),
                ("<two@x>".into(), Some(SEEN | FLAGGED)),
                ("<gone@x>".into(), None),
                ("<imp@x>".into(), Some(SEEN)),
            ]
        );

        // Saving again keeps the start; a change here is a candidate.
        assert!(fa::update_account(&conn, id, &AccountFields { flags_to_source: None, ..fields() }, None, 200).unwrap());
        assert_eq!(fa::get_account(&conn, id).unwrap().unwrap().flags_since, Some(100));
        crate::messages::update_message_flags(&conn, "INBOX", 2, "\\Flagged").unwrap();
        let c = candidates(&conn, id, 10).unwrap();
        assert_eq!(c.iter().map(|c| (c.message_key.as_str(), c.here, c.sent)).collect::<Vec<_>>(), vec![("<new@x>", FLAGGED, Some(0))]);
        assert_eq!(c[0].change(100), (FLAGGED, 0));
        set_sent(&conn, &[(c[0].ledger_id, FLAGGED)]).unwrap();
        assert!(candidates(&conn, id, 10).unwrap().is_empty());

        // Off: the time goes; on again starts over.
        assert!(fa::update_account(&conn, id, &AccountFields { flags_to_source: Some(false), ..fields() }, None, 300).unwrap());
        assert_eq!(fa::get_account(&conn, id).unwrap().unwrap().flags_since, None);
        crate::messages::update_message_flags(&conn, "INBOX", 1, "").unwrap();
        assert!(fa::update_account(&conn, id, &on, None, 400).unwrap());
        assert_eq!(fa::get_account(&conn, id).unwrap().unwrap().flags_since, Some(400));
        assert!(candidates(&conn, id, 10).unwrap().is_empty(), "marked unread while it was off: not sent");
    }

    /// The ledger rows marked dirty: (key, dirty).
    fn dirty(conn: &Connection) -> Vec<(String, bool)> {
        conn.prepare("SELECT message_key, flags_dirty FROM fetch_ledger ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn only_rows_whose_message_changed_here_are_looked_at() {
        let conn = open_test_db();
        folder(&conn, "INBOX", "");
        folder(&conn, "Archive", "");
        let on = AccountFields { flags_to_source: Some(true), ..fields() };
        let id = fa::insert_account(&conn, &on, b"x", 10).unwrap();
        for (uid, key) in [(1, "<a@x>"), (2, "<b@x>")] {
            row(&conn, id, key, "lmtp", 20);
            message(&conn, "INBOX", uid, key, "");
        }
        set_sent(&conn, &[(1, 0), (2, 0)]).unwrap();
        // Looked at once: nothing to send, both cleared.
        assert!(candidates(&conn, id, 10).unwrap().is_empty());
        assert_eq!(dirty(&conn), vec![("<a@x>".into(), false), ("<b@x>".into(), false)]);
        // A flag here marks its row only; the next run sends it.
        crate::messages::update_message_flags(&conn, "INBOX", 2, "\\Seen").unwrap();
        assert_eq!(dirty(&conn), vec![("<a@x>".into(), false), ("<b@x>".into(), true)]);
        let c = candidates(&conn, id, 10).unwrap();
        assert_eq!(c.iter().map(|c| c.message_key.as_str()).collect::<Vec<_>>(), vec!["<b@x>"]);
        set_sent(&conn, &[(c[0].ledger_id, SEEN)]).unwrap();
        assert!(candidates(&conn, id, 10).unwrap().is_empty());
        assert_eq!(dirty(&conn)[1], ("<b@x>".into(), false));
        // A copy elsewhere read (or removed again) marks it too.
        message(&conn, "Archive", 1, "<a@x>", "\\Flagged");
        assert_eq!(candidates(&conn, id, 10).unwrap()[0].here, FLAGGED);
        set_sent(&conn, &[(1, FLAGGED)]).unwrap();
        conn.execute("DELETE FROM messages WHERE folder = 'Archive'", []).unwrap();
        assert_eq!(candidates(&conn, id, 10).unwrap()[0].here, 0);
    }

    #[test]
    fn a_pending_row_settled_after_its_copy_was_cached_is_looked_at() {
        let conn = open_test_db();
        folder(&conn, "INBOX", "");
        let on = AccountFields { flags_to_source: Some(true), ..fields() };
        let id = fa::insert_account(&conn, &on, b"x", 10).unwrap();
        row(&conn, id, "<p@x>", fa::PENDING, 20);
        message(&conn, "INBOX", 1, "<p@x>", "\\Seen");
        // A run while it is pending passes it over and clears the mark.
        assert!(candidates(&conn, id, 10).unwrap().is_empty());
        assert_eq!(dirty(&conn), vec![("<p@x>".into(), false)]);
        let e = LedgerEntry { account_id: id, remote_folder: "INBOX".into(), remote_uid: 1, uid_validity: 1, message_key: "<p@x>".into(), size: 10, fetched_at: 30, result: "lmtp".into() };
        assert!(fa::ledger_record(&conn, &e).unwrap());
        assert_eq!(dirty(&conn), vec![("<p@x>".into(), true)]);
        assert_eq!(candidates(&conn, id, 10).unwrap()[0].here, SEEN);
    }

    #[test]
    fn mail_first_seen_is_a_candidate_and_the_old_server_is_not() {
        let conn = open_test_db();
        folder(&conn, "INBOX", "");
        let on = AccountFields { flags_to_source: Some(true), ..fields() };
        let id = fa::insert_account(&conn, &on, b"x", 10).unwrap();
        assert_eq!(fa::get_account(&conn, id).unwrap().unwrap().flags_since, Some(10));
        row(&conn, id, "<a@x>", "append", 20);
        note_fetched(&conn, id, "<a@x>", 0).unwrap();
        assert!(candidates(&conn, id, 10).unwrap().is_empty(), "not here yet");
        message(&conn, "INBOX", 1, "<a@x>", "\\Seen");
        let c = candidates(&conn, id, 10).unwrap();
        assert_eq!((c[0].sent, c[0].fetched, c[0].change(10)), (None, Some(0), (SEEN, 0)));
        // Pointed at another server: its rows are settled as stale.
        let moved = AccountFields { host: "imap.example.net".into(), ..on };
        assert!(fa::update_account(&conn, id, &moved, None, 30).unwrap());
        assert!(candidates(&conn, id, 10).unwrap().is_empty());
    }
}
