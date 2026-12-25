//! Sync tokens from a change log in the user's database (V164), so a token
//! outlives a restart.
//!
//! - **The log** (`carddav_changes`): one row per card of an address book,
//!   its last change: the ETag it has, or none once removed, and the change
//!   number (`seq`) it got. A book's numbers (`carddav_sync.seq`) only grow.
//! - **Recording**: Rave's contacts change in many places (the contact form,
//!   account syncs, merges, AI agents), so the log is not written there: the
//!   book's cards as served are compared with the log whenever a client asks
//!   for its state (PROPFIND of a book, sync-collection), and what differs
//!   gets the next numbers ([`record`]). Nothing differs: nothing is written.
//! - **Tokens** name the book, its log's `epoch` and a change number. A token
//!   gives the cards whose row has a later number: the changed ones with
//!   their data, the removed ones as 404. One the log no longer answers
//!   (removals before it pruned, another log's epoch, a number not handed
//!   out) gets `DAV:valid-sync-token` and the client syncs again from the
//!   start (RFC 6578 §3.2), comparing ETags, so it fetches only what differs.
//! - **Bounded**: a book's rows are its cards plus removals, and removals are
//!   pruned ([`prune`]: older than [`REMOVAL_DAYS`], beyond the newest
//!   [`MAX_REMOVALS`]); `floor` is the oldest number a token may still name.
//!   A book that is gone loses its log ([`forget_others`]).
//!
//! The collection's `getctag` is its epoch and last number ([`Pos::tag`]).

use std::collections::{BTreeMap, HashMap};

use rusqlite::{params, Connection, OptionalExtension};

/// A book's state: each card's ETag by name.
pub type State = BTreeMap<String, String>;

/// What sync tokens start with (then `<collection>/<epoch>-<seq>`).
pub const TOKEN_PREFIX: &str = "https://rave/carddav-sync/";
/// Removals kept per address book.
pub const MAX_REMOVALS: usize = 1000;
/// Removals older than this are pruned.
pub const REMOVAL_DAYS: i64 = 90;

/// Where a book's log stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pos {
    pub epoch: String,
    /// The last change number handed out.
    pub seq: i64,
    /// The oldest change number a token may name.
    pub floor: i64,
}

impl Pos {
    /// The collection's `getctag`.
    pub fn tag(&self) -> String {
        format!("{}-{}", self.epoch, self.seq)
    }

    /// Whether a token's epoch and number are this log's to answer.
    pub fn answers(&self, epoch: &str, seq: i64) -> bool {
        epoch == self.epoch && (self.floor..=self.seq).contains(&seq)
    }
}

/// A card's last change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    /// `None`: removed.
    pub etag: Option<String>,
    pub seq: i64,
}

/// The token of change number `seq` of collection `coll`'s log.
pub fn token(coll: &str, epoch: &str, seq: i64) -> String {
    format!("{TOKEN_PREFIX}{coll}/{epoch}-{seq}")
}

/// The epoch and number in a token of collection `coll` (`None`: not one of its tokens).
pub fn parse_token<'a>(token: &'a str, coll: &str) -> Option<(&'a str, i64)> {
    let (c, rest) = token.strip_prefix(TOKEN_PREFIX)?.rsplit_once('/')?;
    let (epoch, seq) = rest.split_once('-')?;
    let ok = c == coll && (1..=32).contains(&epoch.len()) && epoch.bytes().all(|b| b.is_ascii_hexdigit()) && seq.bytes().all(|b| b.is_ascii_digit());
    if !ok {
        return None;
    }
    Some((epoch, seq.parse::<i64>().ok()?))
}

fn pos(c: &Connection, coll: &str) -> Result<Option<Pos>, String> {
    c.query_row("SELECT epoch, seq, floor FROM carddav_sync WHERE coll = ?1", [coll], |r| Ok(Pos { epoch: r.get(0)?, seq: r.get(1)?, floor: r.get(2)? }))
        .optional()
        .map_err(|e| e.to_string())
}

/// Each card's name and ETag as the log has them (removed: `None`).
fn logged(c: &Connection, coll: &str) -> Result<HashMap<String, Option<String>>, String> {
    let mut st = c.prepare_cached("SELECT name, etag FROM carddav_changes WHERE coll = ?1").map_err(|e| e.to_string())?;
    st.query_map([coll], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

/// Whether the log of a book holds `state` exactly.
fn holds(log: &HashMap<String, Option<String>>, state: &State) -> bool {
    let live = log.values().filter(|e| e.is_some()).count();
    live == state.len() && state.iter().all(|(n, e)| log.get(n).is_some_and(|l| l.as_deref() == Some(e.as_str())))
}

/// Where the log of `coll` stands when it holds `state` already (`None`:
/// it must be [`record`]ed). Only reads.
pub fn current(c: &Connection, coll: &str, state: &State) -> Result<Option<Pos>, String> {
    let Some(p) = pos(c, coll)? else { return Ok(None) };
    Ok(holds(&logged(c, coll)?, state).then_some(p))
}

/// A new log's epoch: the time it started, in hex.
fn new_epoch() -> String {
    format!("{:x}", chrono::Utc::now().timestamp_micros())
}

/// Bring the log of `coll` up to `state`: each card added or changed and
/// each one gone gets the next number (in name order), then removals are
/// pruned. Run in a write transaction, with `state` read in it.
pub fn record(c: &Connection, coll: &str, state: &State, now: i64) -> Result<Pos, String> {
    c.execute("INSERT OR IGNORE INTO carddav_sync (coll, epoch) VALUES (?1, ?2)", params![coll, new_epoch()]).map_err(|e| e.to_string())?;
    let mut p = pos(c, coll)?.ok_or("the sync log is missing")?;
    let log = logged(c, coll)?;
    let mut seq = p.seq;
    {
        let mut put = c
            .prepare_cached(
                "INSERT INTO carddav_changes (coll, name, etag, seq, changed_at) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (coll, name) DO UPDATE SET etag = excluded.etag, seq = excluded.seq, changed_at = excluded.changed_at",
            )
            .map_err(|e| e.to_string())?;
        for (name, etag) in state {
            if log.get(name).is_some_and(|l| l.as_deref() == Some(etag.as_str())) {
                continue;
            }
            seq += 1;
            put.execute(params![coll, name, etag, seq, now]).map_err(|e| e.to_string())?;
        }
        let mut gone: Vec<&String> = log.iter().filter(|(n, e)| e.is_some() && !state.contains_key(*n)).map(|(n, _)| n).collect();
        gone.sort();
        for name in gone {
            seq += 1;
            put.execute(params![coll, name, Option::<String>::None, seq, now]).map_err(|e| e.to_string())?;
        }
    }
    if seq != p.seq {
        c.execute("UPDATE carddav_sync SET seq = ?2 WHERE coll = ?1", params![coll, seq]).map_err(|e| e.to_string())?;
        p.seq = seq;
        p.floor = prune(c, coll, MAX_REMOVALS, now - REMOVAL_DAYS * 86_400)?;
    }
    Ok(p)
}

/// Prune the removals of `coll`'s log older than `before` (unix seconds)
/// and those beyond the newest `keep`: a token from before the newest one
/// pruned is no longer answered. Returns the floor.
pub fn prune(c: &Connection, coll: &str, keep: usize, before: i64) -> Result<i64, String> {
    let keep = i64::try_from(keep).unwrap_or(i64::MAX);
    let cut: Option<i64> = c
        .query_row(
            "SELECT MAX(seq) FROM carddav_changes WHERE coll = ?1 AND etag IS NULL
               AND (changed_at < ?2 OR seq NOT IN (SELECT seq FROM carddav_changes WHERE coll = ?1 AND etag IS NULL ORDER BY seq DESC LIMIT ?3))",
            params![coll, before, keep],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if let Some(cut) = cut {
        c.execute("DELETE FROM carddav_changes WHERE coll = ?1 AND etag IS NULL AND seq <= ?2", params![coll, cut]).map_err(|e| e.to_string())?;
        c.execute("UPDATE carddav_sync SET floor = MAX(floor, ?2) WHERE coll = ?1", params![coll, cut]).map_err(|e| e.to_string())?;
    }
    Ok(pos(c, coll)?.map_or(0, |p| p.floor))
}

/// The changes of `coll`'s log after number `after` up to `upto`, oldest first.
pub fn since(c: &Connection, coll: &str, after: i64, upto: i64) -> Result<Vec<Change>, String> {
    let mut st = c
        .prepare_cached("SELECT name, etag, seq FROM carddav_changes WHERE coll = ?1 AND seq > ?2 AND seq <= ?3 ORDER BY seq")
        .map_err(|e| e.to_string())?;
    st.query_map(params![coll, after, upto], |r| Ok(Change { name: r.get(0)?, etag: r.get(1)?, seq: r.get(2)? }))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

/// Forget the logs of books not in `colls` (gone, or switched off): a
/// token of theirs is refused if they come back. Writes only when there is
/// one to forget.
pub fn forget_others(c: &Connection, colls: &[String]) -> Result<(), String> {
    let mut st = c.prepare("SELECT coll FROM carddav_sync").map_err(|e| e.to_string())?;
    let have: Vec<String> = st.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    for coll in have.iter().filter(|h| !colls.contains(h)) {
        c.execute("DELETE FROM carddav_sync WHERE coll = ?1", [coll]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(pairs: &[(&str, &str)]) -> State {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn names(changes: &[Change]) -> Vec<(String, bool)> {
        changes.iter().map(|c| (c.name.clone(), c.etag.is_some())).collect()
    }

    #[test]
    fn tokens_name_a_book_an_epoch_and_a_number() {
        let t = token("contacts", "5f3a", 12);
        assert_eq!(parse_token(&t, "contacts"), Some(("5f3a", 12)));
        assert_eq!(parse_token(&t, "book-1"), None);
        for bad in ["https://rave/sync/contacts/5f3a-1", "https://rave/carddav-sync/contacts/000000000000000000000000", "https://rave/carddav-sync/contacts/zz-1", "https://rave/carddav-sync/contacts/5f3a--1"] {
            assert_eq!(parse_token(bad, "contacts"), None, "{bad}");
        }
        let p = Pos { epoch: "5f3a".into(), seq: 9, floor: 3 };
        assert!(p.answers("5f3a", 3) && p.answers("5f3a", 9) && !p.answers("5f3a", 2) && !p.answers("5f3a", 10) && !p.answers("5f3b", 5));
    }

    #[test]
    fn the_log_records_changes_and_removals_and_prunes_them() {
        let c = crate::db::pool::open_test_db();
        let s1 = st(&[("a.vcf", "1"), ("b.vcf", "2")]);
        assert_eq!(current(&c, "contacts", &s1).unwrap(), None, "no log yet");
        let p1 = record(&c, "contacts", &s1, 1000).unwrap();
        assert_eq!((p1.seq, p1.floor), (2, 0));
        assert_eq!(current(&c, "contacts", &s1).unwrap(), Some(p1.clone()), "nothing to write");
        assert_eq!(record(&c, "contacts", &s1, 1001).unwrap(), p1, "the same state: the same number");
        // b changed, c added, a removed.
        let s2 = st(&[("b.vcf", "3"), ("c.vcf", "1")]);
        assert_eq!(current(&c, "contacts", &s2).unwrap(), None);
        let p2 = record(&c, "contacts", &s2, 1002).unwrap();
        assert_eq!(p2.seq, 5);
        assert_eq!(names(&since(&c, "contacts", p1.seq, p2.seq).unwrap()), vec![("b.vcf".into(), true), ("c.vcf".into(), true), ("a.vcf".into(), false)]);
        assert_eq!(names(&since(&c, "contacts", 0, p2.seq).unwrap()).len(), 3, "a card's last change only");
        // Another book's log is its own.
        assert_eq!(record(&c, "book-1", &s1, 1000).unwrap().seq, 2);
        // Pruned: the removal goes, and the floor rises past it.
        assert_eq!(prune(&c, "contacts", 1, 0).unwrap(), 0, "within both limits");
        assert_eq!(prune(&c, "contacts", 0, 0).unwrap(), 5);
        assert_eq!(names(&since(&c, "contacts", 0, 5).unwrap()), vec![("b.vcf".into(), true), ("c.vcf".into(), true)]);
        assert_eq!(prune(&c, "contacts", 10, 2000).unwrap(), 5, "nothing more to prune");
        // Books gone lose their logs.
        forget_others(&c, &["contacts".to_string()]).unwrap();
        assert!(pos(&c, "book-1").unwrap().is_none() && pos(&c, "contacts").unwrap().is_some());
        let left: i64 = c.query_row("SELECT COUNT(*) FROM carddav_changes WHERE coll = 'book-1'", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }
}
