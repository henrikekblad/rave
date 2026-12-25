//! S/MIME certificates (V163): other people's, collected from the signed
//! mail the user opens (`smime_certs`), and the user's own with their sealed
//! private keys (`smime_identities`).

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// A certificate as `rave-smime` read it, to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertFacts {
    /// SHA-256 of the DER, `AB:CD:…`.
    pub fingerprint: String,
    /// The addresses it is made out to, lower case.
    pub emails: Vec<String>,
    pub der: Vec<u8>,
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub not_before: i64,
    pub not_after: i64,
}

/// A collected certificate (`smime_certs`), for one address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenCert {
    pub fingerprint: String,
    pub email: String,
    pub der: Vec<u8>,
    pub subject: String,
    pub issuer: String,
    pub not_before: i64,
    pub not_after: i64,
    pub capabilities: Option<Vec<u8>>,
    pub trust: i64,
    pub first_seen: i64,
    pub last_seen: i64,
}

/// Keeps a sender's certificate seen in a message opened at `seen_at`: a row
/// per address, its last_seen moved on (never back, mail is opened in any
/// order), its SMIMECapabilities replaced when this signature has them.
pub fn record_seen(conn: &Connection, cert: &CertFacts, capabilities: Option<&[u8]>, seen_at: i64) -> Result<(), String> {
    let mut stmt = conn
        .prepare_cached(
            "INSERT INTO smime_certs (fingerprint, email, cert_der, subject, issuer, serial, not_before, not_after, capabilities, first_seen, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)
             ON CONFLICT(fingerprint, email) DO UPDATE SET
               first_seen   = min(first_seen, excluded.first_seen),
               last_seen    = max(last_seen, excluded.last_seen),
               capabilities = COALESCE(excluded.capabilities, capabilities)",
        )
        .map_err(|e| format!("Failed to prepare record_seen: {e}"))?;
    for email in &cert.emails {
        let email = email.trim().to_ascii_lowercase();
        if email.is_empty() {
            continue;
        }
        stmt.execute(params![
            cert.fingerprint,
            email,
            cert.der,
            cert.subject,
            cert.issuer,
            cert.serial,
            cert.not_before,
            cert.not_after,
            capabilities,
            seen_at
        ])
        .map_err(|e| format!("Failed to keep the S/MIME certificate: {e}"))?;
    }
    Ok(())
}

/// The certificates kept for `email` that are valid at `now`, the one that
/// stays valid longest first (what encrypting to the address uses).
pub fn certs_for(conn: &Connection, email: &str, now: i64) -> Result<Vec<SeenCert>, String> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT fingerprint, email, cert_der, subject, issuer, not_before, not_after, capabilities, trust, first_seen, last_seen
             FROM smime_certs WHERE email = ?1 AND not_after > ?2 AND not_before <= ?2
             ORDER BY not_after DESC, last_seen DESC",
        )
        .map_err(|e| format!("Failed to prepare certs_for: {e}"))?;
    let rows = stmt
        .query_map(params![email.trim().to_ascii_lowercase(), now], |r| {
            Ok(SeenCert {
                fingerprint: r.get(0)?,
                email: r.get(1)?,
                der: r.get(2)?,
                subject: r.get(3)?,
                issuer: r.get(4)?,
                not_before: r.get(5)?,
                not_after: r.get(6)?,
                capabilities: r.get(7)?,
                trust: r.get(8)?,
                first_seen: r.get(9)?,
                last_seen: r.get(10)?,
            })
        })
        .map_err(|e| format!("Failed to read smime_certs: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| format!("Failed to read smime_certs: {e}"))
}

/// One of the user's own certificates, without its private key.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct IdentitySummary {
    pub id: String,
    pub identity_id: Option<i64>,
    pub fingerprint: String,
    pub emails: Vec<String>,
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub not_before: i64,
    pub not_after: i64,
    pub created_at: i64,
}

/// An own certificate with what the browser needs to use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityRecord {
    pub summary: IdentitySummary,
    pub cert_der: Vec<u8>,
    pub chain_der: Option<Vec<u8>>,
    /// The browser's sealed private key, opaque here.
    pub private_key_enc: String,
}

const SUMMARY_COLS: &str = "id, identity_id, fingerprint, emails, subject, issuer, serial, not_before, not_after, created_at";

fn summary_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<IdentitySummary> {
    let emails: String = r.get(3)?;
    Ok(IdentitySummary {
        id: r.get(0)?,
        identity_id: r.get(1)?,
        fingerprint: r.get(2)?,
        emails: serde_json::from_str(&emails).unwrap_or_default(),
        subject: r.get(4)?,
        issuer: r.get(5)?,
        serial: r.get(6)?,
        not_before: r.get(7)?,
        not_after: r.get(8)?,
        created_at: r.get(9)?,
    })
}

/// The user's own certificates, the one valid longest first.
pub fn list_identities(conn: &Connection) -> Result<Vec<IdentitySummary>, String> {
    let sql = format!("SELECT {SUMMARY_COLS} FROM smime_identities ORDER BY not_after DESC, created_at DESC");
    let mut stmt = conn.prepare(&sql).map_err(|e| format!("Failed to prepare list_identities: {e}"))?;
    let rows = stmt.query_map([], summary_of).map_err(|e| format!("Failed to read smime_identities: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| format!("Failed to read smime_identities: {e}"))
}

/// One own certificate with its sealed key.
pub fn get_identity(conn: &Connection, id: &str) -> Result<Option<IdentityRecord>, String> {
    let sql = format!("SELECT {SUMMARY_COLS}, cert_der, chain_der, private_key_enc FROM smime_identities WHERE id = ?1");
    conn.query_row(&sql, [id], |r| {
        Ok(IdentityRecord { summary: summary_of(r)?, cert_der: r.get(10)?, chain_der: r.get(11)?, private_key_enc: r.get(12)? })
    })
    .optional()
    .map_err(|e| format!("Failed to get smime_identity: {e}"))
}

/// Stores an own certificate. A certificate imported again (same
/// fingerprint) replaces the old row, its key sealed anew.
pub fn store_identity(
    conn: &Connection,
    id: &str,
    identity_id: Option<i64>,
    cert: &CertFacts,
    chain_der: Option<&[u8]>,
    private_key_enc: &str,
) -> Result<(), String> {
    let emails = serde_json::to_string(&cert.emails).map_err(|e| e.to_string())?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM smime_identities WHERE fingerprint = ?1 AND id != ?2", params![cert.fingerprint, id])
        .map_err(|e| format!("Failed to replace smime_identity: {e}"))?;
    tx.execute(
        "INSERT INTO smime_identities (id, identity_id, fingerprint, emails, cert_der, chain_der, subject, issuer, serial, not_before, not_after, private_key_enc)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(id) DO UPDATE SET
           identity_id = excluded.identity_id, fingerprint = excluded.fingerprint, emails = excluded.emails,
           cert_der = excluded.cert_der, chain_der = excluded.chain_der, subject = excluded.subject,
           issuer = excluded.issuer, serial = excluded.serial, not_before = excluded.not_before,
           not_after = excluded.not_after, private_key_enc = excluded.private_key_enc",
        params![
            id,
            identity_id,
            cert.fingerprint,
            emails,
            cert.der,
            chain_der,
            cert.subject,
            cert.issuer,
            cert.serial,
            cert.not_before,
            cert.not_after,
            private_key_enc
        ],
    )
    .map_err(|e| format!("Failed to store smime_identity: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

/// Deletes an own certificate and its key. True when there was one.
pub fn delete_identity(conn: &Connection, id: &str) -> Result<bool, String> {
    conn.execute("DELETE FROM smime_identities WHERE id = ?1", [id])
        .map(|n| n > 0)
        .map_err(|e| format!("Failed to delete smime_identity: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::open_test_db;

    fn cert(fp: &str, emails: &[&str], not_after: i64) -> CertFacts {
        CertFacts {
            fingerprint: fp.into(),
            emails: emails.iter().map(|e| e.to_string()).collect(),
            der: vec![0x30, 0x03, 1, 2, 3],
            subject: "CN=Alice Example".into(),
            issuer: "CN=Example CA".into(),
            serial: "01".into(),
            not_before: 100,
            not_after,
        }
    }

    #[test]
    fn a_certificate_is_kept_per_address_and_seen_again() {
        let conn = open_test_db();
        let c = cert("AA", &["alice@example.com", "Alice@Example.org"], 10_000);
        record_seen(&conn, &c, None, 500).unwrap();
        record_seen(&conn, &c, Some(&[0x30, 0x00]), 900).unwrap();
        // An older message opened later moves nothing back.
        record_seen(&conn, &c, None, 300).unwrap();
        let found = certs_for(&conn, "ALICE@example.com", 1_000).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].first_seen, found[0].last_seen), (300, 900));
        assert_eq!(found[0].capabilities.as_deref(), Some(&[0x30, 0x00][..]), "kept when a later signature has none");
        assert_eq!(found[0].trust, 0);
        assert_eq!(certs_for(&conn, "alice@example.org", 1_000).unwrap().len(), 1, "lower case");
        assert!(certs_for(&conn, "bob@example.com", 1_000).unwrap().is_empty());
    }

    #[test]
    fn the_certificate_valid_longest_comes_first_and_expired_ones_not_at_all() {
        let conn = open_test_db();
        record_seen(&conn, &cert("OLD", &["alice@example.com"], 2_000), None, 150).unwrap();
        record_seen(&conn, &cert("NEW", &["alice@example.com"], 9_000), None, 160).unwrap();
        record_seen(&conn, &cert("GONE", &["alice@example.com"], 900), None, 170).unwrap();
        let found: Vec<String> = certs_for(&conn, "alice@example.com", 1_000).unwrap().into_iter().map(|c| c.fingerprint).collect();
        assert_eq!(found, ["NEW", "OLD"]);
        assert!(certs_for(&conn, "alice@example.com", 50).unwrap().is_empty(), "not valid yet");
    }

    #[test]
    fn own_certificates_are_stored_replaced_and_deleted() {
        let conn = open_test_db();
        let c = cert("FP1", &["bob@example.com"], 10_000);
        store_identity(&conn, "id-1", None, &c, Some(&[1, 2]), "{\"v\":1}").unwrap();
        let list = list_identities(&conn).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].emails, ["bob@example.com"]);
        let rec = get_identity(&conn, "id-1").unwrap().unwrap();
        assert_eq!(rec.private_key_enc, "{\"v\":1}");
        assert_eq!(rec.chain_der.as_deref(), Some(&[1, 2][..]));
        // The same certificate imported again under a new id replaces it.
        store_identity(&conn, "id-2", None, &c, None, "{\"v\":2}").unwrap();
        let list = list_identities(&conn).unwrap();
        assert_eq!(list.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["id-2"]);
        assert!(get_identity(&conn, "id-1").unwrap().is_none());
        assert!(delete_identity(&conn, "id-2").unwrap());
        assert!(!delete_identity(&conn, "id-2").unwrap());
    }
}
