//! Remote images in mail: a privacy setting per user (Settings → Reading →
//! Remote images).
//!
//! - **proxy** (the default when the server has `IMAGE_PROXY_ENABLED`): every
//!   message's images load through the image proxy, and recent mail's images
//!   are prefetched when it is synced (see `crate::image_proxy`).
//! - **known**: images load by themselves only for senders in the address
//!   book (any of a contact's addresses) and for addresses and domains on the
//!   user's own allow list; other mail waits for "Show images".
//! - **never**: every message waits for "Show images".
//!
//! Without the image proxy, images would load straight from the sender's
//! server: then nothing is shown by itself unless the user chose *known*
//! (and the sender is allowed). In *known* and *never* nothing is prefetched
//! for mail that is not allowed, so no server hears of a message before the
//! user lets it. "Show images" still loads them (through the proxy when it is
//! on): the proxy serves any URL it signed into a message.
//!
//! The choice and the allow list are kept in `user_meta` (no migration).

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use crate::db::{DbContext, DbError, DbResult};

const META_MODE: &str = "privacy.remote_images";
const META_SENDERS: &str = "privacy.remote_image_senders";
/// Most entries on the allow list.
pub const MAX_SENDERS: usize = 1000;
/// Longest address or domain (RFC 5321's path limit).
const MAX_ENTRY_LEN: usize = 254;

/// The user's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "RemoteImagesMode"))]
pub enum Mode {
    Proxy,
    Known,
    Never,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Mode::Proxy => "proxy",
            Mode::Known => "known",
            Mode::Never => "never",
        }
    }

    fn parse(value: &str) -> Option<Mode> {
        match value {
            "proxy" => Some(Mode::Proxy),
            "known" => Some(Mode::Known),
            "never" => Some(Mode::Never),
            _ => None,
        }
    }

    /// Until the user chooses: through the proxy when the server has one,
    /// else blocked (images would come straight from the sender).
    pub fn default_for(proxy_on: bool) -> Mode {
        if proxy_on { Mode::Proxy } else { Mode::Never }
    }
}

/// What the reader does with one message's remote images.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub enum RemoteImages {
    /// Shown by themselves (through the proxy when it is on).
    Load,
    /// Blocked until the user clicks "Show images".
    Ask,
}

fn meta_get(conn: &Connection, key: &str) -> DbResult<Option<String>> {
    conn.query_row("SELECT value FROM user_meta WHERE key = ?1", [key], |r| {
        r.get::<_, String>(0)
    })
    .optional()
    .context("Failed to read the remote image setting")
}

fn meta_set(conn: &Connection, key: &str, value: &str) -> DbResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)",
        [key, value],
    )
    .map(|_| ())
    .context("Failed to store the remote image setting")
}

/// The choice the user stored, if any.
pub fn stored_mode(conn: &Connection) -> DbResult<Option<Mode>> {
    Ok(meta_get(conn, META_MODE)?.as_deref().and_then(Mode::parse))
}

/// The user's choice, or the default for this server.
pub fn mode(conn: &Connection, proxy_on: bool) -> DbResult<Mode> {
    Ok(stored_mode(conn)?.unwrap_or_else(|| Mode::default_for(proxy_on)))
}

pub fn set_mode(conn: &Connection, mode: Mode) -> DbResult<()> {
    meta_set(conn, META_MODE, mode.as_str())
}

/// The allow list: lower-case addresses (`anna@example.com`) and domains
/// (`@example.com`), sorted.
pub fn senders(conn: &Connection) -> DbResult<Vec<String>> {
    Ok(meta_get(conn, META_SENDERS)?
        .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
        .unwrap_or_default())
}

/// Replace the allow list. Every entry is checked first (nothing is stored
/// when one is not an address or a domain); repeats are dropped.
pub fn set_senders(conn: &Connection, entries: &[String]) -> DbResult<Vec<String>> {
    let mut list = entries
        .iter()
        .map(|e| normalize_entry(e))
        .collect::<Result<Vec<_>, _>>()
        .map_err(DbError::invalid)?;
    list.sort();
    list.dedup();
    if list.len() > MAX_SENDERS {
        return Err(DbError::invalid(format!(
            "Invalid remote_image_senders: more than {MAX_SENDERS} entries"
        )));
    }
    let json = serde_json::to_string(&list)
        .context("Failed to store the remote image senders")?;
    meta_set(conn, META_SENDERS, &json)?;
    Ok(list)
}

/// Add one address or domain to the allow list ("Always show images from
/// this sender"); the list as it is now.
pub fn add_sender(conn: &Connection, entry: &str) -> DbResult<Vec<String>> {
    let mut list = senders(conn)?;
    list.push(normalize_entry(entry).map_err(DbError::invalid)?);
    set_senders(conn, &list)
}

/// An allow-list entry in its stored form: an address (`Anna@Example.com` →
/// `anna@example.com`) or a whole domain (`@example.com`, also written
/// `example.com`). Errors start with "Invalid" (a bad request).
pub fn normalize_entry(entry: &str) -> Result<String, String> {
    let invalid = || {
        format!(
            "Invalid remote_image_senders: {}",
            entry.chars().take(80).collect::<String>()
        )
    };
    let e = entry.trim().trim_end_matches('.').to_lowercase();
    if e.is_empty() || e.len() > MAX_ENTRY_LEN {
        return Err(invalid());
    }
    let (local, domain) = match e.rsplit_once('@') {
        Some((local, domain)) => (local, domain),
        None => ("", e.as_str()),
    };
    let local_ok = local
        .chars()
        .all(|c| !c.is_whitespace() && !c.is_control() && !"<>()[],;:\"\\@".contains(c));
    if !local_ok || !is_domain(domain) {
        return Err(invalid());
    }
    Ok(if local.is_empty() {
        format!("@{domain}")
    } else {
        format!("{local}@{domain}")
    })
}

/// A host name with at least two labels: letters (also non-ASCII), digits and
/// inner hyphens.
fn is_domain(domain: &str) -> bool {
    let labels: Vec<&str> = domain.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
}

/// Whether `address` (a sender, any case) is on the allow list: the address
/// itself, or its domain or a parent domain of it (`@example.com` also
/// allows `news.example.com`).
pub fn on_list(list: &[String], address: &str) -> bool {
    let address = address.trim().to_lowercase();
    let Some((_, domain)) = address.rsplit_once('@') else {
        return false;
    };
    if list.contains(&address) {
        return true;
    }
    let mut rest = domain;
    loop {
        if list.iter().any(|e| e.strip_prefix('@') == Some(rest)) {
            return true;
        }
        match rest.split_once('.') {
            Some((_, parent)) if parent.contains('.') => rest = parent,
            _ => return false,
        }
    }
}

/// Whether `address` is one of the addresses of a contact in the address book.
pub fn in_contacts(conn: &Connection, address: &str) -> DbResult<bool> {
    let address = address.trim().to_lowercase();
    if address.is_empty() {
        return Ok(false);
    }
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM contacts WHERE lower(email) = ?1
            OR EXISTS (SELECT 1 FROM json_each(CASE WHEN json_valid(contacts.emails) THEN contacts.emails ELSE '[]' END) j
                       WHERE lower(trim(CASE j.type WHEN 'text' THEN j.value ELSE json_extract(j.value, '$.value') END)) = ?1))",
        [&address],
        |r| r.get::<_, bool>(0),
    )
    .context("Failed to look up the sender in contacts")
}

/// What the reader does with the remote images of mail from `from_address`.
pub fn decide(
    conn: &Connection,
    from_address: &str,
    proxy_on: bool,
) -> DbResult<RemoteImages> {
    let load = match mode(conn, proxy_on)? {
        // Chosen while the server had the proxy; now it would be straight from the sender.
        Mode::Proxy => proxy_on,
        Mode::Known => on_list(&senders(conn)?, from_address) || in_contacts(conn, from_address)?,
        Mode::Never => false,
    };
    Ok(if load {
        RemoteImages::Load
    } else {
        RemoteImages::Ask
    })
}

/// Whether the sync may prefetch the images of mail from `from_address`
/// through the image proxy: only when they would be shown by themselves.
pub fn may_prefetch(conn: &Connection, from_address: &str) -> DbResult<bool> {
    Ok(decide(conn, from_address, true)? == RemoteImages::Load)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::pool::open_test_db;

    fn add_contact(conn: &Connection, email: &str, emails: &str) {
        conn.execute(
            "INSERT INTO contacts (id, email, name, emails) VALUES (?1, ?2, 'X', ?3)",
            rusqlite::params![uuid::Uuid::new_v4().to_string(), email, emails],
        )
        .unwrap();
    }

    #[test]
    fn default_follows_the_proxy() {
        let conn = open_test_db();
        assert_eq!(mode(&conn, true).unwrap(), Mode::Proxy);
        assert_eq!(
            mode(&conn, false).unwrap(),
            Mode::Never,
            "without the proxy images would come from the sender"
        );
        assert_eq!(
            decide(&conn, "anyone@example.com", true).unwrap(),
            RemoteImages::Load
        );
        assert_eq!(
            decide(&conn, "anyone@example.com", false).unwrap(),
            RemoteImages::Ask
        );
        assert!(
            may_prefetch(&conn, "anyone@example.com").unwrap(),
            "today's prefetch stays the default"
        );
    }

    #[test]
    fn proxy_mode_without_the_proxy_is_blocked() {
        let conn = open_test_db();
        set_mode(&conn, Mode::Proxy).unwrap();
        assert_eq!(
            decide(&conn, "anyone@example.com", false).unwrap(),
            RemoteImages::Ask
        );
    }

    #[test]
    fn known_senders_contacts_addresses_and_domains() {
        let conn = open_test_db();
        set_mode(&conn, Mode::Known).unwrap();
        add_contact(
            &conn,
            "Anna@Example.org",
            r#"[{"value":"anna.work@corp.example","types":["work"]},"anna.old@example.net"]"#,
        );
        set_senders(&conn, &["bob@example.com".into(), "@shop.example".into()]).unwrap();

        let d = |a: &str| decide(&conn, a, true).unwrap();
        assert_eq!(
            d("anna@example.org"),
            RemoteImages::Load,
            "a contact's address, any case"
        );
        assert_eq!(
            d("ANNA.WORK@corp.example"),
            RemoteImages::Load,
            "a contact's other address"
        );
        assert_eq!(
            d("anna.old@example.net"),
            RemoteImages::Load,
            "an address stored as a plain string"
        );
        assert_eq!(
            d("bob@example.com"),
            RemoteImages::Load,
            "an allowed address"
        );
        assert_eq!(
            d("news@shop.example"),
            RemoteImages::Load,
            "an allowed domain"
        );
        assert_eq!(
            d("news@mail.shop.example"),
            RemoteImages::Load,
            "a subdomain of an allowed domain"
        );
        assert_eq!(
            d("carl@example.com"),
            RemoteImages::Ask,
            "an unknown sender"
        );
        assert_eq!(
            d("x@notshop.example"),
            RemoteImages::Ask,
            "not the allowed domain"
        );
        assert_eq!(d(""), RemoteImages::Ask);
        // Only allowed mail is prefetched.
        assert!(may_prefetch(&conn, "news@shop.example").unwrap());
        assert!(!may_prefetch(&conn, "carl@example.com").unwrap());
        // Without the proxy an allowed sender still loads (straight from the sender: the user's choice).
        assert_eq!(
            decide(&conn, "bob@example.com", false).unwrap(),
            RemoteImages::Load
        );
    }

    #[test]
    fn never_blocks_everyone_and_prefetches_nothing() {
        let conn = open_test_db();
        set_mode(&conn, Mode::Never).unwrap();
        add_contact(&conn, "anna@example.org", "[]");
        set_senders(&conn, &["bob@example.com".into()]).unwrap();
        for a in ["anna@example.org", "bob@example.com", "carl@example.com"] {
            assert_eq!(decide(&conn, a, true).unwrap(), RemoteImages::Ask, "{a}");
            assert!(!may_prefetch(&conn, a).unwrap(), "{a}");
        }
    }

    #[test]
    fn entries_are_checked_and_normalised() {
        assert_eq!(
            normalize_entry(" Anna@Example.COM ").unwrap(),
            "anna@example.com"
        );
        assert_eq!(normalize_entry("@Example.com").unwrap(), "@example.com");
        assert_eq!(
            normalize_entry("example.com").unwrap(),
            "@example.com",
            "a bare domain is the whole domain"
        );
        assert_eq!(
            normalize_entry("anna@exämple.se").unwrap(),
            "anna@exämple.se"
        );
        for bad in [
            "",
            "@",
            "anna@",
            "anna",
            "anna@localhost",
            "a b@example.com",
            "<a@example.com>",
            "a@-x.com",
            "a@x..com",
            "a@@example.com",
            "a,b@example.com",
        ] {
            assert!(normalize_entry(bad).is_err(), "{bad:?}");
        }
        assert!(normalize_entry(&format!("{}@example.com", "a".repeat(260))).is_err());
    }

    #[test]
    fn the_allow_list_is_stored_and_a_bad_entry_changes_nothing() {
        let conn = open_test_db();
        assert!(senders(&conn).unwrap().is_empty());
        let list = set_senders(
            &conn,
            &[
                "b@example.com".into(),
                "@example.org".into(),
                "B@example.com".into(),
            ],
        )
        .unwrap();
        assert_eq!(list, ["@example.org", "b@example.com"]);
        assert!(set_senders(&conn, &["ok@example.com".into(), "not an address".into()]).is_err());
        assert_eq!(
            senders(&conn).unwrap(),
            ["@example.org", "b@example.com"],
            "nothing stored"
        );
        assert_eq!(
            add_sender(&conn, "Carl@Example.net").unwrap(),
            ["@example.org", "b@example.com", "carl@example.net"]
        );
        assert_eq!(
            add_sender(&conn, "carl@example.net").unwrap().len(),
            3,
            "once"
        );
        assert!(add_sender(&conn, "nope").is_err());
        let many: Vec<String> = (0..=MAX_SENDERS)
            .map(|i| format!("a{i}@example.com"))
            .collect();
        assert!(set_senders(&conn, &many).is_err());
    }
}
