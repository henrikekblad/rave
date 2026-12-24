//! Split inbox (inbox tabs, #50): Gmail's five categories, Primary,
//! Promotions, Social, Updates and Forums.
//!
//! Every message gets one category (`messages.category`, V162) when the sync
//! stores it, from a few header fields (`signals`, kept in
//! `messages.mail_signals`) and the user's own data (contacts, people written
//! to, sender rules), by the rules in `classify`. Nothing leaves the server:
//! no DNS lookups, no lists fetched, no telemetry.
//!
//! Which categories have a tab of their own is a setting (Settings → Reading,
//! `display.inbox_tabs`); Primary always has one, and a category without a tab
//! is shown under Primary, as in Gmail. Rows never change with that choice:
//! a tab is `category = ?`, Primary `category NOT IN (the tabs shown)`
//! (`db::messages::CategoryFilter`), both walks of an index in list order.
//! The split inbox is off by default (`display.split_inbox`); while it is off
//! new mail is still classified (it costs nothing at sync), but older mail is
//! not read again (the backfill runs only while it is on).
//!
//! Tabs are shown in the inbox and in the folders connected accounts deliver
//! into (`fetch::source::source_folders`), the folders the backfill covers.
//!
//! "Move to tab" teaches the sender (`sender_tabs`): the sender's mail in
//! those folders follows at once, and later mail is classified by the rule.
//! "Only this message" marks the one message (`messages.category_manual`).

pub mod classify;
pub mod signals;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub use classify::{MessageFacts, SenderFacts};
pub use signals::HeaderSignals;

/// A message's category, and the inbox tab it belongs to (Gmail's five).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub enum Category {
    Primary,
    Promotions,
    Social,
    Updates,
    Forums,
}

impl Category {
    /// All five, in tab order.
    pub const ALL: [Category; 5] = [Category::Primary, Category::Promotions, Category::Social, Category::Updates, Category::Forums];
    /// The categories that can have a tab of their own (Primary always has).
    pub const TABS: [Category; 4] = [Category::Promotions, Category::Social, Category::Updates, Category::Forums];

    /// The value stored in `messages.category`.
    pub fn code(self) -> i64 {
        match self {
            Category::Primary => 0,
            Category::Promotions => 1,
            Category::Social => 2,
            Category::Updates => 3,
            Category::Forums => 4,
        }
    }

    pub fn from_code(code: i64) -> Option<Category> {
        Category::ALL.into_iter().find(|c| c.code() == code)
    }

    /// The name used in the API, the URL and the settings.
    pub fn name(self) -> &'static str {
        match self {
            Category::Primary => "primary",
            Category::Promotions => "promotions",
            Category::Social => "social",
            Category::Updates => "updates",
            Category::Forums => "forums",
        }
    }

    pub fn parse(name: &str) -> Option<Category> {
        Category::ALL.into_iter().find(|c| c.name().eq_ignore_ascii_case(name.trim()))
    }
}

// ---------------------------------------------------------------------------
// What the user's data says about senders
// ---------------------------------------------------------------------------

/// Databases whose known addresses are kept, at most.
const CACHED_DBS: usize = 256;

type KnownCache = HashMap<String, (i64, Arc<HashSet<String>>, u64)>;
static KNOWN: LazyLock<Mutex<(KnownCache, u64)>> = LazyLock::new(|| Mutex::new((HashMap::new(), 0)));

/// The addresses of the user's contacts and of the people they wrote to,
/// lower case. Read again only when those change (the triggers of
/// `sender_trust_version`, V134), not for every batch the sync stores.
pub fn known_addresses(conn: &Connection) -> Result<Arc<HashSet<String>>, String> {
    let (db, n): (String, i64) = conn
        .query_row("SELECT db, n FROM sender_trust_version WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?;
    {
        let mut guard = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let (map, clock) = &mut *guard;
        *clock += 1;
        if let Some(entry) = map.get_mut(&db).filter(|e| e.0 == n) {
            entry.2 = *clock;
            return Ok(Arc::clone(&entry.1));
        }
    }
    let mut set = HashSet::new();
    for sql in [
        "SELECT email FROM known_addresses WHERE last_sent > 0",
        "SELECT email FROM contacts WHERE email != ''",
        "SELECT CASE WHEN j.type = 'text' THEN j.value ELSE j.value->>'value' END FROM contacts, json_each(CASE WHEN json_valid(contacts.emails) THEN contacts.emails ELSE '[]' END) j",
    ] {
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| r.get::<_, Option<String>>(0)).map_err(|e| e.to_string())?;
        for row in rows {
            if let Some(a) = row.map_err(|e| e.to_string())? {
                let a = a.trim().to_ascii_lowercase();
                if a.contains('@') {
                    set.insert(a);
                }
            }
        }
    }
    let known = Arc::new(set);
    let mut guard = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let (map, clock) = &mut *guard;
    *clock += 1;
    if map.len() >= CACHED_DBS
        && !map.contains_key(&db)
        && let Some(oldest) = map.iter().min_by_key(|(_, e)| e.2).map(|(k, _)| k.clone())
    {
        map.remove(&oldest);
    }
    map.insert(db, (n, Arc::clone(&known), *clock));
    Ok(known)
}

/// What classifying needs from the user's database: known addresses (with
/// the user's own identities) and the sender rules.
pub fn sender_facts(conn: &Connection) -> Result<SenderFacts, String> {
    let mut known = known_addresses(conn)?;
    let own: Vec<String> = crate::db::identities::list_identities(conn)?
        .into_iter()
        .map(|i| i.email.trim().to_ascii_lowercase())
        .filter(|a| !a.is_empty() && !known.contains(a))
        .collect();
    if !own.is_empty() {
        let mut with_own = (*known).clone();
        with_own.extend(own);
        known = Arc::new(with_own);
    }
    Ok(SenderFacts { known, rules: sender_rules(conn)? })
}

/// The sender rules: address → category.
pub fn sender_rules(conn: &Connection) -> Result<HashMap<String, Category>, String> {
    let mut stmt = conn.prepare_cached("SELECT sender, category FROM sender_tabs").map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(|e| e.to_string())?;
    let mut rules = HashMap::new();
    for row in rows {
        let (sender, code) = row.map_err(|e| e.to_string())?;
        if let Some(c) = Category::from_code(code) {
            rules.insert(sender, c);
        }
    }
    Ok(rules)
}

/// Whether In-Reply-To or the last References entry names mail the user
/// sent to `from`: a copy in Sent or Drafts with that Message-ID whose To or
/// Cc has the sender's address. Both headers are the sender's to write, so
/// naming a sent message is not enough: bulk mail could quote any Message-ID
/// it saw. Only someone the user wrote to can answer it.
pub fn reply_to_user(conn: &Connection, from: &str, in_reply_to: Option<&str>, references: Option<&str>) -> Result<bool, String> {
    let from = from.trim().trim_matches(['<', '>']).to_ascii_lowercase();
    if !from.contains('@') {
        return Ok(false);
    }
    let last_ref = references.and_then(|r| r.split_whitespace().last());
    let mut ids: Vec<&str> = Vec::with_capacity(2);
    for id in [in_reply_to.and_then(|v| v.split_whitespace().next()), last_ref].into_iter().flatten() {
        let id = id.trim().trim_start_matches('<').trim_end_matches('>');
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    let mut stmt = conn
        .prepare_cached(
            "SELECT m.folder, COALESCE(f.flags, ''), m.to_addresses, m.cc_addresses
             FROM messages m LEFT JOIN folders f ON f.name = m.folder
             WHERE m.message_id IN (?1, ?2) LIMIT 50",
        )
        .map_err(|e| e.to_string())?;
    for id in ids {
        let rows = stmt
            .query_map(params![format!("<{id}>"), id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (folder, flags, to, cc) = row.map_err(|e| e.to_string())?;
            if crate::sender_trust::sent_or_drafts(&folder, &flags) && (addressed_to(&to, &from) || addressed_to(&cc, &from)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Whether a stored To or Cc list (JSON, `EmailAddress`es) has `address`
/// (lower case).
fn addressed_to(list: &str, address: &str) -> bool {
    serde_json::from_str::<Vec<crate::imap::types::EmailAddress>>(list)
        .is_ok_and(|list| list.iter().any(|a| a.address.trim().trim_matches(['<', '>']).eq_ignore_ascii_case(address)))
}

/// A message's category and what to store with it.
pub fn category_of(conn: &Connection, facts: &SenderFacts, from_address: &str, bits: i64, fetched: bool, in_reply_to: Option<&str>, references: Option<&str>) -> Result<Category, String> {
    let reply = reply_to_user(conn, from_address, in_reply_to, references)?;
    Ok(classify::classify(&MessageFacts { from_address, signals: bits, fetched, reply_to_user: reply }, facts))
}

/// Store a message's header facts and the category they give (a row the
/// sync just stored, or the backfill read). A message the user put in its
/// tab themselves keeps its category; its facts are stored all the same.
pub fn store(conn: &Connection, folder: &str, uid: u32, signals: &HeaderSignals, category: Category) -> Result<(), String> {
    conn.prepare_cached(
        "UPDATE messages SET mail_signals = ?1, category = CASE WHEN category_manual = 0 THEN ?2 ELSE category END, list_id = ?3
         WHERE folder = ?4 AND uid = ?5",
    )
        .and_then(|mut stmt| stmt.execute(params![signals.bits, category.code(), signals.list_id, folder, uid]))
        .map_err(|e| format!("Failed to store the message's category: {e}"))?;
    Ok(())
}

/// Classify a message the sync just stored from its fetched header (`source`:
/// the account it was put under, `fetch::source`). Nothing happens when the
/// header fields were not fetched: the backfill reads them later.
pub fn store_for_header(conn: &Connection, facts: &SenderFacts, folder: &str, header: &crate::imap::types::ImapMessageHeader, source: Option<&str>) -> Result<(), String> {
    let Some(signals) = &header.signals else { return Ok(()) };
    let from = header.from.first().map(|a| a.address.as_str()).unwrap_or("");
    let fetched = source.is_some_and(|s| !s.is_empty());
    let category = category_of(conn, facts, from, signals.bits, fetched, header.in_reply_to.as_deref(), header.references.as_deref())?;
    store(conn, folder, header.uid, signals, category)
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

/// Whether the split inbox is on, and the categories with a tab of their own
/// (in tab order; Primary is not listed, it always has one).
pub fn settings(conn: &Connection) -> Result<(bool, Vec<Category>), String> {
    Ok((crate::db::display_preferences::split_inbox(conn)?, crate::db::display_preferences::inbox_tabs(conn)?))
}

/// The folders tabs are shown in: the inbox and the folders accounts
/// deliver into.
pub fn tab_folders(conn: &Connection) -> Result<Vec<String>, String> {
    crate::fetch::source::source_folders(conn)
}

/// The category filter of a list: `tab` of `folder` while the split inbox is
/// on there; None (the whole folder) otherwise, or without a tab. Primary is
/// every category without a tab of its own.
pub fn list_filter(conn: &Connection, folder: &str, tab: Option<Category>) -> Result<Option<crate::db::messages::CategoryFilter>, String> {
    use crate::db::messages::CategoryFilter;
    let Some(tab) = tab else { return Ok(None) };
    let (on, shown) = settings(conn)?;
    if !on || !tab_folders(conn)?.iter().any(|f| f == folder) {
        return Ok(None);
    }
    Ok(match tab {
        Category::Primary if shown.is_empty() => None,
        Category::Primary => Some(CategoryFilter::AnyOf(Category::ALL.iter().filter(|c| !shown.contains(c)).map(|c| c.code()).collect())),
        c => Some(CategoryFilter::Only(c.code())),
    })
}

// ---------------------------------------------------------------------------
// Counts
// ---------------------------------------------------------------------------

/// Unread messages of `folder` per category (of one account's mail with
/// `source`), and how many of its messages were not classified yet. The
/// unread ones from V074's partial index of unread messages (as
/// `unread_by_source`), the rest from V162's partial index (the inbox's).
pub fn unread_by_category(conn: &Connection, folder: &str, source: Option<&str>) -> Result<(HashMap<Category, u32>, u32), String> {
    let mut args: Vec<rusqlite::types::Value> = vec![folder.to_string().into()];
    let sql = match source {
        Some(s) => {
            args.push(s.to_string().into());
            "SELECT category, COUNT(*) FROM messages INDEXED BY idx_messages_folder_unread_date WHERE folder = ?1 AND flags NOT LIKE '%\\Seen%' AND fetched_from = ?2 GROUP BY category"
        }
        None => "SELECT category, COUNT(*) FROM messages INDEXED BY idx_messages_folder_unread_date WHERE folder = ?1 AND flags NOT LIKE '%\\Seen%' GROUP BY category",
    };
    let mut stmt = conn.prepare_cached(sql).map_err(|e| format!("Failed to prepare tab counts: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u32>(1)?)))
        .map_err(|e| format!("Failed to query tab counts: {e}"))?;
    let mut unread = HashMap::new();
    for row in rows {
        let (code, n) = row.map_err(|e| format!("Failed to read a tab count: {e}"))?;
        *unread.entry(Category::from_code(code).unwrap_or(Category::Primary)).or_insert(0) += n;
    }
    let unclassified = conn
        .prepare_cached(&format!("SELECT COUNT(*) FROM messages WHERE {}", unclassified_in(folder)))
        .and_then(|mut stmt| stmt.query_row([folder], |r| r.get(0)))
        .map_err(|e| format!("Failed to count unclassified mail: {e}"))?;
    Ok((unread, unclassified))
}

// ---------------------------------------------------------------------------
// Backfill
// ---------------------------------------------------------------------------

/// A message the backfill classifies: what the category needs from its row.
#[derive(Debug, Clone, PartialEq)]
pub struct Unclassified {
    pub uid: u32,
    pub raw_headers: Option<String>,
}

/// The condition for `folder`'s (`?1`) messages whose headers were not read
/// yet. V162's partial index has only the inbox's, and SQLite uses it only
/// when the query names the inbox as its condition does: literally.
fn unclassified_in(folder: &str) -> &'static str {
    if folder == crate::fetch::source::BACKFILL_FOLDER {
        "folder = ?1 AND folder = 'INBOX' AND mail_signals IS NULL"
    } else {
        "folder = ?1 AND mail_signals IS NULL"
    }
}

/// Up to `limit` messages of `folder` below uid `before` whose headers were
/// not read yet, newest first: the backfill's next batch.
pub fn unclassified_batch(conn: &Connection, folder: &str, before: u32, limit: u32) -> Result<Vec<Unclassified>, String> {
    let mut stmt = conn
        .prepare_cached(&format!(
            "SELECT uid, raw_headers FROM messages
             WHERE {} AND uid < ?2
             ORDER BY uid DESC LIMIT ?3",
            unclassified_in(folder)
        ))
        .map_err(|e| format!("Failed to prepare the category backfill: {e}"))?;
    let rows = stmt
        .query_map(params![folder, i64::from(before), limit], |r| Ok(Unclassified { uid: r.get(0)?, raw_headers: r.get(1)? }))
        .map_err(|e| format!("Failed to query the category backfill: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| format!("Failed to read a category backfill row: {e}"))
}

/// Classify and store what the backfill read, in one transaction. Only rows
/// still unclassified change (a sync or a move may have got there first).
/// The sender rules are read inside it, so a "Move to tab" committed while
/// the headers were being fetched is not overwritten by the rules before it.
/// Returns how many changed.
pub fn store_backfill(conn: &Connection, folder: &str, found: &[(u32, HeaderSignals)]) -> Result<usize, String> {
    crate::db::write_atomic(conn, |conn| {
        let facts = sender_facts(conn)?;
        let mut changed = 0;
        let mut read = conn
            .prepare_cached(
                "SELECT from_address, in_reply_to, references_header, COALESCE(fetched_from, '') != '' FROM messages
                 WHERE folder = ?1 AND uid = ?2 AND mail_signals IS NULL",
            )
            .map_err(|e| e.to_string())?;
        for (uid, signals) in found {
            let row = read
                .query_row(params![folder, uid], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, bool>(3)?))
                })
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((from, irt, refs, fetched)) = row else { continue };
            let category = category_of(conn, &facts, &from, signals.bits, fetched, irt.as_deref(), refs.as_deref())?;
            store(conn, folder, *uid, signals, category)?;
            changed += 1;
        }
        Ok(changed)
    })
}

// ---------------------------------------------------------------------------
// Move to tab, Undo
// ---------------------------------------------------------------------------

/// What a move changed, to put back with [`undo`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MoveUndo {
    /// Sender rules before (None: there was none).
    pub rules: Vec<RuleBefore>,
    /// The moved messages before.
    pub messages: Vec<MessageBefore>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleBefore {
    pub sender: String,
    pub category: Option<Category>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageBefore {
    pub folder: String,
    pub uid: u32,
    pub category: Category,
    /// It was put in its tab on its own ("Only this message").
    pub manual: bool,
}

/// The longest sender address a rule is made for.
const MAX_SENDER: usize = 320;

fn rule_key(address: &str) -> Option<String> {
    let a = address.trim().trim_matches(['<', '>']).to_ascii_lowercase();
    (a.contains('@') && a.len() <= MAX_SENDER).then_some(a)
}

/// The most senders one move teaches, and one undo puts back. A move is one
/// transaction holding the write lock: past this the user is asked to move
/// fewer messages at a time (`routes::inbox_tabs` answers 400).
pub const MAX_SENDERS: usize = 500;

/// Why a [`move_to`] did nothing.
#[derive(Debug, PartialEq)]
pub enum MoveError {
    /// The messages have more senders than [`MAX_SENDERS`] (how many).
    TooManySenders(usize),
    Db(String),
}

impl From<String> for MoveError {
    fn from(e: String) -> Self {
        MoveError::Db(e)
    }
}

/// `?, ?, …` for `n` values.
fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

/// Put `messages` ((folder, uid)) in `category`. With `only_message` just
/// them (marked as the user's choice); otherwise their senders learn it
/// (`sender_tabs`) and every message of those senders in `folders` (the tab
/// folders) follows, except messages put in a tab one by one: one pass over
/// each folder for all the senders. Returns what to give [`undo`]. Messages
/// not in the cache are left out.
pub fn move_to(conn: &Connection, folders: &[String], messages: &[(String, u32)], category: Category, only_message: bool, now: i64) -> Result<MoveUndo, MoveError> {
    crate::db::write_atomic_typed(conn, |conn| {
        let mut out = MoveUndo::default();
        let mut senders: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for (folder, uid) in messages {
            let row = conn
                .query_row(
                    "SELECT category, category_manual != 0, from_address FROM messages WHERE folder = ?1 AND uid = ?2",
                    params![folder, uid],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?, r.get::<_, String>(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((code, manual, from)) = row else { continue };
            out.messages.push(MessageBefore { folder: folder.clone(), uid: *uid, category: Category::from_code(code).unwrap_or(Category::Primary), manual });
            if !only_message
                && let Some(sender) = rule_key(&from)
                && seen.insert(sender.clone())
            {
                senders.push(sender);
            }
        }
        if senders.len() > MAX_SENDERS {
            return Err(MoveError::TooManySenders(senders.len()));
        }
        for sender in &senders {
            let before: Option<i64> = conn
                .query_row("SELECT category FROM sender_tabs WHERE sender = ?1", [sender], |r| r.get(0))
                .optional()
                .map_err(|e| e.to_string())?;
            out.rules.push(RuleBefore { sender: sender.clone(), category: before.and_then(Category::from_code) });
            conn.execute(
                "INSERT INTO sender_tabs (sender, category, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(sender) DO UPDATE SET category = excluded.category, created_at = excluded.created_at, by_agent = 0",
                params![sender, category.code(), now],
            )
            .map_err(|e| format!("Failed to store the sender rule: {e}"))?;
        }
        if !senders.is_empty() {
            let sql = format!(
                "UPDATE messages SET category = ? WHERE folder = ? AND category_manual = 0 AND from_address COLLATE NOCASE IN ({})",
                placeholders(senders.len())
            );
            for folder in folders {
                let mut args: Vec<rusqlite::types::Value> = vec![category.code().into(), folder.clone().into()];
                args.extend(senders.iter().map(|s| s.clone().into()));
                conn.execute(&sql, rusqlite::params_from_iter(args)).map_err(|e| format!("Failed to apply the sender rule: {e}"))?;
            }
        }
        for m in &out.messages {
            // With the sender's rule, it decides now: a one-message choice made before goes.
            conn.execute(
                "UPDATE messages SET category = ?1, category_manual = ?2 WHERE folder = ?3 AND uid = ?4",
                params![category.code(), only_message, m.folder, m.uid],
            )
            .map_err(|e| format!("Failed to move the message to its tab: {e}"))?;
        }
        Ok(out)
    })
}

/// Undo a [`move_to`]: the sender rules as they were, those senders' mail in
/// `folders` classified again by them, and the moved messages' tabs as they
/// were. The header facts are the server's, not the move's: they stay as
/// they are now (the backfill may have read them since).
pub fn undo(conn: &Connection, folders: &[String], before: &MoveUndo) -> Result<(), String> {
    crate::db::write_atomic(conn, |conn| {
        let mut senders = Vec::new();
        for r in &before.rules {
            let Some(sender) = rule_key(&r.sender) else { continue };
            match r.category {
                Some(c) => conn.execute(
                    "INSERT INTO sender_tabs (sender, category, created_at) VALUES (?1, ?2, strftime('%s','now'))
                     ON CONFLICT(sender) DO UPDATE SET category = excluded.category",
                    params![sender, c.code()],
                ),
                None => conn.execute("DELETE FROM sender_tabs WHERE sender = ?1", [&sender]),
            }
            .map_err(|e| format!("Failed to restore the sender rule: {e}"))?;
            if !senders.contains(&sender) {
                senders.push(sender);
            }
        }
        reclassify_senders(conn, folders, &senders)?;
        for m in &before.messages {
            conn.execute(
                "UPDATE messages SET category = ?1, category_manual = ?2 WHERE folder = ?3 AND uid = ?4",
                params![m.category.code(), m.manual, m.folder, m.uid],
            )
            .map_err(|e| format!("Failed to restore the message's tab: {e}"))?;
        }
        Ok(())
    })
}

/// A row [`reclassify_senders`] reads: uid, From, header facts, In-Reply-To,
/// References, fetched, category.
type SenderRow = (u32, String, i64, Option<String>, Option<String>, bool, i64);

/// Classify the mail of `senders` in `folders` again from the stored header
/// facts (messages put in a tab one by one keep theirs), one pass over each
/// folder ([`MAX_SENDERS`] at a time). Mail whose headers were not read yet
/// is classified on what is known and read again by the backfill.
pub fn reclassify_senders(conn: &Connection, folders: &[String], senders: &[String]) -> Result<usize, String> {
    if senders.is_empty() {
        return Ok(0);
    }
    let facts = sender_facts(conn)?;
    let mut changed = 0;
    for chunk in senders.chunks(MAX_SENDERS) {
        let sql = format!(
            "SELECT uid, from_address, COALESCE(mail_signals, 0), in_reply_to, references_header,
                    COALESCE(fetched_from, '') != '', category
             FROM messages
             WHERE folder = ? AND category_manual = 0 AND from_address COLLATE NOCASE IN ({})",
            placeholders(chunk.len())
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        for folder in folders {
            let mut args: Vec<rusqlite::types::Value> = vec![folder.clone().into()];
            args.extend(chunk.iter().map(|s| s.clone().into()));
            let rows: Vec<SenderRow> = stmt
                .query_map(rusqlite::params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?;
            for (uid, from, bits, irt, refs, fetched, old) in rows {
                let c = category_of(conn, &facts, &from, bits, fetched, irt.as_deref(), refs.as_deref())?;
                if c.code() != old {
                    conn.execute("UPDATE messages SET category = ?1 WHERE folder = ?2 AND uid = ?3", params![c.code(), folder, uid])
                        .map_err(|e| e.to_string())?;
                    changed += 1;
                }
            }
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests;
