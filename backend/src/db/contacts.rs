use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A known address extracted from message headers (not necessarily a contact).
#[derive(Debug, Clone, Serialize)]
pub struct KnownAddress {
    pub email: String,
    pub name: String,
}

/// A contact record, mirroring the `contacts` table.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Contact {
    pub id: String,
    pub email: String,
    pub name: String,
    pub company: String,
    pub notes: String,
    pub is_favorite: bool,
    pub last_contacted: Option<String>,
    pub contact_count: i64,
    pub source: String,
    pub created_at: String,
    pub updated_at: String,
    /// The CardDAV address book (`card_books`) the contact comes from; `None`: Rave's own.
    pub book_id: Option<i64>,
    /// Its vCard in that book (`card_objects.href`); not sent to the browser.
    #[serde(skip)]
    pub card_href: Option<String>,
    /// What kind of address `email` is.
    pub email_kind: Kind,
    /// Phone numbers, as written, with their kinds.
    pub phones: Vec<Entry>,
    /// Addresses after the first (`email`).
    pub emails: Vec<Entry>,
    /// The version of its photo (`GET /api/contacts/{id}/photo?v=`), from its
    /// vCard; empty: none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub photo: String,
    /// `YYYY-MM-DD`, `--MM-DD` without the year, or empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub birthday: String,
    /// Postal addresses, with their kinds.
    pub addresses: Vec<PostalAddress>,
}

/// A postal address (vCard `ADR`; its post-office box and extended address
/// are lines of `street`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PostalAddress {
    #[serde(default)]
    pub street: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub postal_code: String,
    #[serde(default)]
    pub country: String,
    #[serde(flatten)]
    pub kind: Kind,
}

impl PostalAddress {
    /// Trimmed (lines of the street too, empty ones dropped), the kind cleaned.
    pub fn cleaned(self) -> Self {
        let t = |s: String| s.trim().to_string();
        let street = self.street.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
        PostalAddress { street, city: t(self.city), region: t(self.region), postal_code: t(self.postal_code), country: t(self.country), kind: self.kind.cleaned() }
    }

    pub fn is_empty(&self) -> bool {
        self.street.is_empty() && self.city.is_empty() && self.region.is_empty() && self.postal_code.is_empty() && self.country.is_empty()
    }
}

/// The kinds Rave knows of phone numbers and addresses (vCard `TYPE`s), in
/// the order they are kept.
pub const KINDS: [&str; 6] = ["home", "work", "cell", "main", "fax", "pager"];
const MAX_LABEL_CHARS: usize = 60;

/// What kind of phone number or address an entry is: the [`KINDS`] it has
/// and a label of the user's own (Apple's `X-ABLABEL`), shown instead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Kind {
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

impl Kind {
    #[cfg(test)]
    pub fn of(types: &[&str]) -> Self {
        Kind { types: types.iter().map(|t| t.to_string()).collect(), label: String::new() }.cleaned()
    }

    /// Known types only, lower-case, each once, in [`KINDS`] order; the label trimmed.
    pub fn cleaned(self) -> Self {
        let have: Vec<String> = self.types.iter().map(|t| t.trim().to_ascii_lowercase()).collect();
        let types = KINDS.iter().filter(|k| have.iter().any(|t| t == *k)).map(|k| k.to_string()).collect();
        let label: String = self.label.trim().chars().filter(|c| !c.is_control()).take(MAX_LABEL_CHARS).collect();
        Kind { types, label }
    }
}

/// A phone number or address and its kind. Read also from a plain string
/// (contacts stored before kinds, older clients).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "EntryIn")]
pub struct Entry {
    pub value: String,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EntryIn {
    Plain(String),
    Full {
        value: String,
        #[serde(default)]
        types: Vec<String>,
        #[serde(default)]
        label: String,
    },
}

impl From<EntryIn> for Entry {
    fn from(e: EntryIn) -> Self {
        match e {
            EntryIn::Plain(value) => Entry { value, kind: Kind::default() },
            EntryIn::Full { value, types, label } => Entry { value, kind: Kind { types, label }.cleaned() },
        }
    }
}

#[cfg(test)]
impl Entry {
    pub fn new(value: &str, types: &[&str]) -> Self {
        Entry { value: value.to_string(), kind: Kind::of(types) }
    }
}

impl From<&str> for Entry {
    fn from(value: &str) -> Self {
        Entry { value: value.to_string(), kind: Kind::default() }
    }
}

/// The values of entries.
#[cfg(test)]
pub fn values(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|e| e.value.as_str()).collect()
}

fn json_list(s: Option<String>) -> Vec<Entry> {
    s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn json_kind(s: Option<String>) -> Kind {
    s.and_then(|s| serde_json::from_str::<Kind>(&s).ok()).map(Kind::cleaned).unwrap_or_default()
}

/// Map a rusqlite row ([`CONTACT_SELECT_COLS`], in that order) to a Contact struct.
pub(crate) fn row_to_contact(row: &rusqlite::Row<'_>) -> rusqlite::Result<Contact> {
    let is_favorite_int: i32 = row.get(5)?;
    Ok(Contact {
        id: row.get(0)?,
        email: row.get(1)?,
        name: row.get(2)?,
        company: row.get(3)?,
        notes: row.get(4)?,
        is_favorite: is_favorite_int != 0,
        last_contacted: row.get(6)?,
        contact_count: row.get(7)?,
        source: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        book_id: row.get(11)?,
        card_href: row.get(12)?,
        phones: json_list(row.get(13)?),
        emails: json_list(row.get(14)?),
        email_kind: json_kind(row.get(15)?),
        photo: row.get::<_, Option<String>>(16)?.unwrap_or_default(),
        birthday: row.get(17)?,
        addresses: row.get::<_, Option<String>>(18)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
    })
}

/// The SELECT column list used by all queries that return `Contact`.
pub(crate) const CONTACT_SELECT_COLS: &str =
    "id, email, name, company, notes, is_favorite, last_contacted, contact_count, source, created_at, updated_at, book_id, card_href, phones, emails, email_kind, photo, birthday, addresses";

/// Escape `%` and `_` in a search term to prevent LIKE wildcard injection.
fn escape_like(term: &str) -> String {
    term.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Insert or replace a contact. All fields are written.
pub fn upsert_contact(conn: &Connection, contact: &Contact) -> Result<(), String> {
    // Another contact with the address gives way (as INSERT OR REPLACE did);
    // the row itself is updated in place, so columns not in `Contact`
    // (card_read, local_fields) keep their values.
    conn.execute("DELETE FROM contacts WHERE email = ?2 AND id <> ?1", params![contact.id, contact.email])
        .map_err(|e| format!("Failed to upsert contact: {e}"))?;
    conn.execute(
        "INSERT INTO contacts
            (id, email, name, company, notes, is_favorite, last_contacted,
             contact_count, source, created_at, updated_at, book_id, card_href, phones, emails, email_kind, photo, birthday, addresses)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
         ON CONFLICT(id) DO UPDATE SET email = excluded.email, name = excluded.name, company = excluded.company,
            notes = excluded.notes, is_favorite = excluded.is_favorite, last_contacted = excluded.last_contacted,
            contact_count = excluded.contact_count, source = excluded.source, created_at = excluded.created_at,
            updated_at = excluded.updated_at, book_id = excluded.book_id, card_href = excluded.card_href,
            phones = excluded.phones, emails = excluded.emails, email_kind = excluded.email_kind, photo = excluded.photo,
            birthday = excluded.birthday, addresses = excluded.addresses",
        params![
            contact.id,
            contact.email,
            contact.name,
            contact.company,
            contact.notes,
            contact.is_favorite as i32,
            contact.last_contacted,
            contact.contact_count,
            contact.source,
            contact.created_at,
            contact.updated_at,
            contact.book_id,
            contact.card_href,
            serde_json::to_string(&contact.phones).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&contact.emails).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&contact.email_kind).unwrap_or_else(|_| "{}".into()),
            contact.photo,
            contact.birthday,
            serde_json::to_string(&contact.addresses).unwrap_or_else(|_| "[]".into()),
        ],
    )
    .map_err(|e| format!("Failed to upsert contact: {e}"))?;
    Ok(())
}

/// Every address of a contact with a photo (lower-case; the first address
/// first), with the contact's id and photo version: senders' photos.
pub fn photos_by_address(conn: &Connection) -> Result<Vec<(String, String, String)>, String> {
    let mut stmt = conn
        .prepare("SELECT id, email, emails, photo FROM contacts WHERE photo IS NOT NULL AND photo != ''")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, json_list(r.get(2)?), r.get::<_, String>(3)?)))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (id, email, more, photo) = row.map_err(|e| e.to_string())?;
        for address in std::iter::once(email).chain(more.into_iter().map(|e| e.value)) {
            out.push((address.trim().to_lowercase(), id.clone(), photo.clone()));
        }
    }
    Ok(out)
}

/// Get a contact by its primary key `id`. Returns `None` if not found.
pub fn get_contact(conn: &Connection, id: &str) -> Result<Option<Contact>, String> {
    let sql = format!("SELECT {CONTACT_SELECT_COLS} FROM contacts WHERE id = ?1");
    let result = conn.query_row(&sql, params![id], row_to_contact);

    match result {
        Ok(c) => Ok(Some(c)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get contact: {e}")),
    }
}

/// Get a contact by email address. Returns `None` if not found.
pub fn get_contact_by_email(conn: &Connection, email: &str) -> Result<Option<Contact>, String> {
    let sql = format!("SELECT {CONTACT_SELECT_COLS} FROM contacts WHERE email = ?1");
    let result = conn.query_row(&sql, params![email], row_to_contact);

    match result {
        Ok(c) => Ok(Some(c)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get contact by email: {e}")),
    }
}

/// List contacts with optional search filter on name/email.
/// Results are ordered by name ascending, with LIMIT/OFFSET pagination.
pub fn list_contacts(
    conn: &Connection,
    search: Option<&str>,
    limit: u32,
    offset: u32,
) -> Result<Vec<Contact>, String> {
    let (sql, has_search) = match search {
        Some(q) if !q.is_empty() => {
            let escaped = escape_like(q);
            let pattern = format!("%{escaped}%");
            let sql = format!(
                "SELECT {CONTACT_SELECT_COLS} FROM contacts
                 WHERE name LIKE ?1 ESCAPE '\\' OR email LIKE ?1 ESCAPE '\\'
                 ORDER BY name ASC
                 LIMIT ?2 OFFSET ?3"
            );
            // We need to pass the pattern, so we store it and handle below.
            // To keep things simple we branch on has_search.
            drop(pattern);
            (sql, Some(escaped))
        }
        _ => {
            let sql = format!(
                "SELECT {CONTACT_SELECT_COLS} FROM contacts
                 ORDER BY name ASC
                 LIMIT ?1 OFFSET ?2"
            );
            (sql, None)
        }
    };

    match has_search {
        Some(escaped) => {
            let pattern = format!("%{escaped}%");
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| format!("Failed to prepare list_contacts: {e}"))?;
            let rows = stmt
                .query_map(params![pattern, limit, offset], row_to_contact)
                .map_err(|e| format!("Failed to query contacts: {e}"))?;
            let mut contacts = Vec::new();
            for row in rows {
                contacts.push(row.map_err(|e| format!("Failed to read contact row: {e}"))?);
            }
            Ok(contacts)
        }
        None => {
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| format!("Failed to prepare list_contacts: {e}"))?;
            let rows = stmt
                .query_map(params![limit, offset], row_to_contact)
                .map_err(|e| format!("Failed to query contacts: {e}"))?;
            let mut contacts = Vec::new();
            for row in rows {
                contacts.push(row.map_err(|e| format!("Failed to read contact row: {e}"))?);
            }
            Ok(contacts)
        }
    }
}

/// Count contacts with optional search filter (same WHERE clause as list_contacts).
pub fn count_contacts(conn: &Connection, search: Option<&str>) -> Result<usize, String> {
    match search {
        Some(q) if !q.is_empty() => {
            let escaped = escape_like(q);
            let pattern = format!("%{escaped}%");
            conn.query_row(
                "SELECT COUNT(*) FROM contacts WHERE name LIKE ?1 ESCAPE '\\' OR email LIKE ?1 ESCAPE '\\'",
                params![pattern],
                |row| row.get::<_, usize>(0),
            )
            .map_err(|e| format!("Failed to count contacts: {e}"))
        }
        _ => conn
            .query_row("SELECT COUNT(*) FROM contacts", [], |row| {
                row.get::<_, usize>(0)
            })
            .map_err(|e| format!("Failed to count contacts: {e}")),
    }
}

/// Delete a contact by id. Returns `true` if a row was deleted.
pub fn delete_contact(conn: &Connection, id: &str) -> Result<bool, String> {
    let deleted = conn
        .execute("DELETE FROM contacts WHERE id = ?1", params![id])
        .map_err(|e| format!("Failed to delete contact: {e}"))?;
    Ok(deleted > 0)
}

/// Search contacts by name or email using LIKE with escaped wildcards.
/// Results are ordered by name ascending.
pub fn search_contacts(conn: &Connection, query: &str, limit: u32) -> Result<Vec<Contact>, String> {
    let escaped = escape_like(query);
    let pattern = format!("%{escaped}%");

    let sql = format!(
        "SELECT {CONTACT_SELECT_COLS} FROM contacts
         WHERE name LIKE ?1 ESCAPE '\\' OR email LIKE ?1 ESCAPE '\\'
         ORDER BY name ASC
         LIMIT ?2"
    );

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("Failed to prepare search_contacts: {e}"))?;
    let rows = stmt
        .query_map(params![pattern, limit], row_to_contact)
        .map_err(|e| format!("Failed to query search contacts: {e}"))?;

    let mut contacts = Vec::new();
    for row in rows {
        contacts.push(row.map_err(|e| format!("Failed to read contact row: {e}"))?);
    }
    Ok(contacts)
}

/// Search known addresses from the denormalized `known_addresses` table.
/// Excludes any addresses already present in the contacts table.
/// Returns distinct addresses ordered by email ascending.
pub fn search_known_addresses(
    conn: &Connection,
    query: &str,
    limit: u32,
) -> Result<Vec<KnownAddress>, String> {
    let escaped = escape_like(query);
    let pattern = format!("%{escaped}%");

    let sql = r#"
        SELECT email, name
        FROM known_addresses
        WHERE (email LIKE ?1 ESCAPE '\' OR name LIKE ?1 ESCAPE '\')
          AND email NOT IN (SELECT email FROM contacts)
        ORDER BY email ASC
        LIMIT ?2
    "#;

    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("Failed to prepare search_known_addresses: {e}"))?;

    let rows = stmt
        .query_map(params![pattern, limit], |row| {
            Ok(KnownAddress {
                email: row.get(0)?,
                name: row.get(1)?,
            })
        })
        .map_err(|e| format!("Failed to query known addresses: {e}"))?;

    let mut addresses = Vec::new();
    for row in rows {
        addresses.push(row.map_err(|e| format!("Failed to read known address row: {e}"))?);
    }
    Ok(addresses)
}

/// Whether an address from a message header is a real address worth suggesting:
/// one `@`, a dotted domain, no spaces or quotes, and not one of the stand-ins
/// IMAP servers put in for headers they could not parse (`MISSING_DOMAIN`,
/// `SYNTAX_ERROR`, undecoded `=?charset?…?=` words).
pub fn is_plausible_address(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else { return false };
    !local.is_empty()
        && email.len() <= 254
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '<' | '>' | ',' | ';'))
        && !email.contains("=?")
        && !domain.eq_ignore_ascii_case("MISSING_DOMAIN")
        && !domain.eq_ignore_ascii_case("SYNTAX_ERROR")
}

/// `(last_sent, last_received)` per lower-cased known address.
pub fn address_recency(conn: &Connection) -> Result<std::collections::HashMap<String, (i64, i64)>, String> {
    let mut stmt = conn
        .prepare("SELECT lower(email), MAX(last_sent), MAX(last_received) FROM known_addresses GROUP BY lower(email)")
        .map_err(|e| format!("Failed to prepare address_recency: {e}"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))))
        .map_err(|e| format!("Failed to query address_recency: {e}"))?;
    Ok(rows.flatten().collect())
}

/// Which way a message went, for the recency of its addresses.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MailDirection {
    /// In a sent folder: its recipients are people the user writes to.
    Sent,
    /// Received mail: its sender wrote to the user.
    Received,
    /// Junk or trash: the addresses are not remembered.
    Ignored,
}

/// Populate the `known_addresses` table from a single message's header fields,
/// and move `last_sent` (recipients of sent mail) or `last_received` (the
/// sender of received mail) forward to the message's date.
pub fn populate_known_addresses(
    conn: &Connection,
    from_address: &str,
    from_name: &str,
    to_json: &str,
    cc_json: &str,
    date_epoch: i64,
    direction: MailDirection,
) -> Result<(), String> {
    // Junk and trash teach nothing: spam senders must not become suggestions.
    if direction == MailDirection::Ignored {
        return Ok(());
    }
    if is_plausible_address(from_address) {
        let received = if direction == MailDirection::Received { date_epoch } else { 0 };
        conn.execute(
            "INSERT INTO known_addresses (email, name, last_received) VALUES (?1, ?2, ?3)
             ON CONFLICT(email) DO UPDATE SET
                 name = CASE WHEN excluded.name != '' THEN excluded.name ELSE name END,
                 last_received = MAX(last_received, excluded.last_received)",
            params![from_address, from_name, received],
        )
        .map_err(|e| format!("Failed to insert known address (from): {e}"))?;
    }

    let sent = if direction == MailDirection::Sent { date_epoch } else { 0 };
    insert_addresses_from_json(conn, to_json, sent)?;
    insert_addresses_from_json(conn, cc_json, sent)?;

    Ok(())
}

/// Parse a JSON array of `{"address": "...", "name": "..."}` objects and insert
/// each into `known_addresses`.
fn insert_addresses_from_json(conn: &Connection, json: &str, last_sent: i64) -> Result<(), String> {
    let entries: Vec<serde_json::Value> = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return Ok(()), // Invalid JSON, skip silently.
    };

    for entry in &entries {
        let email = entry
            .get("address")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !is_plausible_address(email) {
            continue;
        }
        let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        conn.execute(
            "INSERT INTO known_addresses (email, name, last_sent) VALUES (?1, ?2, ?3)
             ON CONFLICT(email) DO UPDATE SET
                 name = CASE WHEN excluded.name != '' THEN excluded.name ELSE name END,
                 last_sent = MAX(last_sent, excluded.last_sent)",
            params![email, name, last_sent],
        )
        .map_err(|e| format!("Failed to insert known address (json): {e}"))?;
    }

    Ok(())
}

/// Increment the contact_count by 1 and set last_contacted to now for the
/// contact with the given email address.
#[allow(dead_code)]
pub fn increment_contact_count(conn: &Connection, email: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE contacts
         SET contact_count = contact_count + 1,
             last_contacted = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE email = ?1",
        params![email],
    )
    .map_err(|e| format!("Failed to increment contact count: {e}"))?;
    Ok(())
}

/// Auto-add a contact if one with the same email does not already exist.
/// Uses INSERT OR IGNORE so existing contacts are not overwritten.
/// Source is set to 'auto'.
#[allow(dead_code)]
pub fn auto_add_contact(conn: &Connection, email: &str, name: &str) -> Result<(), String> {
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT OR IGNORE INTO contacts (id, email, name, source)
         VALUES (?1, ?2, ?3, 'auto')",
        params![id, email, name],
    )
    .map_err(|e| format!("Failed to auto-add contact: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::pool::open_test_db;

    /// Helper: create a sample Contact with sensible defaults.
    fn sample_contact(id: &str, email: &str, name: &str) -> Contact {
        Contact {
            id: id.to_string(),
            email: email.to_string(),
            name: name.to_string(),
            company: String::new(),
            notes: String::new(),
            is_favorite: false,
            last_contacted: None,
            contact_count: 0,
            source: "manual".to_string(),
            created_at: "2024-01-01 00:00:00".to_string(),
            updated_at: "2024-01-01 00:00:00".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn test_upsert_and_get_contact() {
        let conn = open_test_db();
        let contact = sample_contact("c1", "alice@example.com", "Alice");

        upsert_contact(&conn, &contact).unwrap();

        let fetched = get_contact(&conn, "c1").unwrap();
        assert!(fetched.is_some());
        let fetched = fetched.unwrap();
        assert_eq!(fetched.id, "c1");
        assert_eq!(fetched.email, "alice@example.com");
        assert_eq!(fetched.name, "Alice");
        assert_eq!(fetched.source, "manual");
    }

    #[test]
    fn test_get_contact_by_email() {
        let conn = open_test_db();
        let contact = sample_contact("c2", "bob@example.com", "Bob");
        upsert_contact(&conn, &contact).unwrap();

        let fetched = get_contact_by_email(&conn, "bob@example.com").unwrap();
        assert!(fetched.is_some());
        let fetched = fetched.unwrap();
        assert_eq!(fetched.id, "c2");
        assert_eq!(fetched.name, "Bob");

        // Non-existent email returns None.
        let missing = get_contact_by_email(&conn, "nobody@example.com").unwrap();
        assert!(missing.is_none());
    }

    #[test]
    fn test_list_contacts() {
        let conn = open_test_db();
        upsert_contact(&conn, &sample_contact("c1", "alice@example.com", "Alice")).unwrap();
        upsert_contact(&conn, &sample_contact("c2", "bob@example.com", "Bob")).unwrap();

        let all = list_contacts(&conn, None, 100, 0).unwrap();
        assert_eq!(all.len(), 2);

        // Ordered by name ASC: Alice, Bob.
        assert_eq!(all[0].name, "Alice");
        assert_eq!(all[1].name, "Bob");
    }

    #[test]
    fn test_search_contacts() {
        let conn = open_test_db();
        upsert_contact(
            &conn,
            &sample_contact("c1", "alice@example.com", "Alice Smith"),
        )
        .unwrap();
        upsert_contact(&conn, &sample_contact("c2", "bob@example.com", "Bob Jones")).unwrap();

        // Search by name should find only Alice.
        let results = search_contacts(&conn, "Alice", 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "Alice Smith");

        // Search by email should find only Bob.
        let results = search_contacts(&conn, "bob@", 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "Bob Jones");
    }

    #[test]
    fn test_delete_contact() {
        let conn = open_test_db();
        upsert_contact(&conn, &sample_contact("c1", "alice@example.com", "Alice")).unwrap();

        let deleted = delete_contact(&conn, "c1").unwrap();
        assert!(deleted);

        // Should be gone now.
        let fetched = get_contact(&conn, "c1").unwrap();
        assert!(fetched.is_none());

        // Deleting again returns false.
        let deleted_again = delete_contact(&conn, "c1").unwrap();
        assert!(!deleted_again);
    }

    #[test]
    fn test_auto_add_contact() {
        let conn = open_test_db();

        auto_add_contact(&conn, "auto@example.com", "Auto User").unwrap();

        let fetched = get_contact_by_email(&conn, "auto@example.com").unwrap();
        assert!(fetched.is_some());
        let fetched = fetched.unwrap();
        assert_eq!(fetched.source, "auto");
        assert_eq!(fetched.name, "Auto User");

        // Auto-adding the same email again should be a no-op (INSERT OR IGNORE).
        auto_add_contact(&conn, "auto@example.com", "Different Name").unwrap();
        let fetched2 = get_contact_by_email(&conn, "auto@example.com")
            .unwrap()
            .unwrap();
        assert_eq!(fetched2.name, "Auto User"); // Name should NOT change.
    }

    #[test]
    fn test_increment_contact_count() {
        let conn = open_test_db();
        upsert_contact(&conn, &sample_contact("c1", "alice@example.com", "Alice")).unwrap();

        // Increment twice.
        increment_contact_count(&conn, "alice@example.com").unwrap();
        increment_contact_count(&conn, "alice@example.com").unwrap();

        let fetched = get_contact_by_email(&conn, "alice@example.com")
            .unwrap()
            .unwrap();
        assert_eq!(fetched.contact_count, 2);
        assert!(fetched.last_contacted.is_some());
    }

    #[test]
    fn test_search_known_addresses_basic() {
        let conn = open_test_db();

        // Populate known_addresses directly (simulating what happens at sync time).
        populate_known_addresses(&conn, "alice@test.com", "Alice From", "[]", "[]", 0, MailDirection::Received).unwrap();
        populate_known_addresses(
            &conn,
            "sender@other.com",
            "Sender",
            r#"[{"name":"Bob To","address":"bob@test.com"}]"#,
            "[]", 0, MailDirection::Received)
        .unwrap();
        populate_known_addresses(
            &conn,
            "sender@other.com",
            "Sender",
            "[]",
            r#"[{"name":"Charlie Cc","address":"charlie@test.com"}]"#, 0, MailDirection::Received)
        .unwrap();

        let results = search_known_addresses(&conn, "test.com", 10).unwrap();
        assert_eq!(results.len(), 3);

        assert_eq!(results[0].email, "alice@test.com");
        assert_eq!(results[0].name, "Alice From");
        assert_eq!(results[1].email, "bob@test.com");
        assert_eq!(results[1].name, "Bob To");
        assert_eq!(results[2].email, "charlie@test.com");
        assert_eq!(results[2].name, "Charlie Cc");
    }

    #[test]
    fn test_search_known_addresses_excludes_contacts() {
        let conn = open_test_db();

        // Add alice@test.com as a contact.
        upsert_contact(
            &conn,
            &sample_contact("c1", "alice@test.com", "Alice Contact"),
        )
        .unwrap();

        // Populate known_addresses (simulating sync).
        populate_known_addresses(&conn, "alice@test.com", "Alice From", "[]", "[]", 0, MailDirection::Received).unwrap();
        populate_known_addresses(
            &conn,
            "bob@test.com",
            "Bob From",
            r#"[{"name":"Alice To","address":"alice@test.com"}]"#,
            "[]", 0, MailDirection::Received)
        .unwrap();
        populate_known_addresses(
            &conn,
            "charlie@test.com",
            "Charlie",
            "[]",
            r#"[{"name":"Alice Cc","address":"alice@test.com"}]"#, 0, MailDirection::Received)
        .unwrap();

        // Search for "test.com" should exclude alice@test.com (she's a contact).
        let results = search_known_addresses(&conn, "test.com", 10).unwrap();

        // Should only have bob and charlie (alice excluded from all sources).
        assert_eq!(results.len(), 2);
        let emails: Vec<&str> = results.iter().map(|a| a.email.as_str()).collect();
        assert!(emails.contains(&"bob@test.com"));
        assert!(emails.contains(&"charlie@test.com"));
        assert!(!emails.contains(&"alice@test.com"));
    }

    #[test]
    fn test_search_known_addresses_handles_invalid_json() {
        let conn = open_test_db();

        // Populate known_addresses (simulating sync).
        populate_known_addresses(&conn, "valid@test.com", "Valid User", "[]", "[]", 0, MailDirection::Received).unwrap();
        populate_known_addresses(
            &conn,
            "sender@other.com",
            "Sender",
            r#"[{"name":"","address":"emptyname@test.com"}]"#,
            r#"[{"name":"Cc Person","address":"ccperson@test.com"}]"#, 0, MailDirection::Received)
        .unwrap();
        populate_known_addresses(
            &conn,
            "sender@other.com",
            "Sender",
            r#"[{"name":"Json Person","address":"json@test.com"}]"#,
            "[]", 0, MailDirection::Received)
        .unwrap();

        let results = search_known_addresses(&conn, "test.com", 10).unwrap();

        assert_eq!(results.len(), 4);
        let emails: Vec<&str> = results.iter().map(|a| a.email.as_str()).collect();
        assert!(emails.contains(&"valid@test.com"));
        assert!(emails.contains(&"emptyname@test.com"));
        assert!(emails.contains(&"ccperson@test.com"));
        assert!(emails.contains(&"json@test.com"));
    }

    #[test]
    fn test_populate_known_addresses_deduplicates() {
        let conn = open_test_db();

        populate_known_addresses(&conn, "alice@test.com", "Alice", "[]", "[]", 0, MailDirection::Received).unwrap();
        // Same email again with non-empty name -- should update the name.
        populate_known_addresses(&conn, "alice@test.com", "Alice Different", "[]", "[]", 0, MailDirection::Received).unwrap();

        let results = search_known_addresses(&conn, "alice@test.com", 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "Alice Different");
    }

    #[test]
    fn test_populate_known_addresses_skips_invalid_json() {
        let conn = open_test_db();

        // Invalid JSON in to_addresses should not cause an error.
        populate_known_addresses(&conn, "sender@test.com", "Sender", "not valid json", "[]", 0, MailDirection::Received)
            .unwrap();

        let results = search_known_addresses(&conn, "sender@test.com", 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].email, "sender@test.com");
    }

    #[test]
    fn test_count_contacts_no_search() {
        let conn = open_test_db();
        assert_eq!(count_contacts(&conn, None).unwrap(), 0);

        upsert_contact(&conn, &sample_contact("c1", "alice@example.com", "Alice")).unwrap();
        upsert_contact(&conn, &sample_contact("c2", "bob@example.com", "Bob")).unwrap();

        assert_eq!(count_contacts(&conn, None).unwrap(), 2);
    }

    #[test]
    fn test_count_contacts_with_search() {
        let conn = open_test_db();
        upsert_contact(&conn, &sample_contact("c1", "alice@example.com", "Alice Smith")).unwrap();
        upsert_contact(&conn, &sample_contact("c2", "bob@example.com", "Bob Jones")).unwrap();

        // Matches by name.
        assert_eq!(count_contacts(&conn, Some("Alice")).unwrap(), 1);
        // Matches by email domain.
        assert_eq!(count_contacts(&conn, Some("example.com")).unwrap(), 2);
        // No match.
        assert_eq!(count_contacts(&conn, Some("nobody")).unwrap(), 0);
    }

    #[test]
    fn recency_moves_forward_by_direction() {
        let conn = open_test_db();
        let to = r#"[{"address":"Bob@test.com","name":"Bob"}]"#;
        populate_known_addresses(&conn, "me@test.com", "Me", to, "[]", 100, MailDirection::Sent).unwrap();
        populate_known_addresses(&conn, "bob@test.com", "Bob", "[]", "[]", 200, MailDirection::Received).unwrap();
        populate_known_addresses(&conn, "me@test.com", "Me", to, "[]", 50, MailDirection::Sent).unwrap(); // older
        populate_known_addresses(&conn, "spam@test.com", "S", "[]", "[]", 300, MailDirection::Ignored).unwrap();
        let r = address_recency(&conn).unwrap();
        assert_eq!(r["bob@test.com"], (100, 200));
        assert_eq!(r["me@test.com"], (0, 0));
        assert!(!r.contains_key("spam@test.com"), "junk senders are not collected");
    }

    #[test]
    fn implausible_addresses_are_not_kept() {
        for bad in [
            "=?ISO-8859-1?Q?=22H=E5kan?=@MISSING_DOMAIN",
            "Loan@SYNTAX_ERROR",
            "Undisclosed recipients",
            "MAILER-DAEMON@localhost",
            "a@b@c.se",
            "",
        ] {
            assert!(!is_plausible_address(bad), "{bad}");
        }
        assert!(is_plausible_address("anna.berg+news@example.co.uk"));
        let conn = open_test_db();
        populate_known_addresses(&conn, "x@MISSING_DOMAIN", "X", r#"[{"address":"Undisclosed recipients","name":""}]"#, "[]", 1, MailDirection::Received).unwrap();
        assert!(address_recency(&conn).unwrap().is_empty());
    }
}
