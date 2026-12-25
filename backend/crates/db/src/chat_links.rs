//! People in chats linked to the user's contacts (`chat_contact_links`,
//! V112): the user says "this WhatsApp person is my contact Anna", and chat
//! shows the contact's name for them (`crate::matrix::names`).

use rusqlite::{params, Connection};

/// Longest Matrix ID accepted (the spec's limit).
const MAX_USER_ID: usize = 255;

/// One link, with what chat shows for it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Link {
    pub user_id: String,
    pub contact_id: String,
    /// The contact's name, else its address, else its first phone number.
    pub name: String,
    /// The contact's address ("" when it has none).
    pub email: String,
}

/// Whether `id` looks like a Matrix user ID (`@local:server`), short enough
/// and without spaces or control characters.
pub fn is_user_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix('@') else { return false };
    let Some((local, server)) = rest.split_once(':') else { return false };
    !local.is_empty()
        && !server.is_empty()
        && id.len() <= MAX_USER_ID
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Link `user_id` to `contact_id` (replacing an earlier link of that
/// person). `false` when there is no such contact.
pub fn set(conn: &Connection, user_id: &str, contact_id: &str, now: i64) -> Result<bool, String> {
    let exists: bool = conn
        .query_row("SELECT EXISTS (SELECT 1 FROM contacts WHERE id = ?1)", [contact_id], |r| r.get(0))
        .map_err(|e| format!("Failed to look up the contact: {e}"))?;
    if !exists {
        return Ok(false);
    }
    conn.execute(
        "INSERT INTO chat_contact_links (user_id, contact_id, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (user_id) DO UPDATE SET contact_id = excluded.contact_id, created_at = excluded.created_at",
        params![user_id, contact_id, now],
    )
    .map_err(|e| format!("Failed to link the contact: {e}"))?;
    Ok(true)
}

/// Remove a person's link. `true` when there was one.
pub fn remove(conn: &Connection, user_id: &str) -> Result<bool, String> {
    conn.execute("DELETE FROM chat_contact_links WHERE user_id = ?1", [user_id])
        .map(|n| n > 0)
        .map_err(|e| format!("Failed to unlink the contact: {e}"))
}

/// Remove every link to a contact (it was deleted).
pub fn remove_contact(conn: &Connection, contact_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM chat_contact_links WHERE contact_id = ?1", [contact_id])
        .map(|_| ())
        .map_err(|e| format!("Failed to unlink the contact: {e}"))
}

/// Every link whose contact still exists, with the name to show. A contact
/// with neither name, address nor phone gives no link.
pub fn list(conn: &Connection) -> Result<Vec<Link>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT l.user_id, l.contact_id, c.name, c.email, c.phones
             FROM chat_contact_links l JOIN contacts c ON c.id = l.contact_id
             ORDER BY l.user_id",
        )
        .map_err(|e| format!("Failed to prepare the contact links: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?))
        })
        .map_err(|e| format!("Failed to read the contact links: {e}"))?;
    let mut out = Vec::new();
    for row in rows {
        let (user_id, contact_id, name, email, phones) = row.map_err(|e| format!("Failed to read a contact link: {e}"))?;
        let phone = phones
            .and_then(|p| serde_json::from_str::<Vec<crate::contacts::Entry>>(&p).ok())
            .and_then(|p| p.into_iter().map(|e| e.value).find(|v| !v.trim().is_empty()));
        let shown = [Some(name.trim().to_string()), Some(email.trim().to_string()), phone]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty());
        if let Some(name) = shown {
            out.push(Link { user_id, contact_id, name, email });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::open_test_db;

    fn contact(conn: &Connection, id: &str, name: &str, email: &str, phones: &str) {
        conn.execute("INSERT INTO contacts (id, email, name, phones) VALUES (?1, ?2, ?3, ?4)", params![id, email, name, phones]).unwrap();
    }

    #[test]
    fn user_ids() {
        assert!(is_user_id("@whatsapp_lid-123:chat.example.com"));
        assert!(is_user_id("@alex:example.org"));
        assert!(!is_user_id("alex:example.org"));
        assert!(!is_user_id("@alex"));
        assert!(!is_user_id("@:example.org"));
        assert!(!is_user_id("@alex:"));
        assert!(!is_user_id("@al ex:example.org"));
        assert!(!is_user_id(&format!("@{}:example.org", "a".repeat(300))));
    }

    #[test]
    fn link_relink_unlink() {
        let conn = open_test_db();
        contact(&conn, "c1", "Anna Lind", "anna@example.com", "[]");
        contact(&conn, "c2", "", "", r#"[{"value":"+46 70 000 00 02"}]"#);
        contact(&conn, "c3", "", "", "[]");
        assert!(!set(&conn, "@whatsapp_lid-1:chat.example.com", "nope", 1).unwrap(), "no such contact");
        assert!(set(&conn, "@whatsapp_lid-1:chat.example.com", "c1", 1).unwrap());
        assert!(set(&conn, "@signal_abc:chat.example.com", "c2", 1).unwrap());
        assert!(set(&conn, "@telegram_9:chat.example.com", "c3", 1).unwrap());
        let links = list(&conn).unwrap();
        let shown: Vec<_> = links.iter().map(|l| (l.user_id.as_str(), l.name.as_str())).collect();
        // Nothing to show for c3: left out.
        assert_eq!(shown, [("@signal_abc:chat.example.com", "+46 70 000 00 02"), ("@whatsapp_lid-1:chat.example.com", "Anna Lind")]);
        // Linked again: the new contact.
        assert!(set(&conn, "@whatsapp_lid-1:chat.example.com", "c2", 2).unwrap());
        assert_eq!(list(&conn).unwrap().iter().find(|l| l.user_id.starts_with("@whatsapp")).unwrap().contact_id, "c2");
        assert!(remove(&conn, "@whatsapp_lid-1:chat.example.com").unwrap());
        assert!(!remove(&conn, "@whatsapp_lid-1:chat.example.com").unwrap());
        // A deleted contact takes its links along.
        crate::contacts::delete_contact(&conn, "c2").unwrap();
        assert!(list(&conn).unwrap().is_empty());
        let left: i64 = conn.query_row("SELECT COUNT(*) FROM chat_contact_links WHERE contact_id = 'c2'", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }
}
