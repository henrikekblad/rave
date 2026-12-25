//! Which connected account a message in the mailbox belongs to (the
//! per-account inbox, `messages.fetched_from`).
//!
//! Most mail addressed to a connected account never passes through Rave's
//! fetcher: it is forwarded, or an external fetcher (mbsync, Gmail's own
//! forwarding) delivers it into the same mailbox. And mail one account
//! forwards to another (a work address forwarding to Gmail) is fetched by
//! the second. What people expect is the address the mail was sent to, so a
//! message's source is, in this order:
//!
//! 1. the account it was addressed to in To, then Cc (header order); when
//!    the account that fetched it (the `X-Rave-Fetched-From` header Rave's
//!    fetcher adds) is among them, that one;
//! 2. else the account in `Delivered-To` / `X-Original-To` (Bcc, lists),
//!    again the fetching account when it is there, else the first (top to
//!    bottom, as the servers added them);
//! 3. else the account that fetched it, when that is the name of an account
//!    that delivers into the folder;
//! 4. else, in a folder of one account's own ("deliver to folder"), that
//!    account (the folder is its inbox: imported or older mail without the
//!    header); in the inbox "" (direct mail).
//!
//! `X-Rave-Fetched-From` is only a hint. Rave adds it at the top of what it
//! fetches, but a sender can put the same header in mail delivered here
//! directly, and the header fetch (`HEADER.FIELDS`) does not say where in the
//! header it stood, so it cannot be told apart from Rave's own. Its value
//! therefore only counts when it names one of the folder's accounts: a forged
//! one can at most pick one of the user's own accounts, which addressing the
//! mail to that account's address does anyway, and never puts a name of the
//! sender's choosing ("PayPal Security") on the message.
//!
//! An account's addresses are its login (when it is an address) and the
//! addresses of the identities that belong to it (`identities.account_id`).
//! They compare without case; for gmail.com and googlemail.com also without
//! dots and `+suffix` in the local part. An address that two accounts share
//! belongs to the older one (lower id). Only accounts that deliver into the
//! folder count (`FetchAccount::delivers_into`: their "deliver to folder",
//! else the inbox; with filters on, the inbox too, as Sieve leaves the mail
//! no rule files there), so a message is never put under an account its
//! folder does not list.
//!
//! A folder only Sieve files an account's mail into (its rule, not the
//! account's "deliver to folder") is not known to be the account's: Rave
//! does not read the script for it. Choosing that folder as the account's
//! "deliver to folder" makes it so; with filters on, the script still
//! decides where fetched mail goes.
//!
//! What is stored is the account's name (`deliver::fetched_from_value`), as
//! the header carries it, so a rename moves both kinds of rows alike.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use crate::imap::types::{EmailAddress, ImapMessageHeader};

/// The inbox: with the folders accounts deliver into (`source_folders`), the
/// folders whose old mail the sync worker classifies (the backfill), and
/// whose rows are classified again when an account's addresses change.
pub const BACKFILL_FOLDER: &str = "INBOX";

/// The folders whose sources are kept current: the inbox and every folder an
/// account delivers into ("deliver to folder", that account's inbox). The
/// sync worker's backfill classifies their unknown rows, and an account
/// change resets them (`reclassify`).
pub fn source_folders(conn: &Connection) -> Result<Vec<String>, String> {
    let mut folders = vec![BACKFILL_FOLDER.to_string()];
    for a in crate::db::fetch_accounts::list_accounts(conn)? {
        if let Some(f) = a.deliver_folder.filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case(BACKFILL_FOLDER))
            && !folders.contains(&f)
        {
            folders.push(f);
        }
    }
    Ok(folders)
}

pub use crate::db::fetch_accounts::{SHOWN_SOURCE_SQL, normalize_address};

/// What classifying a message needs, from the server's header fetch or the
/// cache.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceFacts {
    /// The `X-Rave-Fetched-From` value, "" without one.
    pub header: String,
    /// `Delivered-To` and `X-Original-To` values, top to bottom.
    pub delivered_to: Vec<String>,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
}

impl SourceFacts {
    /// From a fetched header; `None` when the server sent no header fields
    /// (the source stays unknown).
    pub fn from_header(h: &ImapMessageHeader) -> Option<Self> {
        let header = h.fetched_from.clone()?;
        Some(SourceFacts { header, delivered_to: h.delivered_to.clone(), to: h.to.clone(), cc: h.cc.clone() })
    }

    /// From the cache: the raw header block (when the body was opened) and
    /// the To/Cc columns (JSON lists of addresses; anything else as none).
    pub fn from_cache(raw_headers: Option<&str>, to_json: &str, cc_json: &str) -> Self {
        let raw = raw_headers.unwrap_or_default().as_bytes();
        let parse = |json: &str| serde_json::from_str::<Vec<EmailAddress>>(json).unwrap_or_default();
        SourceFacts {
            header: super::deliver::fetched_from_in(raw),
            delivered_to: envelope_recipients_in(raw),
            to: parse(to_json),
            cc: parse(cc_json),
        }
    }
}

/// The `Delivered-To` and `X-Original-To` addresses of a header block, top to
/// bottom (folded lines joined). Only the header section is read.
pub fn envelope_recipients_in(headers: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(headers);
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            fields.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    fields
        .into_iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("Delivered-To") || name.eq_ignore_ascii_case("X-Original-To"))
        .map(|(_, value)| super::matching::sender_address(&value))
        .filter(|a| !a.is_empty())
        .collect()
}

/// The connected accounts' addresses for one folder.
#[derive(Debug, Clone, Default)]
pub struct SourceMatcher {
    /// Normalised address → the account's stored name.
    by_address: HashMap<String, String>,
    /// The accounts' stored names: what an `X-Rave-Fetched-From` value must
    /// be to count.
    names: HashSet<String>,
    /// A folder of one account's own ("deliver to folder", not the inbox):
    /// that account, for mail that names no account (step 4 of the module
    /// docs), as the folder is its inbox.
    owner: Option<String>,
}

impl SourceMatcher {
    /// The accounts that deliver into `folder`, with their logins and the
    /// addresses of their identities.
    pub fn load(conn: &Connection, folder: &str) -> Result<Self, String> {
        let accounts = crate::db::fetch_accounts::list_accounts(conn)?;
        let mut identities: HashMap<i64, Vec<String>> = HashMap::new();
        {
            let mut stmt = conn
                .prepare_cached("SELECT account_id, email FROM identities WHERE account_id IS NOT NULL ORDER BY id")
                .map_err(|e| format!("Failed to prepare account addresses: {e}"))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| format!("Failed to query account addresses: {e}"))?;
            for row in rows {
                let (account, email) = row.map_err(|e| format!("Failed to read account address: {e}"))?;
                identities.entry(account).or_default().push(email);
            }
        }
        let mut accounts: Vec<_> = accounts.into_iter().filter(|a| a.delivers_into(folder)).collect();
        accounts.sort_by_key(|a| a.id);
        let mut matcher = SourceMatcher::default();
        if let [only] = accounts.as_slice()
            && !folder.eq_ignore_ascii_case(BACKFILL_FOLDER)
        {
            matcher.owner = Some(super::deliver::fetched_from_value(&only.name)).filter(|n| !n.is_empty());
        }
        for a in &accounts {
            let name = super::deliver::fetched_from_value(&a.name);
            let own = identities.get(&a.id).into_iter().flatten();
            for address in std::iter::once(&a.username).chain(own) {
                matcher.add(address, &name);
            }
        }
        Ok(matcher)
    }

    /// An account address (the first account to name it keeps it). The
    /// account counts even when `address` is not one (a login without '@').
    pub fn add(&mut self, address: &str, name: &str) {
        if name.is_empty() {
            return;
        }
        self.names.insert(name.to_string());
        if !address.contains('@') {
            return;
        }
        self.by_address.entry(normalize_address(address)).or_insert_with(|| name.to_string());
    }

    fn account_of(&self, address: &str) -> Option<&String> {
        self.by_address.get(&normalize_address(address))
    }

    /// A message's source (see the module docs): the account it was
    /// addressed to (the fetching one first), else the one that fetched it,
    /// else "" (direct). The fetching account only counts when its name is
    /// one of this folder's accounts.
    pub fn classify(&self, facts: &SourceFacts) -> String {
        let fetched = if self.names.contains(&facts.header) { facts.header.as_str() } else { "" };
        let pick = |found: Vec<&String>| -> Option<String> {
            if !fetched.is_empty() && found.iter().any(|n| n.as_str() == fetched) {
                return Some(fetched.to_string());
            }
            found.first().map(|n| n.to_string())
        };
        let recipients = facts.to.iter().chain(&facts.cc).filter_map(|a| self.account_of(&a.address)).collect();
        if let Some(name) = pick(recipients) {
            return name;
        }
        let delivered = facts.delivered_to.iter().filter_map(|a| self.account_of(a)).collect();
        if let Some(name) = pick(delivered) {
            return name;
        }
        if fetched.is_empty()
            && let Some(owner) = &self.owner
        {
            return owner.clone();
        }
        fetched.to_string()
    }

    /// Mail that names no account belongs to `name`: the folder is that
    /// account's own (see `load`).
    #[cfg(test)]
    pub fn set_owner(&mut self, name: &str) {
        self.owner = Some(name.to_string());
    }
}

/// An account's addresses or folder changed (added, removed, its login or
/// identities changed): the sources of the inbox and of every folder an
/// account delivers into (`source_folders`, read after the change) become
/// unknown again, for the sync worker's backfill to classify anew
/// (`realtime::sync::restart_source_backfill`). All of them, since a message
/// another account fetched can belong to the changed one by its recipients.
/// A folder no account delivers into any more keeps its rows, which are no
/// longer shown (`SHOWN_SOURCE_SQL`). `_account_names` is kept for the
/// callers' record. Returns how many rows were reset.
pub fn reclassify(conn: &Connection, _account_names: &[&str]) -> Result<usize, String> {
    let mut reset = 0;
    for folder in source_folders(conn)? {
        reset += conn
            .execute("UPDATE messages SET fetched_from = NULL WHERE folder = ?1 AND fetched_from IS NOT NULL", [&folder])
            .map_err(|e| format!("Failed to reset message sources: {e}"))?;
    }
    Ok(reset)
}

/// The name of the connected account an identity belongs to, if any (an
/// identity's address is one of its account's addresses).
pub fn identity_account(conn: &Connection, identity_id: i64) -> Result<Option<String>, String> {
    let Some(identity) = crate::db::identities::get_identity(conn, identity_id)? else {
        return Ok(None);
    };
    let Some(account) = identity.account_id else {
        return Ok(None);
    };
    Ok(crate::db::fetch_accounts::get_account(conn, account)?.map(|a| a.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(a: &str) -> EmailAddress {
        EmailAddress { name: None, address: a.to_string() }
    }

    fn matcher() -> SourceMatcher {
        let mut m = SourceMatcher::default();
        m.add("Work@Example.com", "Work");
        m.add("alias@example.net", "Work");
        m.add("first.last@gmail.com", "Gmail");
        m.add("other@example.org", "Other");
        // Already the older account's: stays with it.
        m.add("work@example.com", "Other");
        // A login that is not an address: the account still counts.
        m.add("fetcher-login", "Fetched");
        m
    }

    #[test]
    fn a_fetched_from_header_naming_no_account_is_ignored() {
        // Direct mail whose sender wrote the header: not shown as a source.
        let forged = SourceFacts { header: "PayPal Security".into(), to: vec![addr("me@example.com")], ..Default::default() };
        assert_eq!(matcher().classify(&forged), "");
        // Nor does it beat the account the mail was addressed to.
        let addressed = SourceFacts { header: "PayPal Security".into(), to: vec![addr("work@example.com")], ..Default::default() };
        assert_eq!(matcher().classify(&addressed), "Work");
        // An account of another folder is no account here.
        let mut inbox = SourceMatcher::default();
        inbox.add("first.last@gmail.com", "Gmail");
        assert_eq!(inbox.classify(&SourceFacts { header: "Work".into(), ..Default::default() }), "");
        assert_eq!(inbox.classify(&SourceFacts { header: "Gmail".into(), ..Default::default() }), "Gmail");
    }


    #[test]
    fn the_address_it_was_sent_to_beats_the_account_that_fetched_it() {
        // A work address forwarding to Gmail: fetched by the Gmail account,
        // addressed to the work account.
        let forwarded = SourceFacts { header: "Gmail".into(), delivered_to: vec!["first.last@gmail.com".into()], to: vec![addr("work@example.com")], cc: vec![] };
        assert_eq!(matcher().classify(&forwarded), "Work");
        // Addressed to both: the fetching account keeps it.
        let both = SourceFacts { header: "Gmail".into(), to: vec![addr("work@example.com"), addr("first.last@gmail.com")], ..Default::default() };
        assert_eq!(matcher().classify(&both), "Gmail");
        // Not addressed to any account (a list, Bcc): Delivered-To, else the fetcher.
        let list = SourceFacts { header: "Fetched".into(), to: vec![addr("list@example.org")], ..Default::default() };
        assert_eq!(matcher().classify(&list), "Fetched");
        let bcc = SourceFacts { header: "Gmail".into(), delivered_to: vec!["first.last@gmail.com".into(), "work@example.com".into()], to: vec![addr("list@example.org")], ..Default::default() };
        assert_eq!(matcher().classify(&bcc), "Gmail");
    }

    #[test]
    fn mail_in_an_accounts_own_folder_that_names_no_account_is_its() {
        let mut own = SourceMatcher::default();
        own.add("me@company.example", "Company");
        own.set_owner("Company");
        let imported = SourceFacts { delivered_to: vec!["me@company.example".into()], to: vec![addr("me@company.example")], ..Default::default() };
        assert_eq!(own.classify(&imported), "Company");
        assert_eq!(own.classify(&SourceFacts { to: vec![addr("list@example.org")], ..Default::default() }), "Company");
        assert_eq!(own.classify(&SourceFacts { header: "PayPal Security".into(), ..Default::default() }), "Company");
        // In the inbox such mail is direct.
        assert_eq!(matcher().classify(&SourceFacts { to: vec![addr("list@example.org")], ..Default::default() }), "");
    }

    #[test]
    fn to_and_cc_come_before_delivered_to() {
        let facts = SourceFacts { delivered_to: vec!["me@example.com".into(), "other@example.org".into()], to: vec![addr("work@example.com")], ..Default::default() };
        assert_eq!(matcher().classify(&facts), "Work");
        let only_delivered = SourceFacts { delivered_to: vec!["me@example.com".into(), "other@example.org".into()], to: vec![addr("me@example.com")], ..Default::default() };
        assert_eq!(matcher().classify(&only_delivered), "Other");
        // X-Original-To counts the same, read from raw headers.
        let raw = b"Delivered-To: me@example.com\r\nX-Original-To:\r\n <ALIAS@example.net>\r\nTo: friend@example.org\r\n\r\nDelivered-To: body@example.org\r\n";
        assert_eq!(envelope_recipients_in(raw), vec!["me@example.com".to_string(), "alias@example.net".to_string()]);
        assert_eq!(matcher().classify(&SourceFacts::from_cache(Some(std::str::from_utf8(raw).unwrap()), "[]", "[]")), "Work");
    }

    #[test]
    fn to_and_cc_match_case_insensitively_first_in_header_order() {
        let m = matcher();
        let to = |list: &[&str], cc: &[&str]| SourceFacts { to: list.iter().map(|a| addr(a)).collect(), cc: cc.iter().map(|a| addr(a)).collect(), ..Default::default() };
        assert_eq!(m.classify(&to(&["friend@example.com", "WORK@EXAMPLE.COM"], &[])), "Work");
        assert_eq!(m.classify(&to(&["friend@example.com"], &["Other@Example.org"])), "Other");
        // Several accounts: the first To address, then Cc, in header order.
        assert_eq!(m.classify(&to(&["other@example.org", "work@example.com"], &[])), "Other");
        assert_eq!(m.classify(&to(&["friend@example.com"], &["work@example.com", "other@example.org"])), "Work");
        assert_eq!(m.classify(&to(&["work@example.com"], &["other@example.org"])), "Work");
        // An identity's address counts as the account's.
        assert_eq!(m.classify(&to(&["alias@example.net"], &[])), "Work");
    }

    #[test]
    fn no_match_is_direct() {
        let facts = SourceFacts { delivered_to: vec!["me@example.com".into()], to: vec![addr("me@example.com")], cc: vec![addr("work@example.com.evil.example")], ..Default::default() };
        assert_eq!(matcher().classify(&facts), "");
        assert_eq!(SourceMatcher::default().classify(&SourceFacts { to: vec![addr("work@example.com")], ..Default::default() }), "");
    }

    #[test]
    fn gmail_addresses_ignore_dots_and_plus_suffixes() {
        assert_eq!(normalize_address("<First.Last+news@GoogleMail.com>"), "firstlast@gmail.com");
        assert_eq!(normalize_address("first.last+x@example.com"), "first.last+x@example.com");
        let facts = SourceFacts { to: vec![addr("firstlast+lists@googlemail.com")], ..Default::default() };
        assert_eq!(matcher().classify(&facts), "Gmail");
    }

    #[test]
    fn cached_columns_are_used_when_raw_headers_are_missing() {
        let to = serde_json::to_string(&vec![addr("work@example.com")]).unwrap();
        assert_eq!(matcher().classify(&SourceFacts::from_cache(None, &to, "")), "Work");
        assert_eq!(matcher().classify(&SourceFacts::from_cache(None, "", "")), "");
    }
}
