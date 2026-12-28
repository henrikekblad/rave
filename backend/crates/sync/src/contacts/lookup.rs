//! Finding contacts: the Contacts list and address autocomplete. Here for
//! every caller: the web (`routes::contacts`, `routes::search_all`) and AI
//! agents (the server's MCP tool `lookup_contact`).

use std::sync::Arc;

use serde::Serialize;

use crate::db;
use crate::db::contacts::Contact;
use crate::db::pool::DbPoolManager;
use crate::error::AppError;

/// The photo of each address that has one (senders' photos): (address,
/// lower-case; contact id; photo version). A person's photo first, for the
/// addresses of all its contacts; then each contact's own. An address listed
/// twice has the first one's.
pub fn sender_photos(conn: &rusqlite::Connection) -> Result<Vec<(String, String, String)>, db::DbError> {
    let mut rows = crate::contacts::people::photos_by_address(conn)?;
    rows.extend(db::contacts::photos_by_address(conn)?);
    Ok(rows)
}

/// The contact whose photo the sender `address` has (as [`sender_photos`]),
/// if any: only the user's own contacts, nothing fetched.
pub fn sender_photo(conn: &rusqlite::Connection, address: &str) -> Result<Option<String>, db::DbError> {
    let address = address.trim().to_lowercase();
    Ok(sender_photos(conn)?.into_iter().find(|(a, _, _)| *a == address).map(|(_, id, _)| id))
}

/// A page of the Contacts list and how many match in all.
pub struct ContactsPage {
    pub contacts: Vec<Contact>,
    pub total_count: usize,
}

/// The contacts matching `q` (by name or address; all when empty), `limit`
/// (at most 200) from `offset`. The Contacts view opening (no query, first
/// page) also has Google's changes fetched in the background (with the
/// calendars and tasks, at most once a minute).
pub async fn list(pool: &Arc<DbPoolManager>, user_hash: &str, q: Option<String>, limit: u32, offset: u32) -> Result<ContactsPage, AppError> {
    if offset == 0 && q.as_deref().is_none_or(|q| q.trim().is_empty())
        && let Some(g) = crate::calendar::google::global()
    {
        g.sync_soon(Arc::clone(pool), user_hash);
    }
    db::pool::with_user_db(pool, user_hash, move |conn| {
        let query = q.as_deref().map(|s| s.trim()).filter(|s| !s.is_empty());
        let limit = limit.min(200);

        let mut contacts = db::contacts::list_contacts(conn, query, limit, offset)?;
        // Contacts linked as one person say so (the list shows the person once).
        crate::contacts::people::annotate(conn, &mut contacts)?;
        let total_count = db::contacts::count_contacts(conn, query)?;

        Ok(ContactsPage { contacts, total_count })
    })
    .await
    .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))
}

/// A single autocomplete suggestion.
#[derive(Serialize)]
pub struct AutocompleteSuggestion {
    pub email: String,
    pub name: String,
    pub source: Option<String>,
    /// Unix time the user last sent mail to this address (0 = never).
    #[serde(default)]
    pub last_sent: i64,
    /// Unix time mail from this address last arrived (0 = never).
    #[serde(default)]
    pub last_received: i64,
}

/// Up to `limit` addresses matching `q`: contacts first, then addresses
/// seen in mail, one per address. None for an empty query.
pub async fn autocomplete(pool: &DbPoolManager, user_hash: &str, q: Option<&str>, limit: u32) -> Result<Vec<AutocompleteSuggestion>, AppError> {
    let Some(query) = q.map(|s| s.trim()).filter(|s| !s.is_empty()).map(|s| s.to_string()) else {
        return Ok(vec![]);
    };

    db::pool::with_user_db(pool, user_hash, move |conn| {
        // Search contacts first
        let contacts = db::contacts::search_contacts(conn, &query, limit)?;
        let recency = db::contacts::address_recency(conn)?;
        let when = |email: &str| recency.get(&email.to_lowercase()).copied().unwrap_or((0, 0));

        // Build suggestions from contacts with deduplication by email (lowercase)
        let mut seen_emails = std::collections::HashSet::new();
        let mut suggestions: Vec<AutocompleteSuggestion> = Vec::new();

        for c in contacts {
            if !db::contacts::is_plausible_address(&c.email) {
                continue;
            }
            let email_lower = c.email.to_lowercase();
            if seen_emails.insert(email_lower) {
                let (last_sent, last_received) = when(&c.email);
                suggestions.push(AutocompleteSuggestion {
                    email: c.email,
                    name: c.name,
                    source: Some("contact".to_string()),
                    last_sent,
                    last_received,
                });
            }
        }

        // If we haven't hit the limit, also search known addresses
        if suggestions.len() < limit as usize {
            let remaining = limit as usize - suggestions.len();
            let known = db::contacts::search_known_addresses(conn, &query, remaining as u32)?;

            for k in known {
                if !db::contacts::is_plausible_address(&k.email) {
                    continue;
                }
                let email_lower = k.email.to_lowercase();
                if seen_emails.insert(email_lower) {
                    let (last_sent, last_received) = when(&k.email);
                    suggestions.push(AutocompleteSuggestion {
                        email: k.email,
                        name: k.name,
                        source: Some("known".to_string()),
                        last_sent,
                        last_received,
                    });
                }
            }
        }

        // Truncate to limit in case we went over
        suggestions.truncate(limit as usize);

        Ok(suggestions)
    })
    .await
    .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_senders_photo_is_found_by_their_address_in_any_case() {
        let conn = db::pool::open_test_db();
        let anna = Contact { id: "mine-anna".into(), email: "Anna@Example.com".into(), name: "Anna".into(), ..Default::default() };
        db::contacts::upsert_contact(&conn, &anna).unwrap();
        assert_eq!(sender_photo(&conn, "anna@example.com").unwrap(), None, "no photo, no picture");
        conn.execute("UPDATE contacts SET photo = 'v1'", []).unwrap();
        assert_eq!(sender_photo(&conn, " ANNA@example.com ").unwrap().as_deref(), Some("mine-anna"));
        assert_eq!(sender_photo(&conn, "bo@example.com").unwrap(), None, "not a contact");
    }
}
